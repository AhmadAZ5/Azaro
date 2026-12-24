//! Optional LLM rewrite pass. Two backends, both reached by running a program, so Polish
//! needs no HTTP library and holds no API keys:
//!   local: Ollama on this PC (`ollama run <model>`), private and offline
//!   cloud: the Claude CLI (`claude -p`), best quality, the text leaves the PC
//! Every reply is checked for meaning drift and scored by the offline checker; the lowest scoring
//! valid rewrite wins, and if none is valid the rule based rewrite is used instead.

use crate::check::check_text;
use crate::rewrite::polish_text;
use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Keeps Ollama and Claude child processes from flashing console windows when run from the GUI.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefineOutcome {
    Rewritten,
    Rejected,
    Failed,
    TooShort,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LlmStats {
    pub rewritten: usize,
    pub rejected: usize,
    pub failed: usize,
    pub skipped_short: usize,
}

impl LlmStats {
    pub fn summary(&self) -> String {
        if self.rewritten == 0 && self.failed > 0 {
            return format!(
                "AI did not run, rules only ({} failed, {} rejected)",
                self.failed, self.rejected
            );
        }
        if self.rewritten == 0 && self.rejected > 0 {
            return format!("AI replies rejected, rules only ({} rejected)", self.rejected);
        }
        if self.rewritten == 0 {
            return "AI skipped, rules only (no eligible paragraphs)".to_owned();
        }
        let mut parts = vec![format!("{} rewritten", self.rewritten)];
        if self.rejected > 0 {
            parts.push(format!("{} rejected", self.rejected));
        }
        if self.failed > 0 {
            parts.push(format!("{} failed", self.failed));
        }
        format!("AI: {}", parts.join(", "))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Local,
    Cloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    General,
    Academic,
    Blog,
    Formal,
    Friendly,
}

impl Style {
    pub fn parse(s: &str) -> Result<Style, String> {
        match s.to_ascii_lowercase().as_str() {
            "general" => Ok(Style::General),
            "academic" => Ok(Style::Academic),
            "blog" => Ok(Style::Blog),
            "formal" => Ok(Style::Formal),
            "friendly" => Ok(Style::Friendly),
            _ => Err(format!("unknown style '{s}'; use general, academic, blog, formal or friendly")),
        }
    }

    fn brief(self) -> &'static str {
        match self {
            Style::General => "clear everyday writing",
            Style::Academic => "careful academic writing in the first person plural or passive where natural, no slang",
            Style::Blog => "relaxed blog writing, direct and conversational",
            Style::Formal => "formal but plain writing, no slang, no stiff filler",
            Style::Friendly => "warm friendly writing, like explaining to a colleague",
        }
    }
}

/// Lowest acceptable score: stop retrying once a rewrite reads this human.
const GOOD_ENOUGH: u8 = 30;
const MAX_TRIES: usize = 3;
/// Paragraphs shorter than this are left to the rules, a model only adds noise there.
const MIN_WORDS: usize = 8;

pub struct Llm {
    pub backend: Backend,
    pub model: String,
    pub style: Style,
    done: Cell<usize>,
    stats: Cell<LlmStats>,
    last_error: RefCell<Option<String>>,
}

impl Llm {
    pub fn new(backend: Backend, model: Option<String>, style: Style) -> Result<Llm, String> {
        let model = match (model, backend) {
            (Some(m), _) => m,
            (None, Backend::Cloud) => "haiku".to_owned(),
            (None, Backend::Local) => default_local_model()?,
        };
        if backend == Backend::Cloud {
            eprintln!("Cloud mode: your text is sent to Claude ({model}). Use --ai local to keep it on this PC.");
        }
        Ok(Llm {
            backend,
            model,
            style,
            done: Cell::new(0),
            stats: Cell::new(LlmStats::default()),
            last_error: RefCell::new(None),
        })
    }

    pub fn stats(&self) -> LlmStats {
        self.stats.get()
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.borrow().clone()
    }

    fn ask(&self, prompt: &str) -> Result<String, String> {
        let raw = match self.backend {
            Backend::Local => {
                let mut c = Command::new(std::env::var("AZARO_OLLAMA").unwrap_or_else(|_| "ollama".into()));
                c.args(["run", &self.model, "--think=false", "--nowordwrap"]);
                run(c, prompt, Duration::from_secs(300))?
            }
            Backend::Cloud => {
                // claude is a .cmd shim on Windows, which only cmd can start
                let mut c = if cfg!(windows) {
                    let mut c = Command::new("cmd");
                    c.args(["/C", "claude"]);
                    c
                } else {
                    Command::new("claude")
                };
                c.args(["-p", "--model", &self.model, "--no-session-persistence", "--disallowedTools", "Bash,Edit,Write,WebFetch,WebSearch"]);
                // a neutral folder, so no project notes are read into the rewrite
                c.current_dir(std::env::temp_dir());
                run(c, prompt, Duration::from_secs(180))?
            }
        };
        Ok(clean_reply(&raw))
    }

    /// Rewrites one paragraph. Returns the final text and how many changes were made.
    pub fn rewrite_paragraph(&self, para: &str) -> (String, usize) {
        let n = self.done.get() + 1;
        self.done.set(n);
        let (text, used_llm, tries, outcome) = refine_detailed(para, self.style, |p| {
            let res = self.ask(p);
            if let Err(ref e) = res {
                let mut slot = self.last_error.borrow_mut();
                if slot.is_none() {
                    *slot = Some(e.clone());
                }
            }
            res
        });
        let mut s = self.stats.get();
        match outcome {
            RefineOutcome::Rewritten => s.rewritten += 1,
            RefineOutcome::Rejected => s.rejected += 1,
            RefineOutcome::Failed => s.failed += 1,
            RefineOutcome::TooShort => s.skipped_short += 1,
        }
        self.stats.set(s);
        eprintln!(
            "  paragraph {n}: {}",
            match outcome {
                RefineOutcome::Rewritten => format!("rewritten by {} ({tries} tr{})", self.model, if tries == 1 { "y" } else { "ies" }),
                RefineOutcome::TooShort => "kept to the rules (too short)".to_owned(),
                RefineOutcome::Rejected => "model reply rejected, rules only".to_owned(),
                RefineOutcome::Failed => "model call failed, rules only".to_owned(),
            }
        );
        let changes = polish_text(para).changes + usize::from(used_llm);
        (text, changes)
    }

    /// Rewrites a whole text block by block (blank line separated). Code, headings, lists,
    /// tables and quotes get the rule pass only.
    pub fn rewrite_text(&self, text: &str) -> (String, usize) {
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let sep = format!("{eol}{eol}");
        let mut changes = 0;
        let mut in_fence = false;
        let mut out: Vec<String> = Vec::new();
        for block in text.split(&sep) {
            let fences = block.lines().filter(|l| l.trim_start().starts_with("```")).count();
            let protected = in_fence || fences > 0 || is_structural(block);
            if fences % 2 == 1 {
                in_fence = !in_fence;
            }
            if protected || block.trim().is_empty() {
                let r = polish_text(block);
                changes += r.changes;
                out.push(r.text);
            } else {
                let (t, c) = self.rewrite_paragraph(block);
                changes += c;
                out.push(t);
            }
        }
        (out.join(&sep), changes)
    }
}

fn is_structural(block: &str) -> bool {
    let first = block.trim_start_matches(['\r', '\n']);
    let t = first.trim_start();
    first.starts_with("    ")
        || first.starts_with('\t')
        || t.starts_with(['#', '|', '>', '<', '!', '[', '`'])
        || t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("---")
        || t.chars().take_while(char::is_ascii_digit).count() > 0 && t.trim_start_matches(|c: char| c.is_ascii_digit()).starts_with(". ")
}

/// Asks for a rewrite up to MAX_TRIES times and keeps the best valid one.
/// Returns (text, whether a model rewrite was used, number of model calls).
pub fn refine(para: &str, style: Style, ask: impl Fn(&str) -> Result<String, String>) -> (String, bool, usize) {
    let (text, used, tries, _) = refine_detailed(para, style, ask);
    (text, used, tries)
}

/// Same as `refine`, also distinguishing model call failures from drift rejections.
pub fn refine_detailed(
    para: &str,
    style: Style,
    ask: impl Fn(&str) -> Result<String, String>,
) -> (String, bool, usize, RefineOutcome) {
    let base = polish_text(para).text;
    if para.split_whitespace().count() < MIN_WORDS {
        return (base, false, 0, RefineOutcome::TooShort);
    }
    let mut best: Option<(u8, String)> = None;
    let mut tries = 0;
    let mut had_error = false;
    for attempt in 0..MAX_TRIES {
        tries += 1;
        let reply = match ask(&build_prompt(style, para, attempt)) {
            Ok(r) => r,
            Err(_) => {
                had_error = true;
                break;
            }
        };
        if !drift_ok(para, &reply) {
            continue;
        }
        let cand = polish_text(&reply).text;
        let score = check_text(&cand).score;
        if best.as_ref().is_none_or(|(s, _)| score < *s) {
            best = Some((score, cand));
        }
        if score <= GOOD_ENOUGH {
            break;
        }
    }
    match best {
        Some((_, t)) => (t, true, tries, RefineOutcome::Rewritten),
        None if had_error => (base, false, tries, RefineOutcome::Failed),
        None => (base, false, tries, RefineOutcome::Rejected),
    }
}

pub fn build_prompt(style: Style, para: &str, attempt: usize) -> String {
    let mut p = format!(
        "Rewrite the paragraph below so it reads like a person wrote it, in {}.\n\
         Keep every fact, number, name, date, quote and link exactly as they are. Add nothing new and drop nothing.\n\
         Keep about the same length. Mix short and long sentences, use contractions where they sound natural, \
         prefer plain words, and avoid stock openers and closers like \"in today's world\" or \"in conclusion\". \
         Do not use em dashes.\n",
        style.brief()
    );
    if attempt > 0 {
        p.push_str(
            "Your last attempt still read as machine written. Be more irregular: vary sentence length a lot, \
             start sentences in different ways, and use simpler words.\n",
        );
    }
    p.push_str("Reply with only the rewritten paragraph, no notes, no quotes, no heading.\n\nParagraph:\n");
    p.push_str(para);
    p
}

/// Strips terminal codes, thinking blocks, wrappers and chatty lead-ins from a model reply.
pub fn clean_reply(raw: &str) -> String {
    let mut s = strip_ansi(raw);
    for (open, close) in [("<think>", "</think>"), ("Thinking...", "...done thinking.")] {
        while let Some(a) = s.find(open) {
            match s[a..].find(close) {
                Some(b) => s.replace_range(a..a + b + close.len(), ""),
                None => {
                    s.truncate(a);
                    break;
                }
            }
        }
    }
    let mut t = s.trim().to_owned();
    if t.starts_with("```") {
        t = t.trim_start_matches('`').trim_start_matches(|c: char| c.is_ascii_alphabetic()).to_owned();
        t = t.trim_end().trim_end_matches('`').trim().to_owned();
    }
    if let Some((first, rest)) = t.split_once('\n') {
        let f = first.trim().to_ascii_lowercase();
        if first.trim_end().ends_with(':') && ["here", "sure", "certainly", "okay", "of course"].iter().any(|w| f.starts_with(w)) {
            t = rest.trim().to_owned();
        }
    }
    if t.len() > 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\u{201c}') && t.ends_with('\u{201d}'))) {
        t = t[t.chars().next().unwrap().len_utf8()..t.len() - t.chars().last().unwrap().len_utf8()].trim().to_owned();
    }
    t.replace(" \u{2014} ", ", ").replace('\u{2014}', ", ")
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\u{1b}' => {
                if it.peek() == Some(&'[') {
                    it.next();
                    for d in it.by_ref() {
                        if ('@'..='~').contains(&d) {
                            break;
                        }
                    }
                }
            }
            '\r' | '\u{2800}'..='\u{28ff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Cheap guard against a model changing the meaning: size, numbers, links and key words must survive.
pub fn drift_ok(orig: &str, new: &str) -> bool {
    let (ow, nw) = (orig.split_whitespace().count() as f64, new.split_whitespace().count() as f64);
    if nw < 1.0 || nw / ow < 0.6 || nw / ow > 1.5 {
        return false;
    }
    let digits = |s: &str| -> Vec<String> {
        let mut v = Vec::new();
        let mut cur = String::new();
        for c in s.chars() {
            if c.is_ascii_digit() {
                cur.push(c);
            } else if !cur.is_empty() {
                v.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            v.push(cur);
        }
        v
    };
    if digits(orig).iter().any(|d| !digits(new).contains(d)) {
        return false;
    }
    if orig.split_whitespace().filter(|w| w.starts_with("http")).any(|u| !new.contains(u.trim_end_matches(['.', ',', ')']))) {
        return false;
    }
    let stems = |s: &str| -> Vec<String> {
        let mut v: Vec<String> = s
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 6)
            .map(|w| w.to_lowercase().chars().take(5).collect())
            .collect();
        v.sort();
        v.dedup();
        v
    };
    let (a, b) = (stems(orig), stems(new));
    // short or fluffy paragraphs have too few content words to compare
    a.len() < 5 || a.iter().filter(|w| b.contains(w)).count() as f64 / a.len() as f64 >= 0.3
}

fn run(mut cmd: Command, input: &str, limit: Duration) -> Result<String, String> {
    let name = format!("{:?}", cmd.get_program());
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().map_err(|e| format!("cannot start {name}: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let data = input.as_bytes().to_vec();
    std::thread::spawn(move || {
        let _ = stdin.write_all(&data);
    });
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    match rx.recv_timeout(limit) {
        Ok(buf) => {
            let status = child.wait().map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("{name} failed ({status})"));
            }
            Ok(String::from_utf8_lossy(&buf).into_owned())
        }
        Err(_) => {
            let _ = child.kill();
            Err(format!("{name} timed out"))
        }
    }
}

fn default_local_model() -> Result<String, String> {
    let program = std::env::var("AZARO_OLLAMA").unwrap_or_else(|_| "ollama".into());
    let mut c = Command::new(&program);
    c.arg("list");
    let out = run(c, "", Duration::from_secs(30))
        .map_err(|e| format!("{e}; install Ollama or set AZARO_OLLAMA to its path"))?;
    out.lines()
        .skip(1)
        .find_map(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .ok_or_else(|| "no local model found; run `ollama pull qwen2.5:7b` or pass --model".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const PARA: &str = "It is important to note that we cannot utilize 3 tools in order to test everything at https://a.io/x today.";

    #[test]
    fn cleans_terminal_noise_and_chatter() {
        let raw = "\u{1b}[?25l\u{2819} \u{1b}[K<think>hmm</think>Here is the rewrite:\n\"We can't use 3 tools \u{2014} not today.\"\r\n";
        assert_eq!(clean_reply(raw), "We can't use 3 tools, not today.");
        assert_eq!(clean_reply("```\nPlain text.\n```"), "Plain text.");
    }

    #[test]
    fn drift_guard_catches_changed_facts_and_size() {
        assert!(drift_ok(PARA, "We can't use 3 tools to test it all at https://a.io/x today, sadly."));
        assert!(!drift_ok(PARA, "We can't use 4 tools to test everything at https://a.io/x today."));
        assert!(!drift_ok(PARA, "We can't use 3 tools to test everything today."));
        assert!(!drift_ok(PARA, "No."));
        assert!(!drift_ok(PARA, &"word ".repeat(60)));
    }

    #[test]
    fn drift_guard_rejects_an_unrelated_rewrite_of_a_long_paragraph() {
        let orig = "The committee approved the hydroelectric infrastructure proposal after reviewing environmental assessments, \
                    financial projections, regional employment forecasts, and community feedback gathered throughout the spring.";
        assert!(!drift_ok(orig, "My neighbour bought a new bicycle yesterday and then complained about the weather for hours, honestly."));
        assert!(drift_ok(orig, "After going through the environmental assessments, financial projections, regional employment forecasts and community feedback from spring, the committee approved the hydroelectric infrastructure proposal."));
    }

    #[test]
    fn keeps_best_valid_reply_and_stops_when_good_enough() {
        let calls = RefCell::new(0);
        let (text, used, tries) = refine(PARA, Style::General, |_| {
            *calls.borrow_mut() += 1;
            Ok("We can't use 3 tools to test it all at https://a.io/x today, which is a shame. Maybe next week.".into())
        });
        assert!(used);
        assert_eq!(tries, *calls.borrow());
        assert!(tries <= MAX_TRIES);
        assert!(text.contains("3 tools"));
    }

    #[test]
    fn falls_back_to_rules_when_every_reply_drifts_or_the_model_fails() {
        let rules = polish_text(PARA).text;
        let (t, used, _) = refine(PARA, Style::General, |_| Ok("Something else entirely, with 99 new facts.".into()));
        assert!(!used);
        assert_eq!(t, rules);
        let (t, used, tries) = refine(PARA, Style::General, |_| Err("down".into()));
        assert!(!used);
        assert_eq!(tries, 1);
        assert_eq!(t, rules);
    }

    #[test]
    fn short_paragraphs_never_reach_the_model() {
        let (_, used, tries) = refine("Too short.", Style::General, |_| panic!("must not be called"));
        assert!(!used);
        assert_eq!(tries, 0);
    }

    #[test]
    fn retry_prompt_is_stricter_and_styles_parse() {
        assert!(!build_prompt(Style::General, "x", 0).contains("last attempt"));
        assert!(build_prompt(Style::Blog, "x", 1).contains("last attempt"));
        assert_eq!(Style::parse("Academic").unwrap(), Style::Academic);
        assert!(Style::parse("pirate").is_err());
    }

    #[test]
    fn structural_blocks_are_recognised() {
        for b in ["# Title", "- item", "1. item", "> quote", "| a | b |", "    code", "![img](x.png)"] {
            assert!(is_structural(b), "{b}");
        }
        assert!(!is_structural("Plain paragraph text here."));
    }

    #[test]
    fn refine_detailed_distinguishes_failed_rejected_rewritten_and_short() {
        let (_, _, _, o_short) = refine_detailed("Too short.", Style::General, |_| panic!("skip"));
        assert_eq!(o_short, RefineOutcome::TooShort);

        let (_, _, _, o_fail) = refine_detailed(PARA, Style::General, |_| Err("offline".into()));
        assert_eq!(o_fail, RefineOutcome::Failed);

        let (_, _, _, o_rej) = refine_detailed(PARA, Style::General, |_| Ok("No facts here.".into()));
        assert_eq!(o_rej, RefineOutcome::Rejected);

        let (_, used, _, o_ok) = refine_detailed(PARA, Style::General, |_| {
            Ok("We can't use 3 tools to test it all at https://a.io/x today, sadly.".into())
        });
        assert!(used);
        assert_eq!(o_ok, RefineOutcome::Rewritten);

        let fail_all = LlmStats { rewritten: 0, rejected: 0, failed: 2, skipped_short: 0 };
        assert!(fail_all.summary().contains("AI did not run, rules only"));
        assert!(fail_all.summary().contains("2 failed"));

        let rej_all = LlmStats { rewritten: 0, rejected: 3, failed: 0, skipped_short: 0 };
        assert!(rej_all.summary().contains("AI replies rejected, rules only"));

        let mixed = LlmStats { rewritten: 2, rejected: 1, failed: 1, skipped_short: 0 };
        assert_eq!(mixed.summary(), "AI: 2 rewritten, 1 rejected, 1 failed");
    }
}
