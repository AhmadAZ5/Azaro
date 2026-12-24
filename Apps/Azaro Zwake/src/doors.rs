// The doors Zwake checks before an agent action runs and before its reply is shown.
// Order: the action gate first, then the reply format, then the ping watch. A blocked action never reaches the reply check.
use crate::guard;
use serde_json::Value;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

pub const PLAN_SECTIONS: [&str; 6] = ["Goal", "Steps", "Files to Create", "Files to Modify", "Reusability Notes", "Comments Plan"];
// Three resends, then Eng.Awni decides. More than that wastes tokens on a model that is not listening.
pub const MAX_BOUNCES: u32 = 3;
pub const MAX_MISSED_PINGS: u32 = 10;
pub const PING_MIN: Duration = Duration::from_secs(30);
pub const PING_MAX: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq)]
pub enum Gate {
    Allow,
    Ask(&'static str),
}

/// Decides if an agent action may run. Settings changes always ask, then the destructive list.
pub fn gate(tool: &str, input: &Value) -> Gate {
    if guard::loosens(input) {
        return Gate::Ask("it changes what runs unasked");
    }
    match guard::risky(tool, input) {
        Some(why) => Gate::Ask(why),
        None => Gate::Allow,
    }
}

/// Runs the action only when the gate allows it. A blocked action is never called.
pub fn run_gated<T>(tool: &str, input: &Value, action: impl FnOnce() -> T) -> Result<T, &'static str> {
    match gate(tool, input) {
        Gate::Allow => Ok(action()),
        Gate::Ask(why) => Err(why),
    }
}

/// Plan sections missing from a reply. Matches a heading or list line, ignoring markdown marks and case.
pub fn plan_missing(reply: &str) -> Vec<&'static str> {
    let lines: Vec<String> = reply.lines().map(normalize).collect();
    PLAN_SECTIONS.iter().copied().filter(|section| !lines.iter().any(|line| line.eq_ignore_ascii_case(section))).collect()
}

fn normalize(line: &str) -> String {
    line.trim()
        .trim_start_matches(|c: char| "#*-. 0123456789".contains(c))
        .trim_end_matches(|c: char| "*: ".contains(c))
        .to_string()
}

#[derive(Debug, PartialEq)]
pub enum Reply {
    Show,
    Bounce { missing: Vec<&'static str> },
    AskEng { missing: Vec<&'static str> },
}

#[derive(Default)]
pub struct Bouncer {
    bounces: u32,
}

impl Bouncer {
    /// A good reply clears the count. A bad one is resent up to MAX_BOUNCES times, then it goes to Eng.Awni.
    pub fn check(&mut self, reply: &str) -> Reply {
        let missing = plan_missing(reply);
        if missing.is_empty() {
            self.bounces = 0;
            return Reply::Show;
        }
        self.bounces += 1;
        if self.bounces > MAX_BOUNCES {
            Reply::AskEng { missing }
        } else {
            Reply::Bounce { missing }
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Ping {
    Alive,
    Missed(u32),
    Stop,
}

/// Pings a Zwake Main or Foreman every 30 to 60 seconds. The caller passes the time, so tests need no waiting.
pub struct PingWatch {
    every: Duration,
    last: Instant,
    missed: u32,
}

impl PingWatch {
    pub fn new(every: Duration, now: Instant) -> Self {
        Self { every: every.clamp(PING_MIN, PING_MAX), last: now, missed: 0 }
    }

    pub fn due(&self, now: Instant) -> bool {
        now.duration_since(self.last) >= self.every
    }

    /// Records one ping. Ten misses in a row mean stop: the caller writes the dropoff and ends the work.
    pub fn record(&mut self, now: Instant, answered: bool) -> Ping {
        self.last = now;
        if answered {
            self.missed = 0;
            return Ping::Alive;
        }
        self.missed += 1;
        if self.missed >= MAX_MISSED_PINGS {
            Ping::Stop
        } else {
            Ping::Missed(self.missed)
        }
    }
}

/// Puts a dated entry at the top of dropoff.md, newest first, and keeps what was there.
pub fn write_dropoff(path: &Path, date: &str, session: &str, reason: &str) -> io::Result<()> {
    let old = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    let entry = format!("## {date} {session}\n\nDone, State: {reason}\nNext: pick a, b or c with Eng.Awni\n\n");
    fs::write(path, entry + &old)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plan(extra: &str) -> String {
        format!("Goal\nx\nSteps\n1- a\nFiles to Create\nnone\nFiles to Modify\nnone\nReusability Notes\nnone\nComments Plan\n{extra}")
    }

    #[test]
    fn blocked_action_never_runs() {
        let mut ran = false;
        let blocked = run_gated("Bash", &json!({"command": "rm -rf ."}), || ran = true);
        assert_eq!(blocked, Err("it deletes"));
        assert!(!ran);
        assert_eq!(run_gated("Bash", &json!({"command": "cargo build"}), || 7), Ok(7));
        assert_eq!(gate("Write", &json!({"file_path": "D:\\p\\.claude\\settings.json"})), Gate::Ask("it changes what runs unasked"));
    }

    #[test]
    fn plan_format_bounces_then_asks_after_three_resends() {
        let mut b = Bouncer::default();
        for _ in 0..MAX_BOUNCES {
            assert!(matches!(b.check("just some text"), Reply::Bounce { .. }));
        }
        assert!(matches!(b.check("just some text"), Reply::AskEng { .. }));
        assert_eq!(b.check(&plan("ok")), Reply::Show);
        assert!(matches!(b.check("bad"), Reply::Bounce { .. }));
    }

    #[test]
    fn missing_sections_are_named() {
        assert_eq!(plan_missing("## Goal\n**Steps**"), vec!["Files to Create", "Files to Modify", "Reusability Notes", "Comments Plan"]);
        assert!(plan_missing(&plan("done")).is_empty());
    }

    #[test]
    fn ten_missed_pings_stop_and_write_dropoff() {
        let t0 = Instant::now();
        let mut watch = PingWatch::new(Duration::from_secs(5), t0);
        assert_eq!(watch.every, PING_MIN, "a short interval is raised to 30 s");
        let mut last = Ping::Alive;
        for n in 1..=MAX_MISSED_PINGS {
            let now = t0 + PING_MIN * n;
            assert!(watch.due(now));
            last = watch.record(now, false);
            if n < MAX_MISSED_PINGS {
                assert_eq!(last, Ping::Missed(n));
            }
        }
        assert_eq!(last, Ping::Stop);
        let dir = crate::store::tests::scratch();
        let file = dir.join("dropoff.md");
        fs::write(&file, "# Dropoff\n").unwrap();
        write_dropoff(&file, "2026-12-22", "main", "10 missed pings").unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("## 2026-12-22 main") && text.ends_with("# Dropoff\n"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn answer_resets_missed_count() {
        let t0 = Instant::now();
        let mut watch = PingWatch::new(PING_MAX, t0);
        assert_eq!(watch.record(t0 + PING_MAX, false), Ping::Missed(1));
        assert_eq!(watch.record(t0 + PING_MAX * 2, true), Ping::Alive);
        assert_eq!(watch.record(t0 + PING_MAX * 3, false), Ping::Missed(1));
    }
}
