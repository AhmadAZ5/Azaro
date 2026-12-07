// The commands that always ask, whoever runs them and even after go
use serde_json::Value;

/// Why this request must be shown to Eng.Awni, if it must.
/// shortcut: this reads command words, a script written to delete in a roundabout way gets through, a sandbox is the real fix
pub fn risky(tool: &str, input: &Value) -> Option<&'static str> {
    let tool = tool.to_lowercase();
    if tool.contains("delete") || tool.contains("remove") {
        return Some("it deletes");
    }
    input.as_object()?.iter().find_map(|(key, value)| {
        let key = key.to_lowercase();
        // only /limiter may change the daily limit, so a request that touches its file always asks
        let named = key.contains("path") || key.contains("command") || key == "cmd" || key == "title";
        if named && value.to_string().to_lowercase().contains("limiter.json") {
            return Some("it touches your daily limit");
        }
        // agy puts the command in a title when it sends no raw input
        if !(key.contains("command") || key == "cmd" || key == "title") {
            return None;
        }
        let text = match value {
            Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
            other => other.as_str().unwrap_or("").to_string(),
        };
        command(&text.to_lowercase())
    })
}

/// Touches the settings that decide what runs unasked. Under /allow only Eng.Awni says yes to that
pub fn loosens(input: &Value) -> bool {
    input.as_object().into_iter().flatten().any(|(key, value)| {
        let key = key.to_lowercase();
        let named = key.contains("path") || key.contains("command") || key == "cmd" || key == "title";
        let text = value.to_string().to_lowercase().replace("\\\\", "/");
        named && ([".claude", ".gemini", ".zwake", "azaro-zwake-data", ".git/"].iter().any(|part| text.contains(part)))
    })
}

fn command(text: &str) -> Option<&'static str> {
    const CODE: [&str; 6] = ["rmtree", "os.remove", "unlink(", "rmsync", "deletesync", "::delete("];
    if CODE.iter().any(|c| text.contains(c)) {
        return Some("it deletes from code");
    }
    text.split([';', '&', '|', '\n']).find_map(|part| {
        let words: Vec<&str> = part
            .split(|c: char| c.is_whitespace() || "()`\"'{}".contains(c))
            .filter(|w| !w.is_empty())
            .map(|w| w.rsplit(['/', '\\']).next().unwrap_or(w).trim_end_matches(".exe"))
            .collect();
        let has = |word: &str| words.contains(&word);
        const DELETES: [&str; 12] = ["rm", "rmdir", "rd", "del", "erase", "unlink", "remove-item", "ri", "clear-content", "shred", "truncate", "-delete"];
        if words.iter().any(|w| DELETES.contains(w)) {
            return Some("it deletes");
        }
        if words.iter().any(|w| ["diskpart", "format-volume", "clear-disk"].contains(w) || w.starts_with("mkfs")) || (words.first() == Some(&"format") && words.iter().any(|w| w.ends_with(':'))) {
            return Some("it formats a drive");
        }
        if has("git") {
            if has("push") {
                return Some("git push");
            }
            if (has("reset") && has("--hard")) || has("clean") || has("restore") || (has("checkout") && (has("--") || has("."))) || (has("branch") && has("-d")) || (has("stash") && (has("drop") || has("clear"))) {
                return Some("git throws work away");
            }
        }
        if words.iter().any(|w| w.starts_with("--force") || ["-rf", "-fr", "--delete", "/mir"].contains(w)) {
            return Some("it forces");
        }
        if (has("drop") && (has("table") || has("database"))) || (has("gh") && has("delete")) || (has("publish") && (has("npm") || has("cargo"))) {
            return Some("it removes or publishes something outside this folder");
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dangerous_commands_are_caught_and_normal_ones_are_not() {
        for bad in ["rm -rf .", "cd x && del a.txt", "Remove-Item -Recurse x", "git push origin main", "git reset --hard", "git clean -fd", "npm i --force", "/usr/bin/rm a", "cmd /c rmdir /s q", "python -c \"import shutil; shutil.rmtree('x')\"", "format d:"] {
            assert!(risky("Bash", &json!({ "command": bad })).is_some(), "{bad}");
        }
        for fine in ["cargo build", "git status", "git commit -m fix", "echo done > a.txt", "cargo fmt", "ls -l", "git checkout -b feature"] {
            assert!(risky("Bash", &json!({ "command": fine })).is_none(), "{fine}");
        }
        assert!(loosens(&json!({"file_path": "D:\\p\\.claude\\settings.json"})) && loosens(&json!({"command": "echo x > .git/hooks/pre-commit"})));
        assert!(!loosens(&json!({"file_path": "D:\\p\\.gitignore"})) && !loosens(&json!({"content": ".claude"})));
        assert!(risky("run_command", &json!({"CommandLine": "git push"})).is_some());
        assert!(risky("delete_file", &json!({})).is_some());
        assert!(risky("Write", &json!({"file_path": "D:\\z\\azaro-zwake-data\\limiter.json"})).is_some());
        assert!(risky("Bash", &json!({"command": "echo {} > limiter.json"})).is_some());
        assert!(risky("Write", &json!({"content": "rm -rf /"})).is_none(), "file text is not a command");
    }
}
