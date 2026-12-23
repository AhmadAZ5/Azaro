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
        let mut text = value.to_string().to_lowercase().replace("\\\\", "/");
        // the house rule sends working files to .zwake/work, asking for each would be Zwake asking about itself
        if !text.contains("..") {
            text = text.replace(".zwake/work/", "");
        }
        named
            && [".claude", ".gemini", ".zwake", "azaro-zwake-data", ".git/"].iter().any(|part| text.contains(part))
            // a command that only looks changes nothing, so naming those folders is fine
            && !(!key.contains("path") && value.as_str().is_some_and(only_reads))
    })
}

/// True when every part of a command line is a known reader, with nothing that writes or runs something else
pub fn only_reads(command: &str) -> bool {
    const READERS: [&str; 21] = ["cd", "ls", "dir", "cat", "head", "tail", "grep", "rg", "find", "wc", "pwd", "echo", "sort", "uniq", "file", "stat", "tree", "which", "get-childitem", "get-content", "type"];
    let text = command.to_lowercase().replace("2>/dev/null", " ").replace("2>$null", " ").replace("2>&1", " ");
    // secrets still ask, and so does anything run inside another command
    if ["credential", ".env", "`", "$(", "<(", "-exec", "-ok", "-fprint", "-fls", "-delete"].iter().any(|bad| text.contains(bad)) {
        return false;
    }
    let mut parts = vec![String::new()];
    let mut quote = None;
    for c in text.chars() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return false,
            (None, ';' | '&' | '|' | '\n') => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = parts.last_mut() {
            last.push(c);
        }
    }
    parts.iter().all(|part| {
        let mut words = part.split_whitespace();
        words.next().is_none_or(|first| READERS.contains(&first) && !(first == "sort" && words.any(|w| w.starts_with("-o") || w.starts_with("--output"))))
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
    fn looking_inside_protected_folders_does_not_ask_but_writing_there_does() {
        let asks = |c: &str| loosens(&json!({ "command": c }));
        for looks in ["cd /d/Uni; ls -la; cat AGENTS.md 2>/dev/null | head -50; find . -iname '*x*' -not -path '*/.zwake/*'", "grep -ril \"a|b; c > d\" ~/.claude/skills | head", "ls .zwake && cat .zwake/rules.md"] {
            assert!(!asks(looks), "{looks}");
        }
        for writes in ["echo x > .zwake/rules.md", "cp a .claude/settings.json", "cat $(touch .zwake/x)", "find .zwake -exec mv {} /tmp ;", "sort -o .zwake/a b", "cat ~/.claude/.credentials.json", "ls .zwake; python x.py", "tee .git/hooks/pre-commit"] {
            assert!(asks(writes), "{writes}");
        }
        assert!(loosens(&json!({"file_path": ".claude/settings.json"})), "writing a file there still asks");
        assert!(!loosens(&json!({"file_path": "D:\\Uni\\.zwake\\work\\build.py"})) && !asks("python .zwake/work/build.py"));
        assert!(loosens(&json!({"file_path": ".zwake/work/../settings.json"})) && asks("cp x .zwake/rules.md .zwake/work/y"));
    }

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
