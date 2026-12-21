// Usage limits, asked from each program itself. None of these sends a message to a model
use crate::team::Kind;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Error, Result, Write};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    pub label: String,
    /// percent still available
    pub left: u8,
    pub resets: u64,
}

fn limit(label: &str, used_percent: f64, resets: u64) -> Limit {
    Limit { label: label.into(), left: (100.0 - used_percent).round().clamp(0.0, 100.0) as u8, resets }
}

/// "2026-12-03T20:30:00.45+00:00" or "...Z" to seconds since 1970
pub fn epoch(iso: &str) -> Option<u64> {
    let number = |from: usize, to: usize| iso.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    // days since 1970 for a civil date, counting years from March so the leap day falls at the end
    let y = if month <= 2 { year - 1 } else { year };
    let m = (month + 9) % 12;
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719468;
    let mut seconds = days * 86400 + hour * 3600 + minute * 60 + second;
    let tail = &iso[19..];
    if let Some(at) = tail.rfind(['+', '-']) {
        let offset = tail[at + 1..].split_once(':')?;
        let shift = offset.0.parse::<i64>().ok()? * 3600 + offset.1.parse::<i64>().ok()? * 60;
        seconds -= if tail.as_bytes()[at] == b'+' { shift } else { -shift };
    }
    u64::try_from(seconds).ok()
}

pub fn resets_in(resets: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let minutes = resets.saturating_sub(now) / 60;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h{:02}", minutes / 60, minutes % 60),
        _ => format!("{}d", minutes / 1440),
    }
}

/// The answer to Claude's get_usage request
fn from_claude_usage(rate_limits: &Value) -> Vec<Limit> {
    [("5h", "five_hour"), ("week", "seven_day")]
        .iter()
        .filter_map(|(label, key)| {
            let window = &rate_limits[*key];
            Some(limit(label, window["utilization"].as_f64()?, window["resets_at"].as_str().and_then(epoch).unwrap_or(0)))
        })
        .collect()
}

/// The rate_limit_event Claude sends during a turn, here utilization is a fraction
pub fn from_claude_event(info: &Value) -> Vec<Limit> {
    [("5h", "five_hour"), ("week", "seven_day")]
        .iter()
        .filter_map(|(label, key)| {
            let window = &info["unifiedWindows"][*key];
            Some(limit(label, window["utilization"].as_f64()? * 100.0, window["resetsAt"].as_u64().unwrap_or(0)))
        })
        .collect()
}

fn from_codex(rate_limits: &Value) -> Vec<Limit> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let window = &rate_limits[*key];
            // the window length depends on the plan, a free plan has no 5 hour one
            let label = match window["windowDurationMins"].as_u64()? {
                300 => "5h".to_string(),
                10080 => "week".to_string(),
                minutes => format!("{}d", minutes / 1440),
            };
            Some(limit(&label, window["usedPercent"].as_f64()?, window["resetsAt"].as_u64().unwrap_or(0)))
        })
        .collect()
}

/// Lines of "agy usage": group, name, remaining, reset time, split by tabs
fn from_agy(text: &str) -> Vec<Limit> {
    let mut found: Vec<Limit> = text
        .lines()
        .filter(|l| l.starts_with("Gemini"))
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
            let [_, name, left, resets] = fields[..] else { return None };
            let label = if name.starts_with("Five Hour") { "5h" } else if name.starts_with("Weekly") { "week" } else { return None };
            Some(Limit { label: label.into(), left: left.trim_end_matches('%').parse().ok()?, resets: epoch(resets).unwrap_or(0) })
        })
        .collect();
    found.sort_by_key(|l| l.label != "5h");
    found
}

/// Writes the requests to a program speaking JSON lines and returns the first answer `pick` accepts
fn ask_json(mut command: Command, requests: &[Value], pick: impl Fn(&Value) -> Option<Vec<Limit>>) -> Result<Vec<Limit>> {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut input = child.stdin.take().ok_or_else(|| Error::other("no input pipe"))?;
    let output = child.stdout.take().ok_or_else(|| Error::other("no output pipe"))?;
    for request in requests {
        writeln!(input, "{request}")?;
    }
    let found = BufReader::new(output).lines().map_while(Result::ok).find_map(|line| pick(&serde_json::from_str(&line).ok()?));
    drop(input);
    let _ = child.kill();
    let _ = child.wait();
    found.ok_or_else(|| Error::other("no limits in the answer"))
}

pub fn fetch(kind: Kind) -> Result<Vec<Limit>> {
    match kind {
        Kind::Claude => {
            let mut command = crate::claude::base();
            command.args(["--setting-sources", "", "--no-session-persistence"]);
            let ask = |id: &str, subtype: &str| json!({"type": "control_request", "request_id": id, "request": {"subtype": subtype}});
            ask_json(command, &[ask("1", "initialize"), ask("usage", "get_usage")], |event| {
                (event["response"]["request_id"] == "usage").then(|| from_claude_usage(&event["response"]["response"]["rate_limits"]))
            })
        }
        Kind::Codex => {
            let mut command = crate::link::new_hidden(if cfg!(windows) { "codex.cmd" } else { "codex" });
            command.arg("app-server");
            let requests = [
                json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "zwake", "version": env!("CARGO_PKG_VERSION")}}}),
                json!({"method": "initialized"}),
                json!({"id": 2, "method": "account/rateLimits/read"}),
            ];
            ask_json(command, &requests, |event| (event["id"] == 2).then(|| from_codex(&event["result"]["rateLimits"])))
        }
        Kind::Gemini => {
            let out = crate::link::new_hidden(crate::gemini::program()).arg("usage").stdin(Stdio::null()).output()?;
            Ok(from_agy(&String::from_utf8_lossy(&out.stdout)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_times_and_all_three_formats() {
        assert_eq!(epoch("1970-01-02T00:00:00Z"), Some(86400));
        assert_eq!(epoch("2026-12-03T20:30:00.452257+00:00"), Some(1796329800));
        assert_eq!(epoch("2026-12-03T23:30:00+03:00"), Some(1796329800));
        assert_eq!(epoch("soon"), None);
        let claude = from_claude_usage(&json!({"five_hour": {"utilization": 60, "resets_at": "1970-01-02T00:00:00Z"}}));
        assert_eq!(claude, vec![Limit { label: "5h".into(), left: 40, resets: 86400 }]);
        assert_eq!(from_claude_event(&json!({"unifiedWindows": {"seven_day": {"utilization": 0.22, "resetsAt": 5}}}))[0].left, 78);
        let codex = from_codex(&json!({"primary": {"usedPercent": 12, "windowDurationMins": 43200, "resetsAt": 9}, "secondary": null}));
        assert_eq!((codex[0].label.as_str(), codex[0].left), ("30d", 88));
        let agy = from_agy("Gemini Models\tWeekly Limit Remaining\t52%\t2026-12-09T05:39:13Z\nGemini Models\tFive Hour Limit Remaining\t85%\t2026-12-03T22:40:24Z\n");
        assert_eq!((agy[0].label.as_str(), agy[0].left, agy[1].left), ("5h", 85, 52));
    }
}
