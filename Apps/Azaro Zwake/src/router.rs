// Cost-aware model routing, context gating, failure cooldowns, and disjoint scoring
// Cost ladder with urgency climbing and model-disjoint review adapted under MIT from CodeZero/CADTopo (docs/cadtopo-license.txt)
// Context-size estimation and failure cooldown adapted under MIT from musistudio/claude-code-router (docs/ccr-license.txt)
use crate::limiter::Limiter;
use crate::omni::ModelMeta;
use crate::team::{Kind, Member};
use crate::{claude, setup, threats};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// Fallback context limit when local Ollama or gateway metadata does not report memory size
pub const SMALL_CONTEXT_TOKENS: u64 = 4_096;
const TOOL_OVERHEAD_TOKENS: u64 = 1_500;
const PLAIN_OVERHEAD_TOKENS: u64 = 250;
const RESPONSE_HEADROOM_TOKENS: u64 = 512;
pub const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(60);
pub const TIMEOUT_COOLDOWN: Duration = Duration::from_secs(30);

/// Ordered cheapest-first: Ollama -> free OmniRoute -> paid OmniRoute -> Gemini -> Claude
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Ollama = 0,
    OmniFree = 1,
    OmniPaid = 2,
    Gemini = 3,
    Claude = 4,
}

/// The four file levels matching Zwake's capability tiers
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileLevel {
    /// Level 1: weak free model receives one file's text and returns the edit for Zwake to write
    HandedText = 1,
    /// Level 2: stronger free or local model edits one file with tools
    LocalOrStrongFreeTool = 2,
    /// Level 3: Gemini handles harder single-file slices
    GeminiSingleFile = 3,
    /// Level 4: Claude handles the hardest slices within its reserve
    ClaudeHardest = 4,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub member: String,
    pub kind: Kind,
    pub model: Option<String>,
    pub tier: Tier,
    pub file_level: FileLevel,
    pub context_tokens: Option<u64>,
    pub tool_calling: bool,
    pub family: String,
    pub promoted: bool,
}

impl Candidate {
    pub fn key(&self) -> String {
        match &self.model {
            Some(m) => m.clone(),
            None => format!("{}:default", self.kind.name()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    RateLimit,
    Timeout,
    ToolError,
    Fatal,
}

#[derive(Default, Clone, Debug)]
pub struct Cooldowns {
    until: HashMap<String, Instant>,
}

impl Cooldowns {
    pub fn put(&mut self, key: &str, now: Instant, duration: Duration) {
        self.until.insert(key.to_string(), now + duration);
    }

    pub fn is_cooling(&self, key: &str, now: Instant) -> bool {
        self.until.get(key).is_some_and(|&end| end > now)
    }

    pub fn clear_expired(&mut self, now: Instant) {
        self.until.retain(|_, end| *end > now);
    }
}

/// Judges model family by model name so a reviewer never rubber-stamps its own family
pub fn model_family(kind: Kind, model: Option<&str>) -> String {
    let raw = model.unwrap_or("").trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("default") {
        return match kind {
            Kind::Claude => "claude",
            Kind::Gemini => "gemini",
            Kind::Codex => "openai",
        }
        .to_string();
    }
    let lower = raw.to_ascii_lowercase();
    let stripped = claude::gateway(&lower).map_or(lower.as_str(), |(_, id)| id);
    for (needle, family) in [
        ("claude", "claude"),
        ("anthropic", "claude"),
        ("sonnet", "claude"),
        ("opus", "claude"),
        ("haiku", "claude"),
        ("gemini", "gemini"),
        ("gemma", "gemma"),
        ("gpt", "openai"),
        ("codex", "openai"),
        ("openai/", "openai"),
        ("qwen", "qwen"),
        ("llama", "llama"),
        ("deepseek", "deepseek"),
        ("mistral", "mistral"),
        ("mixtral", "mistral"),
        ("codestral", "mistral"),
        ("nemotron", "nemotron"),
        ("phi", "phi"),
        ("grok", "grok"),
    ] {
        if stripped.contains(needle) {
            return family.to_string();
        }
    }
    let tail = stripped.rsplit('/').next().unwrap_or(stripped);
    let base = tail.split([':', '@']).next().unwrap_or(tail);
    let stem = base.split('-').next().unwrap_or(base);
    if stem.is_empty() { kind.name().to_string() } else { stem.to_string() }
}

pub fn tier_and_level(kind: Kind, model: Option<&str>, free_hint: Option<bool>, tool_calling: bool) -> (Tier, FileLevel) {
    if let Some(m) = model
        && let Some((by, id)) = claude::gateway(m)
    {
        if by == "ollama" {
            return (Tier::Ollama, FileLevel::LocalOrStrongFreeTool);
        }
        let free = free_hint.unwrap_or_else(|| id.to_ascii_lowercase().ends_with(":free"));
        if free && !tool_calling {
            return (Tier::OmniFree, FileLevel::HandedText);
        }
        if free {
            return (Tier::OmniFree, FileLevel::LocalOrStrongFreeTool);
        }
        return (Tier::OmniPaid, FileLevel::LocalOrStrongFreeTool);
    }
    match kind {
        Kind::Gemini => (Tier::Gemini, FileLevel::GeminiSingleFile),
        Kind::Claude => (Tier::Claude, FileLevel::ClaudeHardest),
        Kind::Codex => (Tier::OmniPaid, FileLevel::LocalOrStrongFreeTool),
    }
}

pub fn candidate_from_member(member: &Member, catalog: &[ModelMeta]) -> Candidate {
    let meta = member.model.as_deref().and_then(|id| catalog.iter().find(|c| c.id == id));
    let tool_calling = meta.map_or_else(
        || member.model.as_deref().and_then(claude::gateway).is_none_or(|(by, id)| by == "ollama" || !id.contains("talk-only")),
        |c| c.tool_calling,
    );
    let free_hint = meta.map(|c| c.free);
    let context_tokens = meta.and_then(|c| c.context_tokens);
    let (tier, file_level) = tier_and_level(member.kind, member.model.as_deref(), free_hint, tool_calling);
    Candidate {
        member: member.name.clone(),
        kind: member.kind,
        model: member.model.clone(),
        tier,
        file_level,
        context_tokens,
        tool_calling,
        family: model_family(member.kind, member.model.as_deref()),
        promoted: member.promoted,
    }
}

pub fn candidate_from_catalog(meta: &ModelMeta, carrier: &str) -> Candidate {
    let (tier, file_level) = tier_and_level(Kind::Claude, Some(&meta.id), Some(meta.free), meta.tool_calling);
    Candidate {
        member: carrier.to_string(),
        kind: Kind::Claude,
        model: Some(meta.id.clone()),
        tier,
        file_level,
        context_tokens: meta.context_tokens,
        tool_calling: meta.tool_calling,
        family: model_family(Kind::Claude, Some(&meta.id)),
        promoted: false,
    }
}

/// Collects candidates from able teammates plus live catalog models carried through a gateway-capable member
pub fn build_candidates(team: &[Member], catalog: &[ModelMeta]) -> Vec<Candidate> {
    let mut out = Vec::new();
    let carrier = team
        .iter()
        .find(|m| m.alive && !m.muted && !m.banned && !m.is_doctor() && m.kind == Kind::Claude)
        .map(|m| m.name.as_str());
    for m in team {
        if !m.alive || m.muted || m.banned || m.is_doctor() || !m.kind.wired() {
            continue;
        }
        out.push(candidate_from_member(m, catalog));
    }
    if let Some(carrier) = carrier {
        for meta in catalog {
            if out.iter().any(|c| c.model.as_deref() == Some(meta.id.as_str())) {
                continue;
            }
            out.push(candidate_from_catalog(meta, carrier));
        }
    }
    out.sort_by(|a, b| a.tier.cmp(&b.tier).then(a.file_level.cmp(&b.file_level)).then(a.key().cmp(&b.key())));
    out
}

/// Zero-token context estimator counting prompt text, target file bytes, tool overhead, and headroom
pub fn estimate_tokens(prompt: &str, file_bytes: usize, with_tools: bool) -> u64 {
    let mut ascii = 0u64;
    let mut non_ascii = 0u64;
    for ch in prompt.chars() {
        if ch.is_ascii() { ascii += 1; } else { non_ascii += 1; }
    }
    let prompt_tokens = ascii.div_ceil(4) + non_ascii;
    let file_tokens = (file_bytes as u64).div_ceil(4);
    let overhead = if with_tools { TOOL_OVERHEAD_TOKENS } else { PLAIN_OVERHEAD_TOKENS };
    prompt_tokens.max(1) + file_tokens + overhead + RESPONSE_HEADROOM_TOKENS
}

pub fn context_limit(candidate: &Candidate) -> u64 {
    candidate.context_tokens.unwrap_or(match candidate.tier {
        Tier::Ollama | Tier::OmniFree | Tier::OmniPaid => SMALL_CONTEXT_TOKENS,
        Tier::Gemini => 1_000_000,
        Tier::Claude => 200_000,
    })
}

pub fn fits_gates(candidate: &Candidate, estimated_tokens: u64, has_single_file: bool) -> bool {
    if candidate.file_level == FileLevel::HandedText && !has_single_file {
        return false;
    }
    estimated_tokens <= context_limit(candidate)
}

/// Separates rate limits, timeouts, tool/edit errors, and non-retryable key or permission failures
pub fn classify_failure(error: &str, stopped_by_user: bool) -> FailureKind {
    if stopped_by_user {
        return FailureKind::Fatal;
    }
    let lower = error.to_ascii_lowercase();
    for fatal in [
        "invalid api key",
        "invalid_api_key",
        "incorrect api key",
        "401",
        "403",
        "unauthorized",
        "authentication",
        "refused the key",
        "omniroute_api_key",
        "not signed in",
        "permission denied",
        "eng.awni said no",
        "user denied",
        "access denied",
        "forbidden",
    ] {
        if lower.contains(fatal) {
            return FailureKind::Fatal;
        }
    }
    for rate in [
        "429",
        "rate limit",
        "rate_limit",
        "ratelimit",
        "too many requests",
        "quota exceeded",
        "resource_exhausted",
        "usage limit",
        "hit your limit",
        "session limit",
        "overloaded",
        "503",
        "temporarily unavailable",
        "capacity",
    ] {
        if lower.contains(rate) {
            return FailureKind::RateLimit;
        }
    }
    for timeout in [
        "timed out",
        "timeout",
        "deadline exceeded",
        "connection reset",
        "connection refused",
        "nothing came back",
        "stopped early",
        "broken pipe",
        "unexpected eof",
    ] {
        if lower.contains(timeout) {
            return FailureKind::Timeout;
        }
    }
    for tool in ["tool", "zwake_file_edit", "invalid edit", "malformed", "bad request", "400", "parse"] {
        if lower.contains(tool) {
            return FailureKind::ToolError;
        }
    }
    FailureKind::Fatal
}

fn is_protected_segment(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".claude", ".gemini", ".zwake", ".git", "azaro-zwake-data"].contains(&lower.as_str())
        || lower == "limiter.json"
        || (lower.starts_with(".env") && lower != ".env.example")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.starts_with("id_rsa")
        || (lower.ends_with(".json") && (lower.starts_with("credentials") || lower.starts_with("service-account") || lower.starts_with("client_secret")))
}

/// Normalizes a path relative to `root`, refusing traversal, escapes, symlinks out of root, and secret/config files
pub fn normalize_rel(root: &Path, raw: &Path) -> Result<PathBuf, String> {
    if raw.as_os_str().is_empty() {
        return Err("empty path".into());
    }
    let root_canon = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let rel = if raw.is_absolute() {
        let canon = fs::canonicalize(raw).unwrap_or_else(|_| raw.to_path_buf());
        canon
            .strip_prefix(&root_canon)
            .or_else(|_| raw.strip_prefix(root))
            .map(Path::to_path_buf)
            .map_err(|_| format!("path {} is outside the project", raw.display()))?
    } else {
        raw.to_path_buf()
    };
    let mut clean = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                if is_protected_segment(&s) {
                    return Err(format!("refused protected or secret path: {}", raw.display()));
                }
                clean.push(part);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("path {} escapes the project", raw.display()));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("path points to the project root, not a file".into());
    }
    let joined = root.join(&clean);
    if joined.exists() {
        let canon = fs::canonicalize(&joined).map_err(|e| e.to_string())?;
        if !canon.starts_with(&root_canon) {
            return Err(format!("path {} points outside the project", raw.display()));
        }
    }
    Ok(clean)
}

pub fn check_path_allowed(root: &Path, raw: &Path, single_file: Option<&Path>) -> Result<PathBuf, String> {
    let clean = normalize_rel(root, raw)?;
    if let Some(allowed) = single_file {
        let allowed_clean = normalize_rel(root, allowed)?;
        if clean != allowed_clean {
            return Err(format!("path {} is outside the slice file {}", clean.display(), allowed_clean.display()));
        }
    }
    Ok(clean)
}

/// What a build may open. A job naming one file holds it to that file, with no commands.
/// Any other job may open the project, never secrets or anything outside it. Returns the files a request names
pub fn check_tool(root: &Path, tool: &str, input: &serde_json::Value, looks: bool, single_file: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    // a command can read anything, and Zwake runs the test itself. Elsewhere the usual ask covers it
    if single_file.is_some() && ["command", "CommandLine", "cmd"].iter().any(|k| input.get(k).is_some()) {
        return Err("commands are off in a one-file turn".into());
    }
    let mut named: Vec<&str> = ["file_path", "path", "notebook_path", "target_file", "AbsolutePath", "TargetFile", "SearchPath", "DirectoryPath"]
        .iter()
        .filter_map(|k| input.get(k).and_then(serde_json::Value::as_str))
        .collect();
    named.extend(input["locations"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str()));
    let file_tool = looks || ["Read", "Grep", "Glob", "LS", "Edit", "Write", "MultiEdit", "NotebookEdit", "NotebookRead"].contains(&tool);
    if single_file.is_some() && file_tool && named.is_empty() {
        return Err("this turn may open one file only, by its path".into());
    }
    let whole = fs::canonicalize(root).ok();
    let mut found = Vec::new();
    for path in named {
        // searching the project itself is fine when no one file was named
        if single_file.is_none() && fs::canonicalize(root.join(path)).ok() == whole {
            continue;
        }
        found.push(check_path_allowed(root, Path::new(path), single_file)?);
    }
    Ok(found)
}

pub fn check_content_safe(name: &str, content: &str) -> Result<(), String> {
    if setup::looks_secret(name, content) {
        return Err(format!("refused {name}: looks like a secret"));
    }
    if let Some(kind) = threats::scan(content) {
        return Err(format!("refused {name}: flagged as {kind}"));
    }
    Ok(())
}

/// Finds a single target file path if the job explicitly names exactly one existing or file-like path inside `root`
pub fn target_file_from_job(job: &str, root: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for raw in job.split_whitespace() {
        let trimmed = raw.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '"' | '\'' | '`' | '(' | ')' | '[' | ']'));
        let trimmed = trimmed.trim_end_matches('.');
        if trimmed.is_empty() || trimmed.contains("://") || !trimmed.contains('.') && !trimmed.contains('/') && !trimmed.contains('\\') {
            continue;
        }
        let candidate = Path::new(trimmed);
        let looks_file = candidate.extension().is_some_and(|e| !e.is_empty() && e.len() <= 8) || root.join(candidate).is_file();
        if !looks_file {
            continue;
        }
        if let Ok(rel) = normalize_rel(root, candidate)
            && (root.join(&rel).is_file() || trimmed.contains('/') || trimmed.contains('\\') || candidate.extension().is_some())
            && !found.contains(&rel)
        {
            found.push(rel);
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

/// Level 1 prompt: reads one safe project file and checks both path and contents before sending
pub fn build_handed_prompt(job: &str, rel_file: &Path, root: &Path) -> Result<String, String> {
    let clean = check_path_allowed(root, rel_file, Some(rel_file))?;
    let content = fs::read_to_string(root.join(&clean)).map_err(|e| format!("could not read {}: {e}", clean.display()))?;
    check_content_safe(&clean.to_string_lossy(), &content)?;
    check_content_safe("prompt", job)?;
    let longest = content.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(3) + 1);
    Ok(format!(
        "{job}\n\n\
         You are editing only this single file (`{}`). Do not call tools or access any other file.\n\
         Return the complete updated file right after `ZWAKE_FILE_EDIT:`, inside a fence of {} backticks, and write nothing after the closing fence:\n\
         ZWAKE_FILE_EDIT:\n\
         {fence}\n\
         <full updated file contents>\n\
         {fence}\n\n\
         FILE: {}\n\
         {fence}\n\
         {content}\n\
         {fence}",
        clean.display(),
        fence.len(),
        clean.display()
    ))
}

/// Level 1 writer: parses `ZWAKE_FILE_EDIT:` and verifies single-file path and secret safety before writing
pub fn apply_handed_edit(reply: &str, rel_file: &Path, root: &Path) -> Result<usize, String> {
    let clean = check_path_allowed(root, rel_file, Some(rel_file))?;
    let Some((_, after)) = reply.split_once("ZWAKE_FILE_EDIT:") else {
        return Err("missing ZWAKE_FILE_EDIT block from weak model".into());
    };
    let Some(open) = after.find("```") else {
        return Err("malformed ZWAKE_FILE_EDIT fenced block".into());
    };
    let rest = &after[open..];
    let ticks = rest.len() - rest.trim_start_matches('`').len();
    let body = rest.split_once('\n').map_or("", |(_, lines)| lines);
    let mut end = None;
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        let mark = line.trim_end();
        if mark.len() >= ticks && mark.chars().all(|c| c == '`') {
            end = Some((at, at + line.len()));
            break;
        }
        at += line.len();
    }
    let Some((start, after_fence)) = end else {
        return Err("unclosed ZWAKE_FILE_EDIT fenced block".into());
    };
    // anything after the fence means it may not be the real end, and chat text must never reach the file
    if !body[after_fence..].trim().is_empty() {
        return Err("malformed ZWAKE_FILE_EDIT: text after the closing fence".into());
    }
    let updated = &body[..start];
    if updated.trim().is_empty() {
        return Err("empty ZWAKE_FILE_EDIT block".into());
    }
    check_content_safe(&clean.to_string_lossy(), updated)?;
    let dest = root.join(&clean);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("could not create folder: {e}"))?;
    }
    fs::write(&dest, updated).map_err(|e| format!("could not write {}: {e}", clean.display()))?;
    Ok(updated.len())
}

/// Picks the builder rung for the current urgency (0 on first try, +1 per failed repair), skipping too-small/cooled/tried models
#[allow(clippy::too_many_arguments)]
pub fn select_builder(
    candidates: &[Candidate],
    urgency: u32,
    estimated_tokens: u64,
    has_single_file: bool,
    tried_in_turn: &[String],
    cooldowns: &Cooldowns,
    now: Instant,
    limiter: &Limiter,
    built_families: &[String],
) -> Result<Candidate, String> {
    let mut eligible: Vec<Candidate> = candidates
        .iter()
        .filter(|c| !tried_in_turn.contains(&c.key()))
        .filter(|c| !cooldowns.is_cooling(&c.key(), now))
        .filter(|c| fits_gates(c, estimated_tokens, has_single_file))
        .filter(|c| c.tier != Tier::Claude || limiter.auto_allowed().is_ok())
        .cloned()
        .collect();

    if eligible.is_empty() {
        return Err("no model fits this task right now (all candidates are too small, cooling down, tried, or blocked by Claude reserve)".into());
    }

    // Never pick a builder whose family would eliminate the only remaining disjoint reviewer when another builder option exists
    let keeps_disjoint_reviewer = |cand: &Candidate| {
        let mut next_built = built_families.to_vec();
        if !next_built.contains(&cand.family) {
            next_built.push(cand.family.clone());
        }
        select_reviewer(candidates, &next_built, cooldowns, now, limiter).is_ok()
    };
    let safe: Vec<Candidate> = eligible.iter().filter(|c| keeps_disjoint_reviewer(c)).cloned().collect();
    if !safe.is_empty() {
        eligible = safe;
    }

    // Group distinct available tiers so each failed repair climbs one step up the cost ladder
    let mut tiers: Vec<Tier> = Vec::new();
    for c in &eligible {
        if !tiers.contains(&c.tier) {
            tiers.push(c.tier);
        }
    }
    let target_tier = tiers[(urgency as usize).min(tiers.len() - 1)];
    eligible
        .into_iter()
        .find(|c| c.tier == target_tier)
        .ok_or_else(|| "no eligible model on ladder".into())
}

/// Picks a reviewer from a model family disjoint from every builder of this slice, failing closed on Claude reserve
pub fn select_reviewer(
    candidates: &[Candidate],
    built_families: &[String],
    cooldowns: &Cooldowns,
    now: Instant,
    limiter: &Limiter,
) -> Result<Candidate, String> {
    let mut eligible: Vec<Candidate> = candidates
        .iter()
        .filter(|c| c.tool_calling)
        .filter(|c| !built_families.contains(&c.family))
        .filter(|c| !cooldowns.is_cooling(&c.key(), now))
        .filter(|c| c.tier != Tier::Claude || limiter.auto_allowed().is_ok())
        .cloned()
        .collect();

    if eligible.is_empty() {
        return Err("NEED ENG.AWNI: no available reviewer from a different model family than the builder (or Claude reserve is reached/unknown)".into());
    }

    // Prefer promoted right hand if eligible, else highest capability tier (Claude -> Gemini -> OmniPaid -> OmniFree -> Ollama)
    eligible.sort_by(|a, b| {
        b.promoted
            .cmp(&a.promoted)
            .then(b.tier.cmp(&a.tier))
            .then(a.key().cmp(&b.key()))
    });
    Ok(eligible.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn known_limiter(used: u8, limit: &str) -> Limiter {
        let mut l = Limiter::from_json(&Value::Null, "2026-12-07_09-00-00");
        l.set(limit);
        l.read(10, 1000, "2026-12-07_09-00-00");
        l.read(10 + used, 1000, "2026-12-07_09-05-00");
        l
    }

    fn cand(member: &str, kind: Kind, model: Option<&str>, free: Option<bool>, tools: bool, ctx: Option<u64>) -> Candidate {
        let (tier, file_level) = tier_and_level(kind, model, free, tools);
        Candidate {
            member: member.into(),
            kind,
            model: model.map(String::from),
            tier,
            file_level,
            context_tokens: ctx,
            tool_calling: tools,
            family: model_family(kind, model),
            promoted: false,
        }
    }

    #[test]
    fn cost_ladder_skips_small_local_and_climbs_one_step_per_repair() {
        let limiter = known_limiter(2, "15");
        let now = Instant::now();
        let cooldowns = Cooldowns::default();
        let pool = vec![
            cand("local", Kind::Claude, Some("ollama:gemma4:e4b"), Some(true), true, None), // unknown -> 4096
            cand("weak", Kind::Claude, Some("omni:nvidia/nemotron-free"), Some(true), false, Some(32_000)),
            cand("free", Kind::Claude, Some("omni:qwen/qwen3:free"), Some(true), true, Some(64_000)),
            cand("paid", Kind::Claude, Some("omni:deepseek/deepseek-v3"), Some(false), true, Some(128_000)),
            cand("sara", Kind::Gemini, Some("gemini-2.5-flash"), None, true, Some(1_000_000)),
            cand("z", Kind::Claude, Some("sonnet"), None, true, Some(200_000)),
        ];

        // Small job fits Ollama first
        let small = select_builder(&pool, 0, 2_000, true, &[], &cooldowns, now, &limiter, &[]).unwrap();
        assert_eq!(small.tier, Tier::Ollama);

        // Large prompt/file skips small-memory Ollama and picks weakest free that fits
        let big_tokens = estimate_tokens(&"x".repeat(20_000), 10_000, true);
        assert!(big_tokens > SMALL_CONTEXT_TOKENS);
        let first = select_builder(&pool, 0, big_tokens, true, &[], &cooldowns, now, &limiter, &[]).unwrap();
        assert_eq!(first.tier, Tier::OmniFree);
        assert_eq!(first.file_level, FileLevel::HandedText);

        // Repairs climb one step per failure: OmniPaid -> Gemini -> Claude (with disjoint reviewer left)
        let r1 = select_builder(&pool, 1, big_tokens, true, &[], &cooldowns, now, &limiter, &[first.family.clone()]).unwrap();
        assert_eq!(r1.tier, Tier::OmniPaid);
        let r2 = select_builder(&pool, 2, big_tokens, true, &[], &cooldowns, now, &limiter, &[first.family.clone(), r1.family.clone()]).unwrap();
        assert_eq!(r2.tier, Tier::Gemini);
        let r3 = select_builder(&pool, 3, big_tokens, true, &[], &cooldowns, now, &limiter, &[first.family, r1.family, r2.family]).unwrap();
        assert_eq!(r3.tier, Tier::Claude);
    }

    #[test]
    fn claude_is_never_picked_automatically_when_reserve_is_reached_or_unknown() {
        let now = Instant::now();
        let cooldowns = Cooldowns::default();
        let pool = vec![
            cand("sara", Kind::Gemini, Some("gemini-2.5-flash"), None, true, Some(1_000_000)),
            cand("z", Kind::Claude, Some("sonnet"), None, true, Some(200_000)),
        ];
        let unknown = Limiter::from_json(&Value::Null, "2026-12-07_09-00-00");
        assert!(select_builder(&pool, 3, 2_000, false, &[], &cooldowns, now, &unknown, &[]).unwrap().tier == Tier::Gemini);
        assert!(select_reviewer(&pool, &["gemini".into()], &cooldowns, now, &unknown).is_err());

        let reached = known_limiter(15, "15");
        assert!(select_builder(&pool, 3, 2_000, false, &[], &cooldowns, now, &reached, &[]).unwrap().tier == Tier::Gemini);
        assert!(select_reviewer(&pool, &["gemini".into()], &cooldowns, now, &reached).is_err());
    }

    #[test]
    fn reviewer_is_disjoint_by_model_family_even_through_omniroute() {
        let limiter = known_limiter(1, "15");
        let now = Instant::now();
        let cooldowns = Cooldowns::default();
        let pool = vec![
            cand("omni_claude", Kind::Claude, Some("omni:anthropic/claude-sonnet-4"), Some(false), true, Some(200_000)),
            cand("z", Kind::Claude, Some("opus"), None, true, Some(200_000)),
            cand("sara", Kind::Gemini, Some("gemini-2.5-pro"), None, true, Some(1_000_000)),
        ];
        assert_eq!(model_family(Kind::Claude, Some("omni:anthropic/claude-sonnet-4")), "claude");
        let rev = select_reviewer(&pool, &["claude".into()], &cooldowns, now, &limiter).unwrap();
        assert_eq!(rev.member, "sara");

        let err = select_reviewer(&pool[..2], &["claude".into()], &cooldowns, now, &limiter).unwrap_err();
        assert!(err.contains("NEED ENG.AWNI"));
    }

    #[test]
    fn failure_classifier_and_cooldown_step_cleanly_without_retrying_fatal() {
        assert_eq!(classify_failure("HTTP 429 rate limit exceeded", false), FailureKind::RateLimit);
        assert_eq!(classify_failure("request timed out after 30s", false), FailureKind::Timeout);
        assert_eq!(classify_failure("missing ZWAKE_FILE_EDIT block", false), FailureKind::ToolError);
        assert_eq!(classify_failure("401 invalid api key", false), FailureKind::Fatal);
        assert_eq!(classify_failure("Eng.Awni said no", false), FailureKind::Fatal);
        assert_eq!(classify_failure("429 rate limit", true), FailureKind::Fatal);

        let now = Instant::now();
        let mut cd = Cooldowns::default();
        cd.put("omni:a:free", now, RATE_LIMIT_COOLDOWN);
        assert!(cd.is_cooling("omni:a:free", now + Duration::from_secs(10)));
        assert!(!cd.is_cooling("omni:a:free", now + Duration::from_secs(61)));
    }

    #[test]
    fn safety_blocks_secrets_outside_paths_and_handles_level1_edits() {
        let root = crate::store::tests::scratch();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn add(a: i32, b: i32) -> i32 { a }\n").unwrap();
        fs::write(root.join(".env"), "API_KEY=sk-1234567890abcdef123456\n").unwrap();

        assert!(check_path_allowed(&root, Path::new("../outside.txt"), None).is_err());
        assert!(check_path_allowed(&root, Path::new(".env"), None).is_err());
        assert!(check_path_allowed(&root, Path::new("src/other.rs"), Some(Path::new("src/lib.rs"))).is_err());
        assert!(check_content_safe("src/lib.rs", "const KEY = \"sk-1234567890abcdef123456\";").is_err());

        let prompt = build_handed_prompt("fix add in src/lib.rs", Path::new("src/lib.rs"), &root).unwrap();
        assert!(prompt.contains("ZWAKE_FILE_EDIT:") && prompt.contains("pub fn add"));

        // Refuses sending a file that contains a secret
        fs::write(root.join("src/bad.rs"), "const K: &str = \"ghp_1234567890abcdef1234\";\n").unwrap();
        assert!(build_handed_prompt("fix src/bad.rs", Path::new("src/bad.rs"), &root).is_err());

        // Refuses writing a secret back in a handed edit
        let bad_reply = "ZWAKE_FILE_EDIT:\n```rust\nconst K: &str = \"sk-1234567890abcdef123456\";\n```";
        assert!(apply_handed_edit(bad_reply, Path::new("src/lib.rs"), &root).is_err());
        assert!(fs::read_to_string(root.join("src/lib.rs")).unwrap().contains("{ a }"));

        // Valid Level 1 edit lands safely
        let ok_reply = "ZWAKE_FILE_EDIT:\n```rust\npub fn add(a: i32, b: i32) -> i32 { a + b }\n```";
        assert!(apply_handed_edit(ok_reply, Path::new("src/lib.rs"), &root).is_ok());
        assert!(fs::read_to_string(root.join("src/lib.rs")).unwrap().contains("a + b"));

        // Fences inside the file do not cut it short
        let fenced = "# Doc
```sh
cargo test
```
last line
";
        assert!(apply_handed_edit(&format!("ZWAKE_FILE_EDIT:
````
{fenced}````
"), Path::new("src/lib.rs"), &root).is_ok());
        assert_eq!(fs::read_to_string(root.join("src/lib.rs")).unwrap(), fenced);

        // Chat after the block, with or without its own code block, is refused and nothing is written
        for chatty in ["ZWAKE_FILE_EDIT:
```
new
```
Done.", "ZWAKE_FILE_EDIT:
```
new
```
Run it:
```sh
cargo test
```", "ZWAKE_FILE_EDIT:
````
new
````
Run it:
````
cargo test
````"] {
            assert!(apply_handed_edit(chatty, Path::new("src/lib.rs"), &root).is_err(), "{chatty}");
        }
        assert_eq!(fs::read_to_string(root.join("src/lib.rs")).unwrap(), fenced);
        fs::remove_dir_all(root).unwrap();
    }
}
