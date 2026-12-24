// The line between a small job Zwake does itself and one a team gets. Code holds it, the model is not asked
use serde_json::Value;
use std::time::{Duration, Instant};

pub const MAX_FILES: usize = 2;
pub const MAX_STEPS: usize = 10;
pub const MAX_STEP_TIME: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Meter {
    /// "you do it:" lifts the step and time limits, never the file limit or a permission
    pub free: bool,
    pub files: Vec<String>,
    pub steps: Vec<String>,
    pub running: Option<Instant>,
}

impl Meter {
    /// A tool is about to be used, the reason when that is one too many
    pub fn step(&mut self, label: &str) -> Option<&'static str> {
        self.steps.push(label.to_string());
        self.running = Some(Instant::now());
        (!self.free && self.steps.len() > MAX_STEPS).then_some("more than 10 steps")
    }

    /// Something other than a new tool arrived, so the last one is over
    pub fn settled(&mut self) {
        self.running = None;
    }

    /// The time he takes to answer a permission card does not count
    pub fn answered(&mut self) {
        self.running = self.running.map(|_| Instant::now());
    }

    pub fn too_long(&self) -> Option<&'static str> {
        (!self.free && self.running.is_some_and(|since| since.elapsed() > MAX_STEP_TIME)).then_some("something running for over a minute")
    }

    /// Asked for anything that is not plain reading
    pub fn change(&mut self, input: &Value) -> Option<&'static str> {
        let Some(path) = input["file_path"].as_str().or_else(|| input["path"].as_str()) else { return None };
        if self.files.iter().any(|f| f == path) {
            return None;
        }
        if self.files.len() == MAX_FILES {
            return Some("changes to more than 2 files");
        }
        self.files.push(path.to_string());
        None
    }
}

/// What one card shows for a request, the exact command or file
pub fn details(input: &Value) -> Vec<String> {
    let mut out: Vec<String> = ["command", "file_path", "path", "url"].iter().filter_map(|k| input[*k].as_str().map(String::from)).collect();
    if let (Some(old), Some(new)) = (input["old_string"].as_str(), input["new_string"].as_str()) {
        out.push(format!("replace: {old}\nwith: {new}"));
    }
    if out.is_empty() {
        out.push(input.to_string());
    }
    out
}

/// He asked to be bothered for risky things only: deleting, git push, force, secrets, Zwake's own
/// settings, anything written on C, and any tool not listed here
pub fn needs_him(name: &str, input: &Value, looks: bool) -> bool {
    if looks {
        return false;
    }
    const PLAIN: [&str; 11] = ["Read", "Glob", "Grep", "Edit", "Write", "MultiEdit", "NotebookEdit", "Bash", "PowerShell", "WebSearch", "WebFetch"];
    let target = ["file_path", "path", "pattern", "command"].iter().filter_map(|k| input[*k].as_str()).collect::<Vec<_>>().join(" ").to_lowercase();
    let secret = azaro_zwake::guard::is_secret(&target);
    let reader = matches!(name, "Read" | "Glob" | "Grep");
    let on_c = !reader && input["file_path"].as_str().is_some_and(|p| p.to_lowercase().starts_with("c:"));
    let only_looks = reader || input["command"].as_str().is_some_and(azaro_zwake::guard::only_reads);
    !PLAIN.contains(&name) || secret || on_c || (!only_looks && (azaro_zwake::guard::risky(name, input).is_some() || azaro_zwake::guard::loosens(input)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn small_stays_and_big_leaves() {
        let mut meter = Meter::default();
        for i in 0..MAX_STEPS {
            assert_eq!(meter.step(&format!("Read {i}")), None);
        }
        assert!(meter.step("Read more").is_some());
        assert!(meter.change(&json!({"file_path": "a"})).is_none() && meter.change(&json!({"file_path": "b"})).is_none());
        assert!(meter.change(&json!({"file_path": "a"})).is_none(), "the same file again is not a third");
        assert!(meter.change(&json!({"file_path": "c"})).is_some());
        let mut free = Meter { free: true, ..Default::default() };
        assert!((0..30).all(|_| free.step("x").is_none()) && free.too_long().is_none());
        assert!(!needs_him("Bash", &json!({"command": "ls D:/Uni | head"}), false));
        for (tool, input) in [("Write", json!({"file_path": "D:/a.txt"})), ("Edit", json!({"file_path": "D:/p/.zwake/work/b.py"})), ("Bash", json!({"command": "cargo test"}))] {
            assert!(!needs_him(tool, &input, false), "{tool} {input}");
        }
        for (tool, input) in [
            ("Bash", json!({"command": "rm a"})),
            ("Bash", json!({"command": "git push"})),
            ("Bash", json!({"command": "type C:/u/.env"})),
            ("Write", json!({"file_path": "C:/Users/a/startup.bat"})),
            ("Write", json!({"file_path": "D:/p/.claude/settings.json"})),
            ("mcp__supabase__execute_sql", json!({"query": "drop table x"})),
        ] {
            assert!(needs_him(tool, &input, false), "{tool} {input}");
        }
        assert!(!needs_him("Read", &json!({"file_path": "D:/x.txt"}), false) && needs_him("Read", &json!({"file_path": "C:/u/.claude/.credentials.json"}), false));
        for cmd in ["git commit -m fix", "mkdir D:\\x", "python x.py"] {
            assert!(!needs_him("Bash", &json!({"command": cmd}), false), "{cmd}");
        }
        assert!(needs_him("Bash", &json!({"command": "cargo install ripgrep"}), false));
        assert!(needs_him("Bash", &json!({"command": "mkdir C:\\temp\\x"}), false));
        assert!(!needs_him("Read", &json!({"file_path": "D:/p/.env.example"}), false));
    }
}
