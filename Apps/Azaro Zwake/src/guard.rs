// The commands that always ask, whoever runs them and even after go
use serde_json::Value;
use std::path::Path;

/// True when `tool` only inspects files or searches without writing
pub fn is_read_tool(tool: &str) -> bool {
    matches!(tool.to_lowercase().as_str(), "read" | "glob" | "grep" | "ls" | "listdir" | "view" | "find")
}

/// True when text names a secret file or folder (allowing `.env.example`)
pub fn is_secret(text: &str) -> bool {
    let lower = text.to_lowercase().replace('\\', "/");
    let has_env = lower.match_indices(".env").any(|(at, _)| {
        let rest = &lower[at + 4..];
        let is_example = rest.starts_with(".example") && !rest[8..].chars().next().is_some_and(char::is_alphanumeric);
        let next_ok = !rest.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
        next_ok && !is_example
    });
    has_env
        || ["credential", ".ssh", "id_rsa", "id_ed25519", ".pem", ".pfx", "service-account", "client_secret", "secret", "limiter.json"]
            .iter()
            .any(|part| lower.contains(part))
}

fn is_c_path(raw: &str) -> bool {
    let s = raw.trim().trim_matches(['"', '\'']).to_lowercase().replace('\\', "/");
    s.starts_with("c:") || s.starts_with("/c/") || s.starts_with("/mnt/c/")
}

fn is_c_target(raw: &str) -> bool {
    if is_c_path(raw) {
        return true;
    }
    let s = raw.trim().trim_matches(['"', '\'']).to_lowercase();
    [
        "%userprofile%",
        "%localappdata%",
        "%appdata%",
        "%programfiles%",
        "%programfiles(x86)%",
        "%temp%",
        "%tmp%",
        "%systemroot%",
        "%windir%",
        "$env:userprofile",
        "$env:localappdata",
        "$env:appdata",
        "$env:programfiles",
        "$env:programfiles(x86)",
        "$env:temp",
        "$env:tmp",
        "$env:systemroot",
        "$env:windir",
    ]
    .iter()
    .any(|p| s.starts_with(p))
}

/// Why this request must be shown to Eng.Awni, if it must.
/// shortcut: this reads command words, a script written to delete in a roundabout way gets through, a sandbox is the real fix
pub fn risky(tool: &str, input: &Value) -> Option<&'static str> {
    let tool_lower = tool.to_lowercase();
    if tool_lower.contains("delete") || tool_lower.contains("remove") {
        return Some("it deletes");
    }
    if ["send", "email", "mail", "upload", "sms", "slack", "discord", "tweet"].iter().any(|w| tool_lower.contains(w)) {
        return Some("it sends something out");
    }
    if ["purchase", "buy", "charge", "billing", "payment", "invoice", "checkout", "deploy"].iter().any(|w| tool_lower.contains(w)) {
        return Some("it spends money or deploys");
    }
    let reader = is_read_tool(&tool_lower);
    input.as_object()?.iter().find_map(|(key, value)| {
        let key = key.to_lowercase();
        let is_path = key.contains("path");
        let is_cmd = key.contains("command") || key == "cmd" || key == "title";
        let named = is_path || is_cmd || key == "pattern" || key == "glob";
        if !named {
            return None;
        }
        let raw_text = match value {
            Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
            other => other.as_str().map(String::from).unwrap_or_else(|| other.to_string()),
        };
        let lower = raw_text.to_lowercase();
        // only /limiter may change the daily limit, so a request that touches its file always asks
        if (is_path || is_cmd) && lower.contains("limiter.json") {
            return Some("it touches your daily limit");
        }
        if is_secret(&lower) {
            return Some("it touches a secret");
        }
        if !reader && is_path && is_c_path(&raw_text) {
            return Some("it writes to the C drive");
        }
        // agy puts the command in a title when it sends no raw input
        if !is_cmd {
            return None;
        }
        command(&raw_text)
    })
}

/// Routine read-only tool call that does not touch secrets
pub fn is_routine_read(tool: &str, input: &Value) -> bool {
    is_read_tool(tool) && risky(tool, input).is_none() && !loosens(input)
}

/// Touches the settings that decide what runs unasked. Under /allow only Eng.Awni says yes to that
pub fn loosens(input: &Value) -> bool {
    input.as_object().into_iter().flatten().any(|(key, value)| {
        let key = key.to_lowercase();
        let named = key.contains("path") || key.contains("command") || key == "cmd" || key == "title";
        let mut text = value.to_string().to_lowercase().replace("\\\\", "/");
        // working files go to .zwake/work and code copies sit in .zwake/worktrees, asking for each would be Zwake asking about itself
        if !text.contains("..") {
            text = text.replace(".zwake/work/", "").replace(".zwake/worktrees/", "");
        }
        named
            && [".claude", ".gemini", ".zwake", "azaro-zwake-data", ".git/"].iter().any(|part| text.contains(part))
            // a command that only looks changes nothing, so naming those folders is fine
            && !(!key.contains("path") && value.as_str().is_some_and(only_reads))
    })
}

const READERS: [&str; 21] = ["cd", "ls", "dir", "cat", "head", "tail", "grep", "rg", "find", "wc", "pwd", "echo", "sort", "uniq", "file", "stat", "tree", "which", "get-childitem", "get-content", "type"];

fn split_parts(command: &str) -> Option<Vec<String>> {
    let text = command.replace("2>/dev/null", " ").replace("2>$null", " ").replace("2>&1", " ");
    let lower = text.to_lowercase();
    // secrets still ask, and so does anything run inside another command
    if is_secret(&lower) || ["`", "$(", "<(", ">("].iter().any(|bad| lower.contains(bad)) {
        return None;
    }
    let mut parts = vec![String::new()];
    let mut quote = None;
    for c in text.chars() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            // Reject redirects plus unquoted PowerShell subexpressions and script blocks
            (None, '>' | '<' | '(' | ')' | '{' | '}') => return None,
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
    if quote.is_some() {
        return None;
    }
    Some(parts)
}

/// Splits one command segment on whitespace while respecting quotes and stripping quote marks
fn shell_words(part: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut in_word = false;
    for c in part.chars() {
        match (quote, c) {
            (None, '"' | '\'') => {
                quote = Some(c);
                in_word = true;
            }
            (Some(q), c) if c == q => quote = None,
            (None, c) if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            _ => {
                current.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(current);
    }
    words
}

fn has_short_flag(arg: &str, ch: char) -> bool {
    arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains(ch)
}

fn normalize_drive_path(clean: &str) -> Option<String> {
    let bytes = clean.as_bytes();
    // MSYS / Git Bash drive path like /d/AZ/...
    if bytes.len() >= 2 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && (bytes.len() == 2 || bytes[2] == b'/') {
        let drive = (bytes[1] as char).to_ascii_lowercase();
        let rest = clean[2..].replace('\\', "/").to_lowercase();
        return Some(format!("{drive}:{rest}"));
    }
    // Windows absolute path like D:\AZ\... or D:/AZ/...
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') {
        return Some(clean.replace('\\', "/").to_lowercase());
    }
    None
}

fn uniq_writes_file(args: &[&str]) -> bool {
    let mut positional = 0usize;
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if matches!(*arg, "-f" | "-s" | "-w" | "--skip-fields" | "--skip-chars" | "--check-chars") {
            skip_next = true;
            continue;
        }
        if arg.starts_with('-') && *arg != "-" {
            continue;
        }
        positional += 1;
        if positional > 1 {
            return true;
        }
    }
    false
}

/// True when the words after `git` only look. They come as typed, since `-C` picks a folder while
/// `-c` sets config that can run a program. `--output` writes a file, the diff drivers run one
fn git_reads(words: &[String]) -> bool {
    let mut rest = words;
    while rest.first().is_some_and(|w| w == "-C") {
        rest = rest.get(2..).unwrap_or_default();
    }
    let Some(sub) = rest.first() else { return false };
    let args = &rest[1..];
    let runs_or_writes = args.iter().any(|w| ["--out", "--ext-diff", "--textconv", "--open"].iter().any(|bad| w.to_lowercase().starts_with(bad)));
    !runs_or_writes
        && match sub.as_str() {
            "status" | "diff" | "log" | "show" | "rev-parse" | "describe" | "ls-files" | "blame" => true,
            "grep" => !args.iter().any(|w| has_short_flag(w, 'O')),
            // a bare name would create a branch or a tag
            "branch" => args.iter().all(|a| ["--show-current", "--list", "--all", "-a", "-r", "-v", "-vv"].contains(&a.as_str())),
            "tag" => args.iter().all(|a| a == "-l" || a == "--list"),
            _ => false,
        }
}

fn is_reader_part(part: &str) -> bool {
    let lower = part.to_lowercase();
    if ["-exec", "-ok", "-fprint", "-fls", "-delete"].iter().any(|bad| lower.contains(bad)) {
        return false;
    }
    let words: Vec<String> = shell_words(&lower);
    let Some(first) = words.first().map(String::as_str) else { return true };
    if first == "git" {
        return git_reads(&shell_words(part)[1..]);
    }
    if !READERS.contains(&first) {
        return false;
    }
    let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
    match first {
        "sort" => !args.iter().any(|w| has_short_flag(w, 'o') || w.starts_with("--output") || w.starts_with("--compress-program")),
        "rg" => !args.iter().any(|w| *w == "--pre" || w.starts_with("--pre=") || *w == "--pre-glob" || w.starts_with("--pre-glob=")),
        "tree" => !args.iter().any(|w| has_short_flag(w, 'o') || w.starts_with("--output")),
        "uniq" => !uniq_writes_file(&args),
        _ => true,
    }
}

/// True when every part of a command line is a known reader, with nothing that writes or runs something else
pub fn only_reads(command: &str) -> bool {
    let Some(parts) = split_parts(command) else { return false };
    parts.iter().all(|part| is_reader_part(part))
}

fn path_escapes_room(raw: &str, folder: Option<&Path>) -> bool {
    let clean = raw.trim().trim_matches(['"', '\'']);
    if clean.is_empty()
        || is_c_target(clean)
        || clean.starts_with('~')
        || clean.contains('$')
        || (clean.contains('%') && clean.matches('%').count() >= 2)
        || clean.split(['/', '\\']).any(|c| c == "..")
    {
        return true;
    }
    if let Some(norm) = normalize_drive_path(clean) {
        let Some(room) = folder else { return true };
        let Some(room_norm) = normalize_drive_path(&room.to_string_lossy()) else { return true };
        let room_norm = room_norm.trim_end_matches('/');
        let norm_trim = norm.trim_end_matches('/');
        return !(norm_trim == room_norm || norm_trim.strip_prefix(room_norm).is_some_and(|rest| rest.starts_with('/')));
    }
    let drive_prefix = clean.len() >= 2 && clean.as_bytes()[0].is_ascii_alphabetic() && clean.as_bytes()[1] == b':';
    clean.starts_with(['/', '\\']) || drive_prefix || Path::new(clean).is_absolute()
}

fn is_safe_build_or_test_part(part: &str, folder: Option<&Path>) -> bool {
    const SAFE_ENVS: [&str; 6] = ["RUSTUP_HOME", "CARGO_HOME", "CARGO_TARGET_DIR", "RUST_BACKTRACE", "NO_COLOR", "ZWAKE_NO_OPEN"];
    let raw_words = shell_words(part);
    if raw_words.is_empty() {
        return true;
    }
    let mut i = 0;
    while i < raw_words.len() {
        let Some((name_raw, val)) = raw_words[i].split_once('=') else { break };
        // Support both shell NAME=val and PowerShell $env:NAME='val'
        let name = if name_raw.len() >= 5 && name_raw[..5].eq_ignore_ascii_case("$env:") { &name_raw[5..] } else { name_raw };
        let name_upper = name.to_ascii_uppercase();
        if !SAFE_ENVS.contains(&name_upper.as_str())
            || is_c_target(val)
            || val.contains('$')
            || (val.contains('%') && val.matches('%').count() >= 2)
            || val.split(['/', '\\']).any(|c| c == "..")
        {
            return false;
        }
        i += 1;
    }
    let words = &raw_words[i..];
    let Some(first_raw) = words.first() else { return true };
    let first = first_raw.to_lowercase().rsplit(['/', '\\']).next().unwrap_or("").trim_end_matches(".exe").to_string();
    let args: Vec<String> = words[1..].iter().map(|w| w.to_lowercase()).collect();

    // Never allow flags that redirect build outputs outside the room or to C
    let output_flags = ["-o", "--output", "--out-dir", "--target-dir", "--manifest-path", "--dest", "--destination"];
    for (idx, arg) in args.iter().enumerate() {
        if let Some((flag, val)) = arg.split_once('=') {
            if output_flags.contains(&flag) && path_escapes_room(val, folder) {
                return false;
            }
        } else if output_flags.contains(&arg.as_str()) {
            let next = words.get(idx + 2).map(String::as_str).unwrap_or("");
            if next.is_empty() || path_escapes_room(next, folder) {
                return false;
            }
        }
    }

    const BUILD_READERS: [&str; 20] = ["cd", "ls", "dir", "cat", "head", "tail", "grep", "rg", "find", "wc", "pwd", "sort", "uniq", "file", "stat", "tree", "which", "get-childitem", "get-content", "type"];
    match first.as_str() {
        "cd" => words.get(1).is_none_or(|dir| !path_escapes_room(dir, folder)),
        "cargo" => matches!(
            args.first().map(String::as_str),
            Some("build" | "test" | "check" | "clippy" | "fmt" | "doc" | "metadata" | "tree" | "version" | "--version" | "verify-project")
        ) && !args.iter().any(|a| a == "-z" || a == "--config"),
        "rustc" => matches!(args.first().map(String::as_str), Some("--version" | "-v")),
        "git" => git_reads(&words[1..]),
        "npm" => !args.iter().any(|a| matches!(a.as_str(), "-g" | "--global" | "--prefix"))
            && (matches!(args.first().map(String::as_str), Some("test" | "t" | "ls" | "list" | "--version" | "-v"))
                || (args.first().map(String::as_str) == Some("run")
                    && matches!(args.get(1).map(String::as_str), Some("build" | "test" | "check" | "lint" | "typecheck")))),
        "pnpm" | "yarn" => !args.iter().any(|a| matches!(a.as_str(), "-g" | "--global" | "global" | "add" | "install"))
            && matches!(args.first().map(String::as_str), Some("test" | "build" | "lint" | "check" | "--version")),
        "pytest" | "eslint" => true,
        "ruff" => args.first().map(String::as_str) == Some("check"),
        "tsc" => args.iter().any(|a| a == "--noemit"),
        "go" => matches!(args.first().map(String::as_str), Some("test" | "vet" | "build" | "version")),
        "dotnet" => matches!(args.first().map(String::as_str), Some("test" | "build" | "--version")),
        other => BUILD_READERS.contains(&other) && is_reader_part(part),
    }
}

/// True when a command tool runs only known readers or safe local build/test commands with no redirects or escapes
pub fn safe_command(folder: Option<&Path>, tool: &str, input: &Value) -> bool {
    let tool_lower = tool.to_lowercase();
    if !matches!(tool_lower.as_str(), "bash" | "powershell" | "run_command" | "shell") {
        return false;
    }
    let Some(obj) = input.as_object() else { return false };
    let cmd = obj.iter().find_map(|(k, v)| {
        let k = k.to_lowercase();
        (k == "command" || k == "commandline" || k == "cmd").then(|| v.as_str()).flatten()
    });
    let Some(cmd) = cmd else { return false };
    if risky(tool, input).is_some() || loosens(input) {
        return false;
    }
    let Some(parts) = split_parts(cmd) else { return false };
    parts.iter().all(|part| part.trim().is_empty() || is_safe_build_or_test_part(part, folder))
}

fn has_c_write(part: &str, raw_words: &[&str], first: &str) -> bool {
    // Check shell redirects like `> C:\foo` or `>> /c/foo`
    if let Some((_, after)) = part.split_once('>') {
        let target = after.trim_start_matches('>').split_whitespace().next().unwrap_or("");
        if is_c_target(target) {
            return true;
        }
    }
    const WRITE_CMDS: [&str; 15] = ["tee", "out-file", "set-content", "add-content", "new-item", "copy-item", "move-item", "cp", "mv", "copy", "mkdir", "md", "robocopy", "xcopy", "expand-archive"];
    const OUT_FLAGS: [&str; 6] = ["-outfile", "-destination", "-destinationpath", "-filepath", "--output", "-o"];
    if (WRITE_CMDS.contains(&first) || (first == "git" && raw_words.iter().skip(1).any(|w| w.eq_ignore_ascii_case("clone"))))
        && raw_words.iter().skip(1).any(|w| is_c_target(w))
    {
        return true;
    }
    raw_words.windows(2).any(|pair| {
        let flag = pair[0].to_lowercase();
        OUT_FLAGS.contains(&flag.as_str()) && is_c_target(pair[1])
    }) || raw_words.iter().any(|w| {
        let lower = w.to_lowercase();
        OUT_FLAGS.iter().any(|f| lower.strip_prefix(f).and_then(|r| r.strip_prefix('=')).is_some_and(is_c_target))
    })
}

fn is_curl_or_wget_send(first: &str, raw_words: &[&str], lower_words: &[&str]) -> bool {
    if first == "curl" {
        let sends_flag = raw_words.iter().skip(1).any(|w| {
            matches!(*w, "-d" | "-F" | "-T" | "--data" | "--data-raw" | "--data-binary" | "--data-urlencode" | "--form" | "--upload-file" | "--json")
                || w.starts_with("--data=")
                || w.starts_with("--data-raw=")
                || w.starts_with("--data-binary=")
                || w.starts_with("--form=")
                || w.starts_with("--upload-file=")
                || w.starts_with("--json=")
                || (w.starts_with("-d") && !w.starts_with("--") && w.len() > 2)
                || (w.starts_with("-F") && w.len() > 2)
                || (w.starts_with("-T") && w.len() > 2)
        });
        let sends_method = lower_words.windows(2).any(|p| matches!(p[0], "-x" | "--request") && matches!(p[1], "post" | "put" | "patch" | "delete"))
            || lower_words.iter().any(|w| matches!(*w, "-xpost" | "-xput" | "-xpatch" | "-xdelete" | "--request=post" | "--request=put" | "--request=patch" | "--request=delete"));
        return sends_flag || sends_method;
    }
    if first == "wget" {
        return lower_words.iter().any(|w| w.starts_with("--post-data") || w.starts_with("--post-file") || w.starts_with("--method=post") || w.starts_with("--method=put") || w.starts_with("--method=patch") || w.starts_with("--body-data") || w.starts_with("--body-file"));
    }
    false
}

fn command(text: &str) -> Option<&'static str> {
    let lower_all = text.to_lowercase();
    const CODE: [&str; 6] = ["rmtree", "os.remove", "unlink(", "rmsync", "deletesync", "::delete("];
    if CODE.iter().any(|c| lower_all.contains(c)) {
        return Some("it deletes from code");
    }
    text.split([';', '&', '|', '\n']).find_map(|part| {
        let raw_words: Vec<&str> = part
            .split(|c: char| c.is_whitespace() || "()`\"'{}".contains(c))
            .filter(|w| !w.is_empty())
            .collect();
        let lower_part = part.to_lowercase();
        let words: Vec<&str> = lower_part
            .split(|c: char| c.is_whitespace() || "()`\"'{}".contains(c))
            .filter(|w| !w.is_empty())
            .map(|w| w.rsplit(['/', '\\']).next().unwrap_or(w).trim_end_matches(".exe"))
            .collect();
        // Skip leading NAME=VAL env assignments so e.g. CARGO_HOME=... cargo install is still caught
        let first = raw_words
            .iter()
            .zip(words.iter())
            .find(|(raw, _)| !raw.contains('='))
            .map(|(_, w)| *w)
            .unwrap_or("");
        let has = |word: &str| words.contains(&word);
        const DELETES: [&str; 12] = ["rm", "rmdir", "rd", "del", "erase", "unlink", "remove-item", "ri", "clear-content", "shred", "truncate", "-delete"];
        if words.iter().any(|w| DELETES.contains(w)) {
            return Some("it deletes");
        }
        if words.iter().any(|w| ["diskpart", "format-volume", "clear-disk"].contains(w) || w.starts_with("mkfs")) || (first == "format" && words.iter().any(|w| w.ends_with(':'))) {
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
        // Outbound sends, uploads, PRs, and email
        const SEND_CMDS: [&str; 8] = ["scp", "sftp", "rsync", "ftp", "send-mailmessage", "sendmail", "mailx", "azcopy"];
        if SEND_CMDS.contains(&first)
            || is_curl_or_wget_send(first, &raw_words, &words)
            || (matches!(first, "irm" | "iwr" | "invoke-restmethod" | "invoke-webrequest")
                && (has("-body")
                    || has("-infile")
                    || words.windows(2).any(|p| p[0] == "-method" && matches!(p[1], "post" | "put" | "patch" | "delete"))))
            || (has("gh")
                && ((has("pr") && ["create", "comment", "merge", "review", "edit", "close"].iter().any(|w| has(w)))
                    || (has("issue") && ["create", "comment", "close"].iter().any(|w| has(w)))
                    || (has("release") && has("create"))
                    || (has("gist") && has("create"))))
            || (has("twine") && has("upload"))
            || (matches!(first, "docker" | "podman") && has("push"))
            || (has("aws") && has("s3") && ["cp", "sync", "mv"].iter().any(|w| has(w)))
            || (has("gsutil") && ["cp", "rsync", "mv"].iter().any(|w| has(w)))
        {
            return Some("it sends something out");
        }
        // Spend, deploys, and paid cloud resource creation
        if (has("vercel") && (has("--prod") || has("deploy")))
            || (has("netlify") && has("deploy"))
            || (matches!(first, "fly" | "flyctl") && (has("deploy") || has("launch")))
            || (has("railway") && has("up"))
            || (has("wrangler") && (has("deploy") || has("publish")))
            || (has("firebase") && has("deploy"))
            || (has("supabase") && (has("deploy") || has("push")))
            || (has("heroku") && (has("create") || has("deploy")))
            || (has("terraform") && has("apply"))
            || (has("pulumi") && has("up"))
            || (has("helm") && (has("install") || has("upgrade")))
            || (has("kubectl") && (has("apply") || has("create")))
            || (first == "aws"
                && words.iter().any(|w| {
                    ["create-", "run-instances", "deploy", "buy-", "purchase-", "allocate-", "start-instances"].iter().any(|p| w.starts_with(p))
                }))
            || (first == "gcloud" && ["create", "deploy", "enable"].iter().any(|w| has(w)))
            || (first == "az" && ["create", "deploy", "up"].iter().any(|w| has(w)))
        {
            return Some("it spends money or deploys");
        }
        // Installers that default to the C drive, and explicit writes to C
        // Check raw_words because `words` strips directory prefixes (e.g. D:\Dev\py -> py)
        let pip_to_d = raw_words.windows(2).any(|p| {
            let flag = p[0].to_lowercase();
            let val = p[1].to_lowercase().replace('\\', "/");
            matches!(flag.as_str(), "--target" | "-t") && (val.starts_with("d:") || val.starts_with("/d/"))
        });
        if (matches!(first, "winget" | "choco" | "chocolatey" | "scoop") && has("install"))
            || matches!(first, "msiexec" | "rustup" | "install-module")
            || (first == "cargo" && has("install"))
            || (matches!(first, "npm" | "pnpm" | "yarn") && ["install", "i", "add"].iter().any(|w| has(w)) && (has("-g") || has("--global") || has("global")))
            || (matches!(first, "pip" | "pip3") && has("install") && !pip_to_d)
            || (matches!(first, "py" | "python" | "python3") && has("pip") && has("install") && !pip_to_d)
        {
            return Some("it installs on the C drive");
        }
        if has_c_write(part, &raw_words, first) {
            return Some("it writes to the C drive");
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
        for fine in ["cargo build", "git status", "git commit -m fix", "echo done > a.txt", "cargo fmt", "ls -l", "git checkout -b feature", "curl -s https://example.com", "cat C:\\Windows\\win.ini"] {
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

    #[test]
    fn send_spend_c_drive_and_secrets_always_ask() {
        for (tool, input, expected) in [
            ("Bash", json!({"command": "curl -X POST https://api.example.com/a"}), "sends"),
            ("Bash", json!({"command": "curl -F file=@a.txt https://example.com/upload"}), "sends"),
            ("Bash", json!({"command": "curl -d '{\"a\":1}' https://example.com"}), "sends"),
            ("Bash", json!({"command": "scp a.txt user@host:/tmp/"}), "sends"),
            ("Bash", json!({"command": "gh pr create --title test"}), "sends"),
            ("Bash", json!({"command": "Invoke-RestMethod -Method Post -Uri https://example.com"}), "sends"),
            ("send_email", json!({"to": "a@b.com"}), "sends"),
            ("Bash", json!({"command": "vercel --prod"}), "spends"),
            ("Bash", json!({"command": "terraform apply"}), "spends"),
            ("Bash", json!({"command": "aws ec2 run-instances --image-id ami-1"}), "spends"),
            ("purchase_item", json!({"id": "x"}), "spends"),
            ("Bash", json!({"command": "winget install Git.Git"}), "C drive"),
            ("Bash", json!({"command": "choco install jq"}), "C drive"),
            ("Bash", json!({"command": "msiexec /i app.msi"}), "C drive"),
            ("Bash", json!({"command": "npm install -g typescript"}), "C drive"),
            ("Bash", json!({"command": "pip install requests"}), "C drive"),
            ("Bash", json!({"command": "echo hi > C:\\temp\\a.txt"}), "C drive"),
            ("Write", json!({"file_path": "C:\\Users\\AZ\\a.txt"}), "C drive"),
            ("Read", json!({"file_path": "D:\\app\\.env"}), "secret"),
            ("Read", json!({"file_path": "D:\\app\\credentials.json"}), "secret"),
        ] {
            let got = risky(tool, &input).unwrap_or_else(|| panic!("{tool} {input} should ask"));
            assert!(got.contains(expected), "{tool} {input}: got {got}, expected {expected}");
        }
        assert!(risky("Read", &json!({"file_path": "C:\\temp\\notes.txt"})).is_none());
        assert!(risky("Read", &json!({"file_path": "D:\\app\\.env.example"})).is_none());
        assert!(risky("Bash", &json!({"command": "pip install --target D:\\Dev\\py requests"})).is_none());
        for (cmd, expected) in [
            ("cargo install ripgrep", "C drive"),
            ("CARGO_HOME=D:\\Dev\\cargo cargo install ripgrep", "C drive"),
            ("rustup update", "C drive"),
            ("scoop install jq", "C drive"),
            ("Install-Module Pester", "C drive"),
            ("py -m pip install requests", "C drive"),
            ("mkdir C:\\temp\\newdir", "C drive"),
            ("mkdir %TEMP%\\newdir", "C drive"),
            ("robocopy src C:\\backup", "C drive"),
            ("xcopy src C:\\backup", "C drive"),
            ("Expand-Archive a.zip -DestinationPath C:\\out", "C drive"),
            ("git clone https://example.com/r.git C:\\repo", "C drive"),
        ] {
            let got = risky("Bash", &json!({"command": cmd})).unwrap_or_else(|| panic!("{cmd} should ask"));
            assert!(got.contains(expected), "{cmd}: got {got}, expected {expected}");
        }
        assert!(risky("Bash", &json!({"command": "git clone https://example.com/r.git D:\\repo"})).is_none());
        assert!(risky("Bash", &json!({"command": "py -m pip install --target D:\\Dev\\py requests"})).is_none());
    }

    #[test]
    fn routine_reads_and_safe_build_test_commands_pass_without_redirects() {
        let room = Path::new("D:\\AZ\\Azaro\\room");
        assert!(is_routine_read("Read", &json!({"file_path": "D:\\AZ\\Azaro\\room\\src\\main.rs"})));
        assert!(!is_routine_read("Read", &json!({"file_path": "D:\\AZ\\Azaro\\room\\.env"})));
        assert!(!is_routine_read("Write", &json!({"file_path": "D:\\AZ\\Azaro\\room\\a.rs"})));

        for ok in [
            "cargo test",
            "cargo build --release",
            "CARGO_TARGET_DIR=D:\\Dev\\cargo-target cargo check",
            "$env:CARGO_HOME='D:\\Dev\\cargo'; cargo test",
            "git status && git diff",
            "npm test",
            "ls src | head -20",
            "uniq -c notes.txt",
            "sort -u notes.txt",
            "tree -a src",
            "git grep -n foo",
            "rg \"foo\" src",
        ] {
            assert!(safe_command(Some(room), "Bash", &json!({"command": ok})), "{ok}");
        }
        let spaced = Path::new("D:\\AZ\\Azaro\\Apps\\Azaro Zwake");
        for ok in [
            "cd \"D:\\AZ\\Azaro\\Apps\\Azaro Zwake\" && cargo test",
            "cd \"/d/AZ/Azaro/Apps/Azaro Zwake\" && cargo test",
            "cd \"/d/AZ/Azaro/Apps/Azaro Zwake/main\" && cargo test",
        ] {
            assert!(safe_command(Some(spaced), "Bash", &json!({"command": ok})), "{ok}");
        }
        for bad in [
            "cd \"D:\\AZ\\other\" && cargo test",
            "cd \"/d/AZ/Azaro/Apps/Azaro Zwake2\" && cargo test",
            "cd /d/other && cargo test",
            "cd /c/temp && cargo test",
            "$env:PATH='D:\\evil'; cargo test",
            "$env:CARGO_HOME='C:\\cargo'; cargo test",
        ] {
            assert!(!safe_command(Some(spaced), "Bash", &json!({"command": bad})), "{bad}");
        }
        for bad in [
            "cargo test > out.txt",
            "cargo test && python evil.py",
            "cargo build --target-dir ../outside",
            "cargo build --target-dir \\Windows\\temp",
            "cargo build --target-dir /tmp/out",
            "cargo build --target-dir ~/out",
            "cargo build --target-dir $HOME/out",
            "cargo build --target-dir %TEMP%\\out",
            "cargo test $(echo hi)",
            "ls (python evil.py)",
            "sort { evil }",
            "sort --compress-program=evil notes.txt",
            "sort -uo out in",
            "sort -ruoout in",
            "rg --pre=evil foo",
            "rg --pre evil foo",
            "rg \"--pre=evil\" x",
            "rg \"--pre\" evil x",
            "git grep -O vim foo",
            "git grep \"-O\" x",
            "git grep -nOvim x",
            "git grep --open-files-in-pager=vim foo",
            "tree -o out.txt",
            "tree -ao out",
            "uniq in.txt out.txt",
            "uniq \"in.txt\" \"out.txt\"",
            "cd .. && cargo test",
            "cd \\Windows && ls",
            "cd /tmp && ls",
            "cd ~ && ls",
            "cd $HOME && ls",
            "cd %TEMP% && ls",
            "cat .env",
            "cargo test && rm -rf .",
        ] {
            assert!(!safe_command(Some(room), "Bash", &json!({"command": bad})), "{bad}");
        }
        let looked = r#"cd "/d/AZ/Azaro" && git branch --show-current; git log --format='%h %ad %s' --date=format:'%d %H:%M' -5; grep -m1 '^version' "Apps/Azaro Zwake/main/Cargo.toml"; git status --short -- "Apps/Azaro Zwake"; git -C .zwake/worktrees/foreman-forest status --short; git -C .zwake/worktrees/foreman-forest log --oneline -2; git status -sb | head -1"#;
        assert!(only_reads(looked) && !loosens(&json!({ "command": looked })));
        for bad in ["git -c core.pager=evil log", "git diff --output=a.txt", "git branch new", "git tag v1", "git commit -m x", "git -C x push"] {
            assert!(!only_reads(bad), "{bad}");
        }
        assert!(loosens(&json!({"file_path": "D:/a/.zwake/worktrees/x/.claude/settings.json"})) && loosens(&json!({"file_path": "D:/a/.zwake/worktrees/x/.zwake/rules.md"})));
        assert!(!only_reads("ls (python evil.py)"));
        assert!(!only_reads("sort { evil }"));
        assert!(!only_reads("rg --pre evil foo"));
        assert!(!only_reads("rg \"--pre=evil\" x"));
        assert!(!only_reads("sort -uo out in"));
        assert!(!only_reads("tree -ao out"));
        assert!(!only_reads("tree -o out.txt"));
        assert!(!only_reads("uniq in.txt out.txt"));
        assert!(!only_reads("uniq \"in.txt\" \"out.txt\""));
        assert!(only_reads("uniq -c notes.txt"));
        assert!(only_reads("sort -u notes.txt"));
        assert!(only_reads("tree -a src"));
    }
}
