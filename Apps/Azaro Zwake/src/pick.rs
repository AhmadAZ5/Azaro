// Task filter: sorts ordinary global and /main tasks by rules first, then a short-timeout haiku call only when unsure
use crate::claude;
use crate::link::{self, Stopper};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

pub const HAIKU_TIMEOUT: Duration = Duration::from_secs(4);

const CLASSIFY_SYSTEM: &str = "Classify this user task into one word only: cheap, normal, or team. \
cheap = quick answer, lookup, explanation, or greeting. \
normal = single-agent code change, bug fix, or feature. \
team = large multi-file, risky, or build-and-review job. \
Reply with exactly one lowercase word: cheap, normal, or team.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Free,
    Cheap,
    Normal,
    Opus,
    Team,
}

impl Tier {
    pub fn claude_model(self) -> &'static str {
        match self {
            Tier::Cheap => "haiku",
            Tier::Free | Tier::Normal | Tier::Team => "sonnet",
            Tier::Opus => "opus",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tier::Free => "free",
            Tier::Cheap => "haiku",
            Tier::Normal => "sonnet",
            Tier::Opus => "opus",
            Tier::Team => "team",
        }
    }

    /// Parses Eng.Awni's /pick override word
    pub fn parse_override(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "free" | "omni" => Some(Tier::Free),
            "haiku" | "cheap" => Some(Tier::Cheap),
            "sonnet" | "normal" => Some(Tier::Normal),
            "opus" => Some(Tier::Opus),
            "team" => Some(Tier::Team),
            _ => None,
        }
    }

    /// Parses haiku's one-word reply. Opus is never accepted here so an unsure task cannot climb to Opus
    pub fn parse_classifier(reply: &str) -> Option<Self> {
        let word = reply
            .split_whitespace()
            .next()?
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_ascii_lowercase();
        match word.as_str() {
            "cheap" | "haiku" => Some(Tier::Cheap),
            "normal" | "sonnet" => Some(Tier::Normal),
            "team" => Some(Tier::Team),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub tier: Tier,
    pub model: &'static str,
    pub free_model: Option<String>,
    pub fallback_model: &'static str,
    pub team_line: Option<String>,
    pub reason: String,
    pub used_haiku: bool,
}

impl Pick {
    pub fn effective_model(&self) -> &str {
        self.free_model.as_deref().unwrap_or(self.model)
    }
}

fn has_word(lower: &str, word: &str) -> bool {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .any(|w| w == word)
}

fn has_any_word(lower: &str, words: &[&str]) -> bool {
    words.iter().any(|w| has_word(lower, w))
}

fn has_any_phrase(lower: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| lower.contains(p))
}

fn is_pure_definition_question(lower: &str) -> bool {
    let starts = ["what is ", "what are ", "who is ", "define ", "meaning of "].iter().any(|p| lower.starts_with(p));
    let action_verbs = ["audit", "fix", "build", "implement", "design", "review", "harden", "add", "update", "refactor", "secure", "rewrite", "migrate", "test", "check"];
    starts && lower.len() <= 140 && !has_any_word(lower, &action_verbs)
}

/// Builds a TEAM line that reuses group::proposal and start_group without adding a second path
pub fn team_line(lead: &str, existing: &[(&str, bool, bool)]) -> String {
    let gemini = existing
        .iter()
        .find(|(name, is_gemini, able)| *is_gemini && *able && !name.eq_ignore_ascii_case(lead))
        .map(|(name, _, _)| format!("{name}=gemini"));
    let member = gemini.unwrap_or_else(|| {
        if !lead.eq_ignore_ascii_case("sara") {
            "sara=gemini".to_string()
        } else if let Some((name, _, _)) = existing.iter().find(|(name, _, able)| *able && !name.eq_ignore_ascii_case(lead)) {
            format!("{name}=haiku")
        } else {
            "omar=haiku".to_string()
        }
    });
    format!("TEAM task: {member}")
}

/// Rule-only first pass: returns None when unsure so option b can ask haiku
pub fn rules(task: &str) -> Option<(Tier, &'static str)> {
    let trimmed = task.trim();
    if trimmed.is_empty() {
        return Some((Tier::Cheap, "empty note gets haiku"));
    }
    let lower = trimmed.to_ascii_lowercase();

    // Hard-gated Opus triggers: explicit security, architecture, or big refactors only
    const SECURITY_WORDS: &[&str] = &[
        "security", "vulnerability", "vulnerabilities", "hardening", "harden", "encryption", "encrypt",
        "decrypt", "authentication", "authorization", "auth", "oauth", "jwt", "rbac", "xss", "csrf",
        "exploit", "penetration", "pentest", "cve",
    ];
    const SECURITY_PHRASES: &[&str] = &["sql injection", "threat model", "security audit", "security review"];
    const ARCH_WORDS: &[&str] = &["architecture", "architect", "redesign", "cross-cutting"];
    const ARCH_PHRASES: &[&str] = &["system design"];
    const BIG_REFACTOR_PHRASES: &[&str] = &[
        "big refactor", "major refactor", "full refactor", "deep refactor", "refactor the whole",
        "refactor the entire", "refactor across", "whole codebase", "entire codebase",
        "across the codebase", "across all modules", "database migration", "schema migration",
    ];
    const BIG_REFACTOR_WORDS: &[&str] = &["rewrite", "overhaul"];

    if !is_pure_definition_question(&lower) {
        if has_any_word(&lower, SECURITY_WORDS) || has_any_phrase(&lower, SECURITY_PHRASES) {
            return Some((Tier::Opus, "security needs opus"));
        }
        if has_any_word(&lower, ARCH_WORDS) || has_any_phrase(&lower, ARCH_PHRASES) {
            return Some((Tier::Opus, "architecture needs opus"));
        }
        if has_any_phrase(&lower, BIG_REFACTOR_PHRASES) || has_any_word(&lower, BIG_REFACTOR_WORDS) {
            return Some((Tier::Opus, "big refactor needs opus"));
        }
    }

    // Explicit big / multi-part / build-and-review tasks get the smallest team
    const TEAM_PHRASES: &[&str] = &[
        "build and review", "build and test", "design and implement", "frontend and backend",
        "end to end", "end-to-end", "whole app", "full app", "entire app", "several files",
        "multiple files", "multi-file", "across files", "use a team", "with a team",
        "need a team", "as a team",
    ];
    const BUILD_VERBS: &[&str] = &[
        "fix", "bug", "add", "implement", "write", "edit", "update", "change", "create",
        "build", "test", "debug", "solve", "finish", "polish", "patch", "wire", "connect", "support",
    ];
    if has_any_phrase(&lower, TEAM_PHRASES)
        || (trimmed.len() > 240 && BUILD_VERBS.iter().filter(|v| has_word(&lower, v)).count() >= 2)
    {
        return Some((Tier::Team, "big or multi-part job gets a small team"));
    }

    // Quick greetings, short lookups, questions without edit verbs, and tiny doc/typo fixes get haiku
    let clean_word = lower.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ' ');
    if matches!(clean_word, "hi" | "hello" | "hey" | "yo" | "thanks" | "thank you" | "ty" | "ok" | "okay" | "cool" | "nice" | "great" | "yes" | "no" | "sure") {
        return Some((Tier::Cheap, "quick reply gets haiku"));
    }
    let question_start = [
        "what ", "what's ", "whats ", "why ", "who ", "when ", "where ", "which ", "how ",
        "is ", "are ", "can ", "could ", "does ", "do ", "did ", "explain ", "summarize ",
        "summarise ", "describe ", "list ", "show ", "find ", "tell me ", "status",
    ]
    .iter()
    .any(|p| lower.starts_with(p));
    if trimmed.len() <= 160 && (question_start || trimmed.ends_with('?')) && !has_any_word(&lower, BUILD_VERBS) {
        return Some((Tier::Cheap, "quick question gets haiku"));
    }
    if trimmed.len() <= 120 && has_any_word(&lower, &["typo", "typos", "spelling", "whitespace"]) {
        return Some((Tier::Cheap, "small text fix gets haiku"));
    }
    const SMALL_POLISH_WORDS: &[&str] = &["polish", "tweak", "tidy", "minor", "small", "tiny", "spacing", "padding", "wording"];
    const BIG_SCOPE_PHRASES: &[&str] = &["full project", "whole project", "entire project", "new app", "from scratch"];
    if trimmed.len() <= 160 && has_any_word(&lower, SMALL_POLISH_WORDS) && !has_any_phrase(&lower, BIG_SCOPE_PHRASES) {
        return Some((Tier::Cheap, "small polish request gets haiku"));
    }

    // Clear single-agent build or fix tasks go to sonnet
    if trimmed.len() <= 240 && has_any_word(&lower, BUILD_VERBS) {
        return Some((Tier::Normal, "normal build or fix gets sonnet"));
    }

    None
}

/// True when a message asks for work or edits rather than a greeting or pure question
pub fn is_checkin_task(task: &str) -> bool {
    match rules(task) {
        Some((Tier::Cheap, "empty note gets haiku" | "quick reply gets haiku" | "quick question gets haiku")) => false,
        Some(_) | None => true,
    }
}

/// True for quick questions, greetings, tiny text fixes, or small polish asks that stay solo
pub fn is_quick_ask(task: &str) -> bool {
    matches!(rules(task), Some((Tier::Cheap, _)))
}

/// True when a right-hand check-in reply asks Eng.Awni for go before changing files
pub fn asks_for_go(reply: &str) -> bool {
    let lower = reply.to_ascii_lowercase();
    has_word(&lower, "go")
        && (lower.contains("ask")
            || lower.contains("say go")
            || lower.contains("reply go")
            || lower.contains("type go")
            || lower.contains("send go")
            || lower.contains("for go")
            || lower.contains("wait")
            || lower.contains("confirm")
            || lower.contains("ready")
            || lower.contains("before")
            || lower.contains('?'))
}

fn build_pick(tier: Tier, reason: impl Into<String>, used_haiku: bool, lead: &str, existing: &[(&str, bool, bool)], free_models: &[String]) -> Pick {
    let fallback_model = tier.claude_model();
    let team_line = (tier == Tier::Team).then(|| team_line(lead, existing));
    if matches!(tier, Tier::Free | Tier::Cheap | Tier::Normal)
        && let Some(free) = free_models.first()
    {
        let why = if tier == Tier::Free {
            reason.into()
        } else {
            format!("free OmniRoute model first (falls back to {fallback_model})")
        };
        return Pick {
            tier: Tier::Free,
            model: fallback_model,
            free_model: Some(free.clone()),
            fallback_model,
            team_line: None,
            reason: why,
            used_haiku,
        };
    }
    if tier == Tier::Free {
        return Pick {
            tier: Tier::Normal,
            model: "sonnet",
            free_model: None,
            fallback_model: "sonnet",
            team_line: None,
            reason: "no free OmniRoute models available, using sonnet".into(),
            used_haiku,
        };
    }
    Pick {
        tier,
        model: fallback_model,
        free_model: None,
        fallback_model,
        team_line,
        reason: reason.into(),
        used_haiku,
    }
}

pub fn from_override(tier: Tier, lead: &str, existing: &[(&str, bool, bool)]) -> Pick {
    from_override_with_free(tier, lead, existing, &[])
}

pub fn from_override_with_free(tier: Tier, lead: &str, existing: &[(&str, bool, bool)], free_models: &[String]) -> Pick {
    let only_free = if tier == Tier::Free { free_models } else { &[] };
    build_pick(tier, format!("manual override to {}", tier.label()), false, lead, existing, only_free)
}

/// Chooses the cheapest fit: rules first, then `classifier` only when rules return None
pub fn choose_with(
    task: &str,
    lead: &str,
    existing: &[(&str, bool, bool)],
    allow_haiku: bool,
    classifier: impl FnOnce(&str) -> Option<String>,
) -> Pick {
    choose_with_free(task, lead, existing, allow_haiku, &[], classifier)
}

/// Same as `choose_with`, sending non-Opus/non-Team tasks to an available free OmniRoute model first
pub fn choose_with_free(
    task: &str,
    lead: &str,
    existing: &[(&str, bool, bool)],
    allow_haiku: bool,
    free_models: &[String],
    classifier: impl FnOnce(&str) -> Option<String>,
) -> Pick {
    if let Some((tier, reason)) = rules(task) {
        return build_pick(tier, reason, false, lead, existing, free_models);
    }
    if !allow_haiku {
        return build_pick(Tier::Normal, "daily Claude limit reached, using sonnet", false, lead, existing, free_models);
    }
    let reply = classifier(task);
    match reply.as_deref().and_then(Tier::parse_classifier) {
        Some(tier) => {
            let why = match tier {
                Tier::Cheap => "haiku picked haiku for a quick job",
                Tier::Normal => "haiku picked sonnet for a normal job",
                Tier::Team => "haiku picked a small team for a bigger job",
                Tier::Free | Tier::Opus => "haiku picked sonnet",
            };
            build_pick(tier, why, true, lead, existing, free_models)
        }
        None => build_pick(Tier::Normal, "unsure, fell back to sonnet", true, lead, existing, free_models),
    }
}

pub fn choose(task: &str, lead: &str, existing: &[(&str, bool, bool)], allow_haiku: bool) -> Pick {
    choose_with_free(task, lead, existing, allow_haiku, &[], |t| ask_haiku(t, HAIKU_TIMEOUT))
}

pub fn choose_for(task: &str, lead: &str, existing: &[(&str, bool, bool)], allow_haiku: bool, free_models: &[String]) -> Pick {
    choose_with_free(task, lead, existing, allow_haiku, free_models, |t| ask_haiku(t, HAIKU_TIMEOUT))
}

/// Runs `command` with `stdin_text` and kills it if it runs past `timeout`
pub fn run_command_with_timeout(mut command: Command, stdin_text: &str, timeout: Duration) -> Option<String> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(link::error_output());
    let mut child = link::own_group(&mut command).spawn().ok()?;
    let stop = Stopper::default();
    stop.started(child.id());
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(stdin_text.as_bytes()).is_err()
    {
        stop.stop();
        let _ = child.wait();
        return None;
    }
    let mut out = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let read_ok = out.read_to_string(&mut text).is_ok();
        let exit_ok = child.wait().is_ok_and(|s| s.success());
        let _ = tx.send((read_ok && exit_ok).then_some(text));
    });
    match rx.recv_timeout(timeout) {
        Ok(res) => {
            stop.done();
            res
        }
        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
            // Stopper kills the child process tree so the reader thread unblocks and exits
            stop.stop();
            None
        }
    }
}

/// One-word haiku classification with strict no-tools flags and a short timeout
pub fn ask_haiku(task: &str, timeout: Duration) -> Option<String> {
    let mut command = link::new_hidden(claude::program());
    command
        .args([
            "-p",
            "--output-format",
            "text",
            "--tools",
            "",
            "--strict-mcp-config",
            "--setting-sources",
            "",
            "--no-session-persistence",
            "--disable-slash-commands",
            "--model",
            "haiku",
        ])
        .args(["--system-prompt", CLASSIFY_SYSTEM])
        .env_remove("CLAUDECODE");
    run_command_with_timeout(command, task, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    #[test]
    fn rules_sort_cheap_normal_team_and_opus_without_model_call() {
        let calls = AtomicUsize::new(0);
        let run = |task: &str| {
            choose_with(task, "z", &[], true, |_| {
                calls.fetch_add(1, Ordering::Relaxed);
                Some("normal".into())
            })
        };

        assert_eq!(run("hi").tier, Tier::Cheap);
        assert_eq!(run("what colour should it be").tier, Tier::Cheap);
        assert_eq!(run("fix typo in readme").tier, Tier::Cheap);
        assert_eq!(run("small polish on azaro polish readme").tier, Tier::Cheap);
        assert_eq!(run("polish the button spacing").tier, Tier::Cheap);
        assert_eq!(run("fix the login button").tier, Tier::Normal);
        assert_eq!(run("build and review across several files").tier, Tier::Team);
        assert_eq!(run("audit authentication security").tier, Tier::Opus);
        assert_eq!(run("design the system architecture").tier, Tier::Opus);
        assert_eq!(run("big refactor of storage").tier, Tier::Opus);
        assert_eq!(calls.load(Ordering::Relaxed), 0, "rule-sorted tasks must make zero haiku calls");
    }

    #[test]
    fn unsure_tasks_never_pick_opus_and_failures_fall_back_to_sonnet() {
        let calls = AtomicUsize::new(0);
        let picked_opus = choose_with("look into the dashboard", "z", &[], true, |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            Some("opus".into())
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(picked_opus.tier, Tier::Normal);
        assert_eq!(picked_opus.model, "sonnet");

        let failed = choose_with("look into the dashboard", "z", &[], true, |_| None);
        assert_eq!(failed.tier, Tier::Normal);
        assert_eq!(failed.model, "sonnet");

        let picked_cheap = choose_with("look into the dashboard", "z", &[], true, |_| Some("cheap".into()));
        assert_eq!(picked_cheap.tier, Tier::Cheap);
        assert_eq!(picked_cheap.model, "haiku");

        let picked_team = choose_with("look into the dashboard", "z", &[], true, |_| Some("team".into()));
        assert_eq!(picked_team.tier, Tier::Team);
        assert_eq!(picked_team.team_line.as_deref(), Some("TEAM task: sara=gemini"));
    }

    #[test]
    fn timeout_kills_slow_classifier_and_falls_back_quickly() {
        let mut cmd = if cfg!(windows) {
            let mut c = crate::link::new_hidden("cmd");
            c.args(["/C", "ping -n 10 127.0.0.1 > nul"]);
            c
        } else {
            let mut c = crate::link::new_hidden("sh");
            c.args(["-c", "sleep 10"]);
            c
        };
        let _ = &mut cmd;
        let started = Instant::now();
        let reply = run_command_with_timeout(cmd, "work on exports", Duration::from_millis(80));
        assert!(reply.is_none());
        assert!(started.elapsed() < Duration::from_secs(2), "timeout took {:?}", started.elapsed());

        let fallback = choose_with("work on exports", "z", &[], true, |_| reply);
        assert_eq!(fallback.tier, Tier::Normal);
        assert_eq!(fallback.model, "sonnet");
    }

    #[test]
    fn team_line_parses_with_group_proposal() {
        let line = team_line("z", &[("z", false, true), ("sara", true, true)]);
        let parsed = crate::group::proposal(&line).unwrap();
        assert_eq!(parsed.group, "task");
        assert_eq!(parsed.members, vec![("sara".into(), Some("gemini".into()))]);

        let sara_lead = team_line("sara", &[("sara", true, true)]);
        let parsed2 = crate::group::proposal(&sara_lead).unwrap();
        assert_eq!(parsed2.members, vec![("omar".into(), Some("haiku".into()))]);
    }

    #[test]
    fn free_omni_models_route_normal_and_cheap_jobs_while_preserving_opus_and_team() {
        let free = vec!["omni:openrouter/free-coder:free".to_string()];
        let normal = choose_with_free("fix the login button", "z", &[], true, &free, |_| None);
        assert_eq!(normal.tier, Tier::Free);
        assert_eq!(normal.effective_model(), "omni:openrouter/free-coder:free");
        assert_eq!(normal.fallback_model, "sonnet");

        let cheap = choose_with_free("hi", "z", &[], true, &free, |_| None);
        assert_eq!(cheap.tier, Tier::Free);
        assert_eq!(cheap.fallback_model, "haiku");

        let opus = choose_with_free("audit authentication security", "z", &[], true, &free, |_| None);
        assert_eq!(opus.tier, Tier::Opus);
        assert_eq!(opus.effective_model(), "opus");

        let team = choose_with_free("build and review across several files", "z", &[], true, &free, |_| None);
        assert_eq!(team.tier, Tier::Team);

        let ov = from_override_with_free(Tier::Free, "z", &[], &[]);
        assert_eq!(ov.tier, Tier::Normal);
        assert_eq!(ov.effective_model(), "sonnet");
    }

    #[test]
    fn checkin_helpers_flag_work_tasks_and_detect_go_requests() {
        assert!(!is_checkin_task("hi"));
        assert!(!is_checkin_task("what colour should it be"));
        assert!(is_checkin_task("polish the button spacing"));
        assert!(is_checkin_task("fix the login button"));
        assert!(is_checkin_task("look into the dashboard"));
        assert!(asks_for_go("I understood you want tighter spacing on the button. Reply go before I change any files."));
        assert!(!asks_for_go("I will refactor the whole project now."));
    }

    #[test]
    fn quick_ask_rule_keeps_small_asks_solo() {
        assert!(is_quick_ask("hi"));
        assert!(is_quick_ask("what is the version?"));
        assert!(is_quick_ask("fix the typo in readme"));
        assert!(is_quick_ask("polish the button spacing"));
        assert!(!is_quick_ask("build a clock app"));
        assert!(!is_quick_ask("build and review across several files"));
        assert!(!is_quick_ask("look into the dashboard"));
    }
}
