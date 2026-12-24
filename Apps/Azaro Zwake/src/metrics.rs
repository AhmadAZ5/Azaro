// What Zwake costs and gives: one line per fact in .zwake/metrics.jsonl, and the page /metrics draws from it
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

const FILE: &str = "metrics.jsonl";

/// The chat number and the session it is in. /new starts a session, so one chat holds several
static NOW: Mutex<(usize, String)> = Mutex::new((0, String::new()));

/// Start a fresh session for this chat, what /new and opening a chat do
pub fn begin(chat: usize) {
    if let Ok(mut now) = NOW.lock() {
        *now = (chat, crate::chat::stamp());
    }
}

pub fn record(zwake: &Path, mut fact: Value) {
    fact["day"] = json!(&crate::chat::stamp()[..10]);
    if let Ok(now) = NOW.lock() {
        fact["chat"] = json!(now.0);
        fact["session"] = json!(now.1);
        fact["at"] = json!(&crate::chat::stamp()[11..]);
    }
    // numbers are a bonus, a full disk must not stop the work
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(zwake.join(FILE)) {
        let _ = writeln!(file, "{fact}");
    }
}

pub fn read(zwake: &Path) -> Vec<Value> {
    std::fs::read_to_string(zwake.join(FILE)).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The usage of one Claude turn, from its result message
pub fn claude_usage(result: &Value) -> Option<Value> {
    let usage = &result["usage"];
    usage["output_tokens"].as_u64()?;
    Some(json!({
        "input": usage["input_tokens"].as_u64().unwrap_or(0),
        "output": usage["output_tokens"].as_u64().unwrap_or(0),
        "cache_write": usage["cache_creation_input_tokens"].as_u64().unwrap_or(0),
        "cache_read": usage["cache_read_input_tokens"].as_u64().unwrap_or(0),
        "cost": result["total_cost_usd"].as_f64(),
    }))
}

/// The same from Gemini, when it reports any
pub fn acp_usage(result: &Value) -> Option<Value> {
    let usage = &result["usage"];
    usage["outputTokens"].as_u64()?;
    Some(json!({
        "input": usage["inputTokens"].as_u64().unwrap_or(0),
        "output": usage["outputTokens"].as_u64().unwrap_or(0),
        "cache_write": usage["cachedWriteTokens"].as_u64().unwrap_or(0),
        "cache_read": usage["cachedReadTokens"].as_u64().unwrap_or(0),
    }))
}

const KINDS: [(&str, &str); 4] = [("input", "new input"), ("cache_write", "cache written"), ("cache_read", "cache read"), ("output", "output")];

#[derive(Default)]
pub struct Totals {
    pub turns: u64,
    /// turns that came with no token count
    pub uncounted: u64,
    pub tokens: [u64; 4],
    pub cost: f64,
    pub yours: u64,
    pub asked: u64,
    pub passed: u64,
    pub failed: u64,
    who_tokens: BTreeMap<String, u64>,
    provider_tokens: BTreeMap<String, u64>,
    provider_weighted: BTreeMap<String, u64>,
    who_secs: BTreeMap<String, u64>,
    who_ram: BTreeMap<String, u64>,
    day_tokens: BTreeMap<String, u64>,
    repairs: BTreeMap<String, u64>,
    zwake_ram: u64,
    sessions: BTreeMap<String, Session>,
}

/// Everything that happened in one session, in order
#[derive(Default)]
struct Session {
    chat: u64,
    turns: u64,
    tokens: u64,
    secs: u64,
    cost: f64,
    picks: u64,
    passed: u64,
    failed: u64,
    repairs: u64,
    events: Vec<String>,
}

pub fn totals(facts: &[Value]) -> Totals {
    let mut t = Totals::default();
    for fact in facts {
        if let Some(id) = fact["session"].as_str() {
            session_line(t.sessions.entry(id.to_string()).or_default(), fact);
        }
        match fact["t"].as_str() {
            Some("turn") => {
                let who = fact["who"].as_str().unwrap_or("?").to_string();
                let day = fact["day"].as_str().unwrap_or("?").to_string();
                t.turns += 1;
                *t.who_secs.entry(who.clone()).or_default() += fact["secs"].as_u64().unwrap_or(0);
                let ram = t.who_ram.entry(who.clone()).or_default();
                *ram = (*ram).max(fact["ram_mb"].as_u64().unwrap_or(0));
                t.zwake_ram = t.zwake_ram.max(fact["zwake_mb"].as_u64().unwrap_or(0));
                let usage = &fact["usage"];
                if usage.is_null() {
                    t.uncounted += 1;
                    continue;
                }
                let mut sum = 0;
                for (i, (key, _)) in KINDS.iter().enumerate() {
                    let n = usage[*key].as_u64().unwrap_or(0);
                    t.tokens[i] += n;
                    sum += n;
                }
                t.cost += usage["cost"].as_f64().unwrap_or(0.0);
                let provider = fact["provider"].as_str().unwrap_or("not noted").to_string();
                // in new input tokens: a cached read costs about a tenth, writing the cache a quarter more
                let n = |key: &str| usage[key].as_u64().unwrap_or(0);
                *t.provider_weighted.entry(provider.clone()).or_default() += n("input") + n("output") + n("cache_write") * 5 / 4 + n("cache_read") / 10;
                *t.provider_tokens.entry(provider).or_default() += sum;
                *t.who_tokens.entry(who).or_default() += sum;
                *t.day_tokens.entry(day).or_default() += sum;
            }
            Some("you") => t.yours += 1,
            Some("ask") => t.asked += 1,
            Some("job") => {
                if fact["passed"] == true {
                    t.passed += 1;
                } else {
                    t.failed += 1;
                }
                *t.repairs.entry(format!("{} repairs", fact["repairs"].as_u64().unwrap_or(0))).or_default() += 1;
            }
            _ => {}
        }
    }
    t
}

fn session_line(s: &mut Session, fact: &Value) {
    s.chat = fact["chat"].as_u64().unwrap_or(0);
    let at = fact["at"].as_str().unwrap_or("");
    let text = |key: &str| fact[key].as_str().unwrap_or("?").to_string();
    let event = match fact["t"].as_str() {
        Some("turn") => {
            let usage = &fact["usage"];
            let sum: u64 = KINDS.iter().map(|(k, _)| usage[*k].as_u64().unwrap_or(0)).sum();
            s.turns += 1;
            s.tokens += sum;
            s.secs += fact["secs"].as_u64().unwrap_or(0);
            s.cost += usage["cost"].as_f64().unwrap_or(0.0);
            format!("turn {} on {}, {}s, {} tokens", text("who"), text("model"), fact["secs"].as_u64().unwrap_or(0), short(sum))
        }
        Some("pick") => {
            s.picks += 1;
            format!("filter picked {} ({})", text("model"), text("reason"))
        }
        Some("step") => format!("autopilot {}", text("stage")),
        Some("job") => {
            let repairs = fact["repairs"].as_u64().unwrap_or(0);
            s.repairs += repairs;
            if fact["passed"] == true {
                s.passed += 1;
            } else {
                s.failed += 1;
            }
            format!("build {} after {repairs} repairs", if fact["passed"] == true { "passed" } else { "failed" })
        }
        Some("you") => "you wrote".into(),
        Some("ask") => "approval asked".into(),
        _ => return,
    };
    s.events.push(format!("{at}  {event}"));
}

fn short(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.2}M", n as f64 / 1e6),
    }
}

/// A few lines for the chat
pub fn summary(t: &Totals) -> String {
    format!(
        "AI turns {}, tokens {}, ${:.2} at list price, your messages {}, approvals asked {}, builds passed {} failed {}",
        t.turns,
        short(t.tokens.iter().sum()),
        t.cost,
        t.yours,
        t.asked,
        t.passed,
        t.failed
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

// Azaro Reader draws shapes and text but no style sheets, tables or dashed strokes, so every chart is
// plain SVG with its own positions. Black and white only, so every slice and bar also carries its name and number
const SHADES: [&str; 6] = ["#000000", "#555555", "#888888", "#aaaaaa", "#cccccc", "#e4e4e4"];
const WIDE: u32 = 552;

fn text(x: f64, y: f64, size: u32, anchor: &str, words: &str) -> String {
    format!("<text x='{x:.1}' y='{y:.1}' font-size='{size}' text-anchor='{anchor}' fill='#000000'>{}</text>", escape(words))
}

fn rect(x: f64, y: f64, w: f64, h: f64, fill: &str) -> String {
    format!("<rect x='{x:.1}' y='{y:.1}' width='{w:.1}' height='{h:.1}' fill='{fill}'/>")
}

fn chart(title: &str, height: u32, body: &str) -> String {
    format!("<h2>{title}</h2><svg width='{WIDE}' viewBox='0 0 {WIDE} {height}' role='img' aria-label='{title}'>{body}</svg>")
}

fn empty(rows: &[(String, u64)]) -> bool {
    rows.iter().all(|r| r.1 == 0)
}

fn bars(title: &str, unit: &str, rows: &[(String, u64)]) -> String {
    if empty(rows) {
        return format!("<h2>{title}</h2><p>nothing yet</p>");
    }
    let most = rows.iter().map(|r| r.1).max().unwrap_or(1).max(1);
    let body: String = rows
        .iter()
        .take(24)
        .enumerate()
        .map(|(i, (name, n))| {
            let y = i as f64 * 22.0;
            let long = (*n as f64 * 300.0 / most as f64).max(1.0);
            [text(0.0, y + 14.0, 12, "start", name), rect(120.0, y + 5.0, long, 11.0, "#000000"), text(128.0 + long, y + 14.0, 12, "start", format!("{} {unit}", short(*n)).trim_end())].concat()
        })
        .collect();
    chart(title, rows.len().min(24) as u32 * 22 + 4, &body)
}

fn pie(title: &str, rows: &[(String, u64)]) -> String {
    let mut rows: Vec<(String, u64)> = rows.iter().filter(|r| r.1 > 0).cloned().collect();
    // one slice is only a black disc, its number says more
    if rows.len() < 2 {
        return bars(title, "", &rows);
    }
    // more slices than shades fold into one
    if rows.len() > SHADES.len() {
        let rest = rows.split_off(SHADES.len() - 1).iter().map(|r| r.1).sum();
        rows.push(("other".into(), rest));
    }
    let total = rows.iter().map(|r| r.1).sum::<u64>().max(1);
    let mut from = 0.0_f64;
    let mut body = String::new();
    for (i, (name, n)) in rows.iter().enumerate() {
        let share = *n as f64 / total as f64;
        // a slice is the centre and enough points along its edge to look round
        let steps = (share * 120.0).ceil().max(1.0) as u32;
        let edge: String = (0..=steps)
            .map(|step| {
                let angle = (from + share * f64::from(step) / f64::from(steps)) * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
                format!(" {:.2},{:.2}", 80.0 + 78.0 * angle.cos(), 80.0 + 78.0 * angle.sin())
            })
            .collect();
        body.push_str(&format!("<polygon points='80,80{edge}' fill='{}' stroke='#ffffff' stroke-width='1'/>", SHADES[i]));
        from += share;
        let y = 40.0 + i as f64 * 22.0;
        body.push_str(&rect(180.0, y, 12.0, 12.0, SHADES[i]));
        body.push_str(&text(200.0, y + 11.0, 12, "start", &format!("{name}  {} ({:.0}%)", short(*n), share * 100.0)));
    }
    chart(title, 164, &body)
}

fn line(title: &str, rows: &[(String, u64)]) -> String {
    // a single day is a dot in an empty box
    if rows.len() < 2 || empty(rows) {
        return bars(title, "", rows);
    }
    let most = rows.iter().map(|r| r.1).max().unwrap_or(1).max(1);
    let points: Vec<(f64, f64)> = rows.iter().enumerate().map(|(i, r)| (10.0 + i as f64 * 532.0 / (rows.len() - 1) as f64, 130.0 - r.1 as f64 * 105.0 / most as f64)).collect();
    let path: Vec<String> = points.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
    let dots: String = points.iter().map(|(x, y)| format!("<circle cx='{x:.1}' cy='{y:.1}' r='3' fill='#000000'/>")).collect();
    let (first, last) = (&rows[0].0, &rows[rows.len() - 1].0);
    let body = [
        rect(0.0, 130.0, f64::from(WIDE), 1.0, "#cccccc"),
        format!("<polyline fill='none' stroke='#000000' stroke-width='2' points='{}'/>", path.join(" ")),
        dots,
        text(0.0, 12.0, 11, "start", &format!("most {}", short(most))),
        text(0.0, 148.0, 11, "start", first),
        text(f64::from(WIDE), 148.0, 11, "end", last),
    ]
    .concat();
    chart(title, 154, &body)
}

/// Biggest first
fn rows(map: &BTreeMap<String, u64>) -> Vec<(String, u64)> {
    let mut rows = in_order(map);
    rows.sort_by(|a, b| b.1.cmp(&a.1));
    rows
}

/// By name, days stay in time order
fn in_order(map: &BTreeMap<String, u64>) -> Vec<(String, u64)> {
    map.iter().map(|(k, v)| (k.clone(), *v)).collect()
}

/// A compare table and then each session as a timeline, newest first. Plain text rows, Azaro Reader has no tables
fn sessions_view(t: &Totals) -> String {
    if t.sessions.is_empty() {
        return "<h2>Sessions</h2><p>nothing yet, sessions are noted from now on and /new starts a new one</p>".into();
    }
    let mut out = String::from("<h2>Compare sessions</h2>");
    let head = "chat  session  turns  tokens  secs  picks  passed/failed  repairs";
    out.push_str(&format!("<p><b>{head}</b></p>"));
    for (id, s) in t.sessions.iter().rev().take(30) {
        let row = format!("{}  {}  {}  {}  {}  {}  {}/{}  {}", s.chat, id, s.turns, short(s.tokens), s.secs, s.picks, s.passed, s.failed, s.repairs);
        out.push_str(&format!("<p>{}</p>", escape(&row)));
    }
    for (id, s) in t.sessions.iter().rev().take(10) {
        out.push_str(&format!("<h2>Chat {} session {}</h2>", s.chat, escape(id)));
        for e in s.events.iter().take(200) {
            out.push_str(&format!("<p>{}</p>", escape(e)));
        }
    }
    out
}

/// One page, no scripts and nothing from the internet
pub fn page(t: &Totals) -> String {
    // Gemini gives no price, a zero would read as free
    let cost = if t.cost > 0.0 { format!("${:.2}", t.cost) } else { "unknown".into() };
    let tiles: String = [
        (short(t.tokens.iter().sum()), "tokens"),
        (cost, "Claude, list price"),
        (t.turns.to_string(), "AI turns"),
        (t.yours.to_string(), "messages from you"),
        (t.asked.to_string(), "approvals asked"),
        (format!("{} MB", t.zwake_ram), "Zwake itself, peak"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (value, name))| {
        let (x, y) = ((i % 3) as f64 * 186.0, (i / 3) as f64 * 62.0);
        [rect(x, y, 178.0, 54.0, "#f0f0f0"), text(x + 10.0, y + 28.0, 22, "start", value), text(x + 10.0, y + 45.0, 11, "start", name)].concat()
    })
    .collect();
    let kinds: Vec<(String, u64)> = KINDS.iter().zip(t.tokens).map(|((_, name), n)| (name.to_string(), n)).collect();
    let jobs = [("passed".to_string(), t.passed), ("failed".to_string(), t.failed)];
    let charts = [
        pie("Tokens by teammate", &rows(&t.who_tokens)),
        pie("Tokens by kind", &kinds),
        pie("Tokens by provider", &rows(&t.provider_tokens)),
        pie("By provider, cached reads counted as a tenth", &rows(&t.provider_weighted)),
        pie("Autopilot builds", &jobs),
        bars("Time working", "s", &rows(&t.who_secs)),
        bars("Peak RAM of each AI", "MB", &rows(&t.who_ram)),
        bars("Repairs a build needed", "builds", &in_order(&t.repairs)),
        line("Tokens by day", &in_order(&t.day_tokens)),
    ]
    .concat();
    let sessions = sessions_view(t);
    let note = if t.uncounted > 0 { format!("<p>{} turns reported no tokens, so they are missing from the token charts</p>", t.uncounted) } else { String::new() };
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>Zwake metrics</title><style>\
         body{{font:15px system-ui,sans-serif;background:#fff;color:#000;max-width:{WIDE}px;margin:32px auto;padding:0 16px}}svg{{max-width:100%;height:auto;display:block}}h2{{font-size:15px;margin:28px 0 8px}}\
         </style></head><body><h1>Zwake metrics</h1><p>This project, since metrics began. It counts what Zwake used, it does not yet compare that with working without Zwake</p>{note}{}{charts}{sessions}</body></html>",
        chart("Totals", 120, &tiles)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_turns_and_draws_them() {
        let result = json!({"usage": {"input_tokens": 2, "output_tokens": 4, "cache_creation_input_tokens": 10, "cache_read_input_tokens": 20}, "total_cost_usd": 0.5});
        let facts = [
            json!({"t": "turn", "who": "z<", "day": "2026-12-04", "secs": 3, "ram_mb": 200, "zwake_mb": 8, "usage": claude_usage(&result)}),
            json!({"t": "turn", "who": "sara", "day": "2026-12-04", "usage": null}),
            json!({"t": "you"}),
            json!({"t": "job", "passed": true, "repairs": 1}),
        ];
        let t = totals(&facts);
        assert_eq!((t.turns, t.uncounted, t.tokens, t.cost, t.yours, t.passed), (2, 1, [2, 10, 20, 4], 0.5, 1, 1));
        let html = page(&t);
        assert!(html.contains("z&lt;") && !html.contains("z<") && !html.contains("<script"));
        // only what Azaro Reader can draw
        assert!(!["<table", "dasharray", "transform", "<ul"].iter().any(|no| html.contains(no)));
        assert!(pie("p", &[("a".into(), 1), ("b".into(), 3)]).contains("<polygon points='80,80"));
        assert!(page(&totals(&[])).contains("nothing yet"));
        let tagged = [json!({"t": "pick", "model": "haiku", "reason": "small", "session": "s1", "chat": 2, "at": "10-00-00"}), json!({"t": "step", "stage": "BUILD", "session": "s1", "chat": 2, "at": "10-00-01"})];
        let view = page(&totals(&tagged));
        assert!(view.contains("filter picked haiku") && view.contains("autopilot BUILD") && view.contains("Chat 2 session s1"));
        assert!(claude_usage(&json!({})).is_none() && acp_usage(&json!({"stopReason": "end_turn"})).is_none());
    }
}
