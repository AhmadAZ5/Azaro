//! Offline seeded natural selection tuner for checker weights.
//! Uses a fixed-seed xorshift64 RNG so runs are reproducible with zero extra dependencies,
//! and rejects candidate weights unless they strictly beat the baseline on the held-out split
//! to avoid overfitting small sample sets. Never mutates default weights or input files.

use crate::check::{Weights, check_text_with_weights};
use crate::io::{MAX_FILE_BYTES, validate_utf8_text};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalSample {
    pub is_ai: bool,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvolveConfig {
    pub seed: u64,
    pub generations: usize,
    pub population: usize,
}

impl Default for EvolveConfig {
    fn default() -> Self {
        Self {
            seed: 42,
            generations: 25,
            population: 16,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvolveResult {
    pub seed: u64,
    pub generations: usize,
    pub train_count: usize,
    pub held_out_count: usize,
    pub baseline_weights: Weights,
    pub candidate_weights: Weights,
    pub baseline_train_mae: f64,
    pub candidate_train_mae: f64,
    pub baseline_held_out_mae: f64,
    pub candidate_held_out_mae: f64,
    pub accepted: bool,
}

/// Loads a local JSONL or TSV eval file, rejecting oversized, binary, empty, malformed or one-class inputs.
/// Reads directly with `validate_utf8_text` so `.jsonl` and `.tsv` are accepted without widening `polish`/`check`.
pub fn load_eval_file(path: &Path) -> Result<Vec<EvalSample>, String> {
    let meta = fs::metadata(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    if meta.is_dir() {
        return Err(format!("'{}' is a folder, not a file", path.display()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "'{}' is {} bytes, which exceeds the 50 MB limit",
            path.display(),
            meta.len()
        ));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "" | "jsonl" | "tsv" | "txt") {
        return Err(format!(
            "'{}': unsupported eval file type '.{ext}'; use .jsonl, .tsv or .txt",
            path.display()
        ));
    }
    let file = File::open(path).map_err(|e| format!("cannot open '{}': {e}", path.display()))?;
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_FILE_BYTES) as usize);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("'{}' exceeds the 50 MB limit", path.display()));
    }
    let raw = validate_utf8_text(path, &bytes)?;
    parse_eval_text(&raw)
}

pub fn parse_eval_text(raw: &str) -> Result<Vec<EvalSample>, String> {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut samples = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let line_no = idx + 1;
        let sample = if trimmed.starts_with('{') {
            parse_json_line(trimmed, line_no)?
        } else {
            parse_tsv_line(trimmed, line_no)?
        };
        samples.push(sample);
    }

    if samples.is_empty() {
        return Err("eval file has no samples".to_owned());
    }
    let ai_count = samples.iter().filter(|s| s.is_ai).count();
    let human_count = samples.len() - ai_count;
    if ai_count == 0 || human_count == 0 {
        return Err(format!(
            "eval file needs both human and ai samples (found {human_count} human, {ai_count} ai)"
        ));
    }
    if ai_count < 2 || human_count < 2 {
        return Err(format!(
            "eval file needs at least 2 human and 2 ai samples for a train and held-out split (found {human_count} human, {ai_count} ai)"
        ));
    }
    Ok(samples)
}

fn parse_label(label: &str, line_no: usize) -> Result<bool, String> {
    match label.trim().to_ascii_lowercase().as_str() {
        "ai" | "1" => Ok(true),
        "human" | "0" => Ok(false),
        other => Err(format!(
            "line {line_no}: unknown label '{other}'; use human, ai, 0 or 1"
        )),
    }
}

fn parse_tsv_line(line: &str, line_no: usize) -> Result<EvalSample, String> {
    let Some((label, text)) = line.split_once('\t') else {
        return Err(format!(
            "line {line_no}: malformed eval line; use JSONL or '<label>\\t<text>'"
        ));
    };
    let is_ai = parse_label(label, line_no)?;
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("line {line_no}: empty sample text"));
    }
    Ok(EvalSample {
        is_ai,
        text: text.to_owned(),
    })
}

fn parse_json_line(line: &str, line_no: usize) -> Result<EvalSample, String> {
    let mut rest = line
        .strip_prefix('{')
        .ok_or_else(|| format!("line {line_no}: expected '{{'"))?;
    let mut label: Option<String> = None;
    let mut text: Option<String> = None;

    loop {
        rest = rest.trim_start();
        if rest.starts_with('}') {
            let tail = rest[1..].trim();
            if !tail.is_empty() {
                return Err(format!("line {line_no}: unexpected trailing text in JSON object"));
            }
            break;
        }
        let (key, after_key) = take_json_string(rest, line_no)?;
        rest = after_key.trim_start();
        rest = rest
            .strip_prefix(':')
            .ok_or_else(|| format!("line {line_no}: expected ':' after key '{key}'"))?
            .trim_start();
        let (val, after_val) = if rest.starts_with('"') {
            take_json_string(rest, line_no)?
        } else if key == "label" {
            let end = rest
                .find(|c: char| matches!(c, ',' | '}' | ' ' | '\t'))
                .unwrap_or(rest.len());
            let token = &rest[..end];
            if token != "0" && token != "1" {
                return Err(format!("line {line_no}: invalid label value '{token}'"));
            }
            (token.to_owned(), &rest[end..])
        } else {
            return Err(format!("line {line_no}: expected string value for '{key}'"));
        };
        match key.as_str() {
            "label" => label = Some(val),
            "text" => text = Some(val),
            other => return Err(format!("line {line_no}: unknown JSON field '{other}'")),
        }
        rest = after_val.trim_start();
        if let Some(after_comma) = rest.strip_prefix(',') {
            rest = after_comma;
            if rest.trim_start().starts_with('}') {
                return Err(format!("line {line_no}: trailing comma in JSON object"));
            }
        } else if !rest.starts_with('}') {
            return Err(format!("line {line_no}: expected ',' or '}}' in JSON object"));
        }
    }

    let label = label.ok_or_else(|| format!("line {line_no}: missing 'label' field"))?;
    let text = text.ok_or_else(|| format!("line {line_no}: missing 'text' field"))?;
    if text.trim().is_empty() {
        return Err(format!("line {line_no}: empty sample text"));
    }
    Ok(EvalSample {
        is_ai: parse_label(&label, line_no)?,
        text,
    })
}

fn take_json_string(input: &str, line_no: usize) -> Result<(String, &str), String> {
    let bytes = input.as_bytes();
    if bytes.first() != Some(&b'"') {
        return Err(format!("line {line_no}: expected quoted JSON string"));
    }
    let mut out = String::new();
    let mut i = 1usize;
    while i < input.len() {
        let ch = input[i..].chars().next().unwrap();
        i += ch.len_utf8();
        match ch {
            '"' => return Ok((out, &input[i..])),
            '\\' => {
                let esc = input[i..]
                    .chars()
                    .next()
                    .ok_or_else(|| format!("line {line_no}: incomplete escape sequence"))?;
                i += esc.len_utf8();
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => {
                        return Err(format!(
                            "line {line_no}: unsupported JSON escape '\\{other}'"
                        ));
                    }
                }
            }
            c => out.push(c),
        }
    }
    Err(format!("line {line_no}: unterminated JSON string"))
}

/// Deterministic stratified split keeping at least one human and one ai sample in each split.
pub fn split_stratified(samples: &[EvalSample]) -> (Vec<&EvalSample>, Vec<&EvalSample>) {
    let (mut ai, mut human) = (Vec::new(), Vec::new());
    for s in samples {
        if s.is_ai {
            ai.push(s);
        } else {
            human.push(s);
        }
    }
    let (mut train, mut held_out) = (Vec::new(), Vec::new());
    for group in [ai, human] {
        let hold = (group.len() / 4).max(1);
        let split_at = group.len() - hold;
        train.extend_from_slice(&group[..split_at]);
        held_out.extend_from_slice(&group[split_at..]);
    }
    (train, held_out)
}

/// Mean absolute error between normalized checker score (0..=1) and label (human=0, ai=1).
pub fn mean_abs_error(samples: &[&EvalSample], weights: &Weights) -> f64 {
    let total: f64 = samples
        .iter()
        .map(|s| {
            let pred = check_text_with_weights(&s.text, weights).score as f64 / 100.0;
            let target = if s.is_ai { 1.0 } else { 0.0 };
            (pred - target).abs()
        })
        .sum();
    total / samples.len() as f64
}

/// Evolves candidate weights on the train split only, then tests the winner once on held-out.
/// Ties on the held-out split are rejected so baseline defaults are only beaten strictly.
pub fn evolve(samples: &[EvalSample], cfg: EvolveConfig) -> Result<EvolveResult, String> {
    if cfg.generations == 0 {
        return Err("--generations must be at least 1".to_owned());
    }
    if cfg.population < 4 {
        return Err("population must be at least 4".to_owned());
    }
    let (train, held_out) = split_stratified(samples);
    if train.is_empty() || held_out.is_empty() {
        return Err("eval file could not form non-empty train and held-out splits".to_owned());
    }

    let baseline = Weights::default().normalized();
    let baseline_train_mae = mean_abs_error(&train, &baseline);
    let mut rng = Rng::new(cfg.seed);

    let mut population = Vec::with_capacity(cfg.population);
    population.push(baseline);
    while population.len() < cfg.population {
        population.push(mutate(baseline, 0.12, &mut rng));
    }

    let mut best_weights = baseline;
    let mut best_train_mae = baseline_train_mae;

    for generation in 0..cfg.generations {
        let mut scored: Vec<(f64, usize, Weights)> = population
            .iter()
            .enumerate()
            .map(|(i, &w)| (mean_abs_error(&train, &w), i, w))
            .collect();
        scored.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        if scored[0].0 < best_train_mae {
            best_train_mae = scored[0].0;
            best_weights = scored[0].2;
        }

        let step = 0.10 * (1.0 - (generation as f64 / cfg.generations as f64) * 0.7);
        let elite_a = scored[0].2;
        let elite_b = scored[1].2;
        population.clear();
        population.push(elite_a);
        population.push(elite_b);
        while population.len() < cfg.population {
            let parent = if population.len() % 2 == 0 {
                elite_a
            } else {
                elite_b
            };
            population.push(mutate(parent, step, &mut rng));
        }
    }

    let baseline_held_out_mae = mean_abs_error(&held_out, &baseline);
    let candidate_held_out_mae = mean_abs_error(&held_out, &best_weights);
    let accepted = decide_accept(baseline_held_out_mae, candidate_held_out_mae);

    Ok(EvolveResult {
        seed: cfg.seed,
        generations: cfg.generations,
        train_count: train.len(),
        held_out_count: held_out.len(),
        baseline_weights: baseline,
        candidate_weights: best_weights,
        baseline_train_mae,
        candidate_train_mae: best_train_mae,
        baseline_held_out_mae,
        candidate_held_out_mae,
        accepted,
    })
}

/// Strictly less than is required so ties keep the baseline.
pub fn decide_accept(baseline_held_out_mae: f64, candidate_held_out_mae: f64) -> bool {
    candidate_held_out_mae < baseline_held_out_mae
}

pub fn format_result(r: &EvolveResult) -> String {
    let verdict = if r.accepted {
        "ACCEPTED (strictly better on held-out split; defaults are NOT modified automatically)"
    } else if r.candidate_held_out_mae == r.baseline_held_out_mae {
        "REJECTED (tie on held-out split; keep baseline)"
    } else {
        "REJECTED (worse on held-out split; keep baseline)"
    };
    let bw = r.baseline_weights;
    let cw = r.candidate_weights;
    format!(
        "Evolve seed: {}, generations: {}\nSplit: {} train, {} held-out (metric: MAE, lower is better)\nBaseline MAE:  train {:.4}, held-out {:.4}\nCandidate MAE: train {:.4}, held-out {:.4}\nBaseline weights:  cliche={:.3} burstiness={:.3} repetition={:.3} formality={:.3} vocab={:.3}\nProposed weights:  cliche={:.3} burstiness={:.3} repetition={:.3} formality={:.3} vocab={:.3}\nDecision: {verdict}\nNote: defaults in check are unchanged, and small local samples are not calibration.",
        r.seed,
        r.generations,
        r.train_count,
        r.held_out_count,
        r.baseline_train_mae,
        r.baseline_held_out_mae,
        r.candidate_train_mae,
        r.candidate_held_out_mae,
        bw.cliche,
        bw.burstiness,
        bw.repetition,
        bw.formality,
        bw.vocab,
        cw.cliche,
        cw.burstiness,
        cw.repetition,
        cw.formality,
        cw.vocab
    )
}

fn mutate(base: Weights, step: f64, rng: &mut Rng) -> Weights {
    let next = Weights {
        cliche: (base.cliche + rng.signed() * step).clamp(0.0, 1.0),
        burstiness: (base.burstiness + rng.signed() * step).clamp(0.0, 1.0),
        repetition: (base.repetition + rng.signed() * step).clamp(0.0, 1.0),
        formality: (base.formality + rng.signed() * step).clamp(0.0, 1.0),
        vocab: (base.vocab + rng.signed() * step).clamp(0.0, 1.0),
    };
    next.normalized()
}

/// Fixed-seed xorshift64 RNG so evolution stays reproducible without external crates.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn signed(&mut self) -> f64 {
        let unit = (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
        unit * 2.0 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_JSONL: &str = "\
# tiny self-written smoke set
{\"label\":\"ai\",\"text\":\"In today's fast-paced world, communication plays a crucial role. Furthermore, teams utilize comprehensive templates to facilitate seamless work. In conclusion, this robust system is a testament to discipline.\"}
{\"label\":\"ai\",\"text\":\"It is important to note that clear standards are not optional. Moreover, organizations leverage structured reviews in order to ensure alignment and foster collaboration. Additionally, leaders delve into nuanced metrics.\"}
{\"label\":\"ai\",\"text\":\"In today's digital age, reliable documentation is pivotal for long-term success. Consequently, leaders utilize clear workflows to facilitate seamless execution. In summary, these multifaceted steps underscore discipline.\"}
{\"label\":\"ai\",\"text\":\"It is worth noting that consistent feedback plays a pivotal role in projects. Furthermore, teams cannot ignore the broader framework in order to maximize alignment. Moreover, these robust practices endure.\"}
{\"label\":\"human\",\"text\":\"Yesterday I tried fixing the old bike brake in the rain. Bad idea. My hands froze and I dropped the bolt under the porch. I've got a lamp, though I can't find it right now.\"}
{\"label\":\"human\",\"text\":\"We drove down to the coast late Friday and missed the turn twice. Didn't matter much. The diner was still open, coffee tasted burnt, and we laughed about the map until midnight.\"}
{\"label\":\"human\",\"text\":\"I baked sourdough for the first time last week. The crust looked great, honestly, even if the middle stayed a bit gummy. Next time I'll let the dough sit longer before cutting it.\"}
{\"label\":\"human\",\"text\":\"My neighbor's cat keeps sitting on my warm laptop lid whenever I leave the room. I bought a decoy box, and she ignored it completely. Typical cat behavior, so I just work at the kitchen table.\"}
";

    #[test]
    fn same_seed_gives_identical_result() {
        let samples = parse_eval_text(SAMPLE_JSONL).unwrap();
        let cfg = EvolveConfig {
            seed: 123,
            generations: 10,
            population: 12,
        };
        let a = evolve(&samples, cfg).unwrap();
        let b = evolve(&samples, cfg).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn ties_on_held_out_are_rejected() {
        assert!(!decide_accept(0.25, 0.25));
        assert!(!decide_accept(0.25, 0.26));
        assert!(decide_accept(0.25, 0.249));
    }

    #[test]
    fn rejects_empty_one_class_and_malformed_eval_files() {
        assert!(parse_eval_text("").unwrap_err().contains("no samples"));
        assert!(parse_eval_text("# only comment\n\n").unwrap_err().contains("no samples"));
        assert!(
            parse_eval_text("ai\tOne sample.\nai\tTwo sample.\n")
                .unwrap_err()
                .contains("both human and ai")
        );
        assert!(
            parse_eval_text("human\tOnly one.\nai\tOnly one.\n")
                .unwrap_err()
                .contains("at least 2")
        );
        assert!(parse_eval_text("bad line without tab\n").unwrap_err().contains("malformed"));
        assert!(
            parse_eval_text("{\"label\":\"ai\",\"text\":\"missing brace")
                .unwrap_err()
                .contains("line 1")
        );
        assert!(
            parse_eval_text("{\"label\":\"robot\",\"text\":\"wrong label\"}")
                .unwrap_err()
                .contains("unknown label")
        );
        assert!(
            parse_eval_text("{\"label\":\"human\",\"text\":\"\"}")
                .unwrap_err()
                .contains("empty")
        );
    }

    #[test]
    fn parses_tsv_with_both_classes_and_formats_disclaimer() {
        let tsv = "\
ai\tFurthermore, organizations utilize robust workflows in order to ensure comprehensive results.
ai\tMoreover, leaders leverage consistent templates to facilitate seamless reviews.
human\tI burnt the toast again and didn't notice until the smoke alarm yelled at me.
human\tWe're heading out after lunch once I find my keys behind the couch.
";
        let samples = parse_eval_text(tsv).unwrap();
        assert_eq!(samples.len(), 4);
        let r = evolve(&samples, EvolveConfig { seed: 7, generations: 5, population: 8 }).unwrap();
        let text = format_result(&r);
        assert!(text.contains("defaults in check are unchanged"));
        assert!(text.contains("not calibration"));
    }
}
