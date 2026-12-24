use crate::vocab;
use std::collections::{HashMap, HashSet};

/// Plain warning required whenever an offline check score is shown.
pub const ESTIMATE_DISCLAIMER: &str =
    "Note: this score is an offline heuristic estimate, not proof.";

/// Signal weights for scoring. Normalized to sum to 1.0 inside scoring;
/// non-positive or non-finite totals fall back to `Default`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weights {
    pub cliche: f64,
    pub burstiness: f64,
    pub repetition: f64,
    pub formality: f64,
    pub vocab: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            cliche: 0.34,
            burstiness: 0.22,
            repetition: 0.14,
            formality: 0.18,
            vocab: 0.12,
        }
    }
}

impl Weights {
    /// Clamps negative/non-finite entries to 0 and scales remaining weights to sum to 1.0.
    pub fn normalized(self) -> Self {
        let clean = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        let (cliche, burstiness, repetition, formality, vocab) = (
            clean(self.cliche),
            clean(self.burstiness),
            clean(self.repetition),
            clean(self.formality),
            clean(self.vocab),
        );
        let sum = cliche + burstiness + repetition + formality + vocab;
        if sum <= 0.0 {
            return Self::default();
        }
        Self {
            cliche: cliche / sum,
            burstiness: burstiness / sum,
            repetition: repetition / sum,
            formality: formality / sum,
            vocab: vocab / sum,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentenceFlag {
    pub index: usize,
    pub text: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SignalBreakdown {
    pub cliche_hits: usize,
    pub cliche_per_100: f64,
    pub vocab_hits: usize,
    pub vocab_per_100: f64,
    pub vocab_weight_sum: f64,
    pub sentence_count: usize,
    pub avg_sentence_words: f64,
    pub sentence_len_cv: f64,
    pub repeated_trigram_ratio: f64,
    pub repeated_opener_ratio: f64,
    pub contraction_count: usize,
    pub uncontracted_count: usize,
    pub formal_transition_per_100: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckReport {
    pub score: u8,
    pub verdict: &'static str,
    pub word_count: usize,
    pub low_confidence: bool,
    pub signals: SignalBreakdown,
    pub flagged_sentences: Vec<SentenceFlag>,
    pub disclaimer: &'static str,
}

const AI_PHRASES: &[&str] = &[
    "it is important to note",
    "it's important to note",
    "it is worth noting",
    "it's worth noting",
    "it should be noted",
    "it is worth mentioning",
    "in today's",
    "fast-paced world",
    "digital age",
    "plays a crucial role",
    "plays a pivotal role",
    "plays an important role",
    "delve into",
    "delving into",
    "tapestry",
    "testament to",
    "comprehensive",
    "leverage",
    "utilize",
    "facilitate",
    "groundbreaking",
    "seamless",
    "seamlessly",
    "robust",
    "multifaceted",
    "unlock the",
    "embark on",
    "in conclusion",
    "to summarize",
    "in summary",
    "in order to",
    "due to the fact",
    "a wide range of",
    "a wide variety of",
    "moreover",
    "furthermore",
    "additionally",
];

const FORMAL_TRANSITIONS: &[&str] = &[
    "furthermore",
    "moreover",
    "additionally",
    "consequently",
    "nevertheless",
    "nonetheless",
    "subsequently",
    "therefore",
    "thus",
    "hence",
];

const UNCONTRACTED_PAIRS: &[&str] = &[
    "cannot",
    "can not",
    "do not",
    "does not",
    "did not",
    "is not",
    "are not",
    "was not",
    "were not",
    "will not",
    "would not",
    "should not",
    "could not",
    "have not",
    "has not",
    "had not",
    "it is",
    "that is",
    "there is",
    "they are",
    "we are",
    "you are",
    "i am",
    "i have",
    "i will",
];

/// Scores AI-like patterns using local heuristics only (no network, no model download).
pub fn check_text(input: &str) -> CheckReport {
    check_text_with_weights(input, &Weights::default())
}

/// Scores AI-like patterns with caller-supplied signal weights (normalized internally).
/// Keeps the heuristic estimate disclaimer attached to every report.
pub fn check_text_with_weights(input: &str, weights: &Weights) -> CheckReport {
    let w = weights.normalized();
    let prose = strip_code_blocks(input);
    let words = extract_words(&prose);
    let word_count = words.len();
    let lower_prose = prose.to_ascii_lowercase();

    let cliche_spans = find_phrase_spans(&lower_prose, AI_PHRASES);
    let cliche_hits = cliche_spans.len();
    let cliche_per_100 = percentage_per_100(cliche_hits, word_count);
    let cliche_sub = (cliche_per_100 / 4.5).clamp(0.0, 1.0);

    // Skip vocab spans that overlap an AI_PHRASES match so words like "robust"
    // or "crucial" inside "plays a crucial role" are never counted twice.
    let vocab_matches = find_vocab_matches(&lower_prose, &cliche_spans);
    let vocab_hits = vocab_matches.len();
    let vocab_per_100 = percentage_per_100(vocab_hits, word_count);
    // Use fold(0.0) instead of sum() because f64::sum starts at -0.0 on empty iterators.
    let vocab_weight_sum: f64 = vocab_matches.iter().fold(0.0, |a, m| a + m.weight);
    let vocab_weighted_per_100 = if word_count == 0 {
        0.0
    } else {
        (vocab_weight_sum * 100.0) / word_count as f64
    };
    let vocab_sub = (vocab_weighted_per_100 / 25.0).clamp(0.0, 1.0);

    let sentences = split_sentences(&prose);
    let sentence_count = sentences.len();
    let sent_lengths: Vec<f64> = sentences
        .iter()
        .map(|s| extract_words(s).len() as f64)
        .filter(|&n| n > 0.0)
        .collect();

    let (avg_sentence_words, sentence_len_cv, burstiness_sub) =
        sentence_burstiness(&sent_lengths);

    let repeated_trigram_ratio = trigram_repetition(&words);
    let repeated_opener_ratio = opener_repetition(&sentences);
    let repetition_sub =
        (repeated_trigram_ratio * 2.5 * 0.45 + repeated_opener_ratio * 1.8 * 0.55).clamp(0.0, 1.0);

    let contraction_count = words.iter().filter(|w| is_contraction(w)).count();
    let uncontracted_count = count_phrase_hits(&lower_prose, UNCONTRACTED_PAIRS);
    let formal_hits = count_phrase_hits(&lower_prose, FORMAL_TRANSITIONS);
    let formal_transition_per_100 = percentage_per_100(formal_hits, word_count);

    let uncontracted_share = if contraction_count + uncontracted_count > 0 {
        uncontracted_count as f64 / (contraction_count + uncontracted_count) as f64
    } else if word_count >= 35 {
        0.7
    } else {
        0.25
    };
    let formality_sub = (0.65 * uncontracted_share
        + 0.35 * (formal_transition_per_100 / 2.5).clamp(0.0, 1.0))
    .clamp(0.0, 1.0);

    let raw = w.cliche * cliche_sub
        + w.burstiness * burstiness_sub
        + w.repetition * repetition_sub
        + w.formality * formality_sub
        + w.vocab * vocab_sub;
    let score = (raw * 100.0).round().clamp(0.0, 100.0) as u8;

    let verdict = match score {
        0..=29 => "Likely human-written",
        30..=59 => "Mixed or uncertain",
        _ => "Strong AI-like patterns",
    };

    let flagged_sentences = flag_sentences(&sentences);

    CheckReport {
        score,
        verdict,
        word_count,
        low_confidence: word_count < 25,
        signals: SignalBreakdown {
            cliche_hits,
            cliche_per_100,
            vocab_hits,
            vocab_per_100,
            vocab_weight_sum,
            sentence_count,
            avg_sentence_words,
            sentence_len_cv,
            repeated_trigram_ratio,
            repeated_opener_ratio,
            contraction_count,
            uncontracted_count,
            formal_transition_per_100,
        },
        flagged_sentences,
        disclaimer: ESTIMATE_DISCLAIMER,
    }
}

fn strip_code_blocks(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_fence = false;
    for line in input.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn extract_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || (ch == '\'' && !current.is_empty()) {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            while current.ends_with('\'') {
                current.pop();
            }
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        }
    }
    while current.ends_with('\'') {
        current.pop();
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();

    for (i, &ch) in chars.iter().enumerate() {
        if ch == '\n' {
            if !current.trim().is_empty() {
                sentences.push(std::mem::take(&mut current));
            }
            continue;
        }
        current.push(ch);
        if matches!(ch, '.' | '!' | '?') {
            let next_is_space_or_end = chars.get(i + 1).is_none_or(|c| c.is_whitespace());
            if next_is_space_or_end && !ends_with_abbreviation(&current) {
                let trimmed = current.trim().to_owned();
                if !trimmed.is_empty() {
                    sentences.push(trimmed);
                }
                current.clear();
            }
        }
    }
    if !current.trim().is_empty() {
        sentences.push(current.trim().to_owned());
    }
    sentences
}

fn ends_with_abbreviation(s: &str) -> bool {
    let lower = s.trim_end().to_ascii_lowercase();
    ["e.g.", "i.e.", "dr.", "mr.", "ms.", "mrs.", "vs.", "etc."]
        .iter()
        .any(|abbr| lower.ends_with(abbr))
}

fn sentence_burstiness(lengths: &[f64]) -> (f64, f64, f64) {
    if lengths.is_empty() {
        return (0.0, 0.0, 0.25);
    }
    let n = lengths.len() as f64;
    let mean = lengths.iter().sum::<f64>() / n;
    if lengths.len() < 3 || mean == 0.0 {
        return (mean, 0.0, 0.25);
    }
    let var = lengths
        .iter()
        .map(|x| {
            let d = x - mean;
            d * d
        })
        .sum::<f64>()
        / n;
    let cv = var.sqrt() / mean;
    let raw = ((0.55 - cv) / 0.35).clamp(0.0, 1.0);
    // Short bullet-like lines have low variance naturally; weight full-sentence prose higher.
    let weight = if (12.0..=26.0).contains(&mean) {
        1.0
    } else {
        0.65
    };
    (mean, cv, raw * weight)
}

fn trigram_repetition(words: &[String]) -> f64 {
    if words.len() < 6 {
        return 0.0;
    }
    let mut counts: HashMap<(&str, &str, &str), usize> = HashMap::new();
    let total = words.len() - 2;
    for win in words.windows(3) {
        *counts.entry((&win[0], &win[1], &win[2])).or_insert(0) += 1;
    }
    let repeated: usize = counts.values().filter(|&&c| c > 1).map(|&c| c - 1).sum();
    repeated as f64 / total as f64
}

fn opener_repetition(sentences: &[String]) -> f64 {
    if sentences.len() < 3 {
        return 0.0;
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut valid = 0usize;
    for s in sentences {
        let ws = extract_words(s);
        if ws.is_empty() {
            continue;
        }
        valid += 1;
        let key = if ws.len() >= 2 {
            format!("{} {}", ws[0], ws[1])
        } else {
            ws[0].clone()
        };
        *counts.entry(key).or_insert(0) += 1;
    }
    if valid < 3 {
        return 0.0;
    }
    let repeated: usize = counts.values().filter(|&&c| c > 1).map(|&c| c - 1).sum();
    repeated as f64 / valid as f64
}

struct VocabMatch<'a> {
    term: &'a str,
    weight: f64,
}

fn find_phrase_spans(lower_text: &str, phrases: &[&str]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for &phrase in phrases {
        let mut pos = 0usize;
        while let Some(rel) = lower_text[pos..].find(phrase) {
            let start = pos + rel;
            let end = start + phrase.len();
            if is_word_bounded(lower_text, start, end) {
                spans.push((start, end));
            }
            pos = end;
        }
    }
    spans
}

fn find_vocab_matches(lower_text: &str, excluded_spans: &[(usize, usize)]) -> Vec<VocabMatch<'static>> {
    let mut matches = Vec::new();
    for &(term, weight) in vocab::AI_VOCAB {
        let mut pos = 0usize;
        while let Some(rel) = lower_text[pos..].find(term) {
            let start = pos + rel;
            let end = start + term.len();
            let overlaps = excluded_spans.iter().any(|&(s, e)| start < e && end > s);
            if is_word_bounded(lower_text, start, end) && !overlaps {
                matches.push(VocabMatch { term, weight });
            }
            pos = end;
        }
    }
    matches
}

fn is_word_bounded(text: &str, start: usize, end: usize) -> bool {
    let left_ok = text[..start]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '\'');
    let right_ok = text[end..]
        .chars()
        .next()
        .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '\'');
    left_ok && right_ok
}

fn count_phrase_hits(lower_text: &str, phrases: &[&str]) -> usize {
    find_phrase_spans(lower_text, phrases).len()
}

fn opener_key(sentence: &str) -> Option<String> {
    let ws = extract_words(sentence);
    if ws.is_empty() {
        return None;
    }
    Some(if ws.len() >= 2 {
        format!("{} {}", ws[0], ws[1])
    } else {
        ws[0].clone()
    })
}

fn unique_slice_terms(text: &str, spans: &[(usize, usize)]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &(s, e) in spans {
        let term = &text[s..e];
        if seen.insert(term) {
            out.push(term.to_owned());
        }
    }
    out
}

fn flag_sentences(sentences: &[String]) -> Vec<SentenceFlag> {
    let mut opener_counts: HashMap<String, usize> = HashMap::new();
    let keys: Vec<Option<String>> = sentences.iter().map(|s| opener_key(s)).collect();
    if sentences.len() >= 3 {
        for key in keys.iter().flatten() {
            *opener_counts.entry(key.clone()).or_insert(0) += 1;
        }
    }

    let mut flagged = Vec::new();
    for (idx, sentence) in sentences.iter().enumerate() {
        let lower = sentence.to_ascii_lowercase();
        let mut reasons = Vec::new();

        let ai_spans = find_phrase_spans(&lower, AI_PHRASES);
        if !ai_spans.is_empty() {
            let terms = unique_slice_terms(&lower, &ai_spans);
            reasons.push(format!("AI phrase: {}", terms.join(", ")));
        }

        let vocab_hits = find_vocab_matches(&lower, &ai_spans);
        if !vocab_hits.is_empty() {
            let mut seen = HashSet::new();
            let mut terms = Vec::new();
            for m in vocab_hits {
                if seen.insert(m.term) {
                    terms.push(m.term);
                }
            }
            reasons.push(format!("AI-favored word: {}", terms.join(", ")));
        }

        let formal_spans: Vec<(usize, usize)> = find_phrase_spans(&lower, FORMAL_TRANSITIONS)
            .into_iter()
            .filter(|&(fs, fe)| !ai_spans.iter().any(|&(s, e)| fs < e && fe > s))
            .collect();
        if !formal_spans.is_empty() {
            let terms = unique_slice_terms(&lower, &formal_spans);
            reasons.push(format!("formal transition: {}", terms.join(", ")));
        }

        if let Some(key) = &keys[idx] {
            if opener_counts.get(key).copied().unwrap_or(0) > 1 {
                reasons.push(format!("repeated opener: \"{key}\""));
            }
        }

        let uncontracted = count_phrase_hits(&lower, UNCONTRACTED_PAIRS);
        if uncontracted >= 2 {
            reasons.push(format!("uncontracted phrasing ({uncontracted})"));
        }

        if !reasons.is_empty() {
            flagged.push(SentenceFlag {
                index: idx + 1,
                text: sentence.clone(),
                reasons,
            });
        }
    }
    flagged
}

fn is_contraction(word: &str) -> bool {
    word.contains('\'')
        && (word.ends_with("n't")
            || word.ends_with("'re")
            || word.ends_with("'ve")
            || word.ends_with("'m")
            || word.ends_with("'ll")
            || word.ends_with("'d")
            || matches!(word, "it's" | "that's" | "there's" | "he's" | "she's"))
}

fn percentage_per_100(hits: usize, word_count: usize) -> f64 {
    if word_count == 0 {
        return 0.0;
    }
    (hits as f64 * 100.0) / word_count as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::polish_text;

    const AI_SAMPLE: &str = "\
In today's fast-paced world, effective communication plays a crucial role in building reliable software teams. \
It is important to note that clear documentation is not merely optional for long-term success. \
Furthermore, organizations can utilize structured templates in order to ensure comprehensive coverage across all projects. \
Moreover, leaders must leverage consistent reviews to facilitate seamless collaboration among engineering groups. \
Additionally, teams should ascertain that every requirement is documented before development commences. \
In conclusion, adopting these robust practices is a testament to disciplined engineering culture.";

    const HUMAN_SAMPLE: &str = "\
Yesterday I tried fixing the old bike brake in the rain. Bad idea. \
My hands froze after ten minutes, and I dropped the tiny bolt somewhere under the porch steps where the mud sits thickest. \
I've got a flashlight, though I can't find it right now, so the ride to the shop has to wait till tomorrow morning. \
Honestly, walking takes twenty minutes anyway and I don't mind the quiet streets before traffic wakes up.";

    #[test]
    fn scores_ai_sample_higher_than_human_sample() {
        let ai_report = check_text(AI_SAMPLE);
        let human_report = check_text(HUMAN_SAMPLE);

        assert!(
            ai_report.score > human_report.score,
            "expected AI score ({}) > human score ({})",
            ai_report.score,
            human_report.score
        );
        assert!(ai_report.score >= 60, "expected high AI score, got {}", ai_report.score);
        assert!(human_report.score <= 30, "expected low human score, got {}", human_report.score);
        assert!(ai_report.disclaimer.contains("estimate"));
        assert!(human_report.disclaimer.contains("estimate"));
    }

    #[test]
    fn polishing_ai_sample_reduces_ai_score() {
        let before = check_text(AI_SAMPLE);
        let polished = polish_text(AI_SAMPLE);
        let after = check_text(&polished.text);

        assert!(
            after.score < before.score,
            "expected polished score ({}) < original score ({})",
            after.score,
            before.score
        );
    }

    #[test]
    fn vocab_signal_skips_ai_phrase_overlaps_and_matches_hyphenated_terms() {
        // "robust" is in AI_PHRASES and GPTHero; "crucial" sits inside "plays a crucial role".
        let overlap_only = "This robust system plays a crucial role in real-time updates.";
        let report = check_text(overlap_only);
        assert_eq!(report.signals.cliche_hits, 2);
        // Only "real-time" should count toward vocab, not "robust" or "crucial".
        assert_eq!(report.signals.vocab_hits, 1);
        assert!(report.signals.vocab_weight_sum > 0.0);
    }

    #[test]
    fn flags_sentences_with_plain_reasons_and_repeated_openers() {
        let text = "\
We built a simple tool to parse logs. \
We built a second helper for CSV files. \
Furthermore, this reliable workflow underscores real-world gains.";
        let report = check_text(text);
        assert_eq!(report.flagged_sentences.len(), 3);
        assert!(
            report.flagged_sentences[0]
                .reasons
                .iter()
                .any(|r| r.contains("repeated opener"))
        );
        assert!(
            report.flagged_sentences[2]
                .reasons
                .iter()
                .any(|r| r.contains("AI phrase") && r.contains("furthermore"))
        );
        assert!(
            report.flagged_sentences[2]
                .reasons
                .iter()
                .any(|r| r.contains("AI-favored word"))
        );
    }

    #[test]
    fn weights_normalize_and_reject_non_positive_totals() {
        let fallback = Weights {
            cliche: -1.0,
            burstiness: 0.0,
            repetition: f64::NAN,
            formality: 0.0,
            vocab: 0.0,
        }
        .normalized();
        assert_eq!(fallback, Weights::default());

        let vocab_only = Weights {
            cliche: 0.0,
            burstiness: 0.0,
            repetition: 0.0,
            formality: 0.0,
            vocab: 1.0,
        };
        let high_vocab = check_text_with_weights("This genuinely underscores broader insights.", &vocab_only);
        let no_vocab = check_text_with_weights("Simple toast and warm tea.", &vocab_only);
        assert!(high_vocab.score > no_vocab.score);
    }
}
