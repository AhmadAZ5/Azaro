// /omni: starts, stops and checks Eng.Awni's own OmniRoute. Zwake only runs its commands, it never reads its keys
use serde_json::Value;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PORT: u16 = 20128;

fn up() -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], PORT)), Duration::from_millis(300)).is_ok()
}

fn run(args: &[&str]) -> std::io::Result<bool> {
    // pnpm and npm install a .cmd on Windows, which only cmd can run
    let mut command = Command::new(if cfg!(windows) { "cmd" } else { "omniroute" });
    if cfg!(windows) {
        command.args(["/D", "/C", "omniroute"]);
    }
    // nothing piped: the server it leaves behind would hold a pipe open forever
    Ok(command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?.success())
}

/// Runs install-apps.ps1, found beside the app folders this exe sits in
pub fn shortcuts(remove: bool) -> String {
    let script = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.parent()?.join("install-apps.ps1"))).filter(|s| s.exists());
    let Some(script) = script else { return "install-apps.ps1 is not beside the app folders, /apps needs Zwake to run from its own dist folder".into() };
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(script).stdin(Stdio::null()).stderr(Stdio::piped());
    if remove {
        command.arg("-Remove");
    }
    match command.output() {
        Ok(out) if out.status.success() => {
            let said = String::from_utf8_lossy(&out.stdout);
            let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
            format!("{}. Give Windows search a few seconds to find them", lines.join(", "))
        }
        Ok(out) => format!("shortcuts failed: {}", String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("no details")),
        Err(e) => format!("could not run powershell: {e}"),
    }
}

/// Waits until the server answers or goes quiet, so call it off the screen's thread
fn wait(wanted: bool) -> bool {
    let started = Instant::now();
    while up() != wanted && started.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(500));
    }
    up() == wanted
}

/// None: only look. Returns the line to show him
pub fn switch(on: Option<bool>) -> String {
    let state = |up: bool| if up { format!("OmniRoute is on, http://localhost:{PORT}") } else { "OmniRoute is off, /omni on starts it".into() };
    match on {
        None => state(up()),
        Some(wanted) if wanted == up() => state(wanted),
        Some(true) => match run(&["serve", "--daemon", "--no-open"]) {
            Ok(true) if wait(true) => state(true),
            _ => "OmniRoute did not start, run omniroute serve in a terminal to see why".into(),
        },
        Some(false) => match run(&["stop"]) {
            Ok(true) if wait(false) => state(false),
            _ => "OmniRoute did not stop, run omniroute stop in a terminal to see why".into(),
        },
    }
}

/// What `curl` gets from the url. The key goes in through stdin, a command line shows to every program on the PC
fn fetch(url: &str, key: Option<&str>, secs: &str) -> Result<Value, String> {
    let mut child = Command::new("curl")
        .args(["-s", "--connect-timeout", "1", "-m", secs, "--config", "-", url])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not run curl: {e}"))?;
    if let Some(mut input) = child.stdin.take() {
        if let Some(key) = key.filter(|k| !k.contains(['"', '\n', '\r'])) {
            let _ = writeln!(input, "header = \"Authorization: Bearer {key}\"");
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    serde_json::from_slice(&out.stdout).map_err(|_| "nothing came back, is it running?".to_string())
}

/// Metadata for routing and context-size gating, without spending tokens
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelMeta {
    pub id: String,
    pub label: String,
    pub free: bool,
    pub tool_calling: bool,
    pub context_tokens: Option<u64>,
}

fn size(tokens: u64) -> String {
    if tokens >= 1_000_000 { format!("{}M", tokens / 1_000_000) } else { format!("{}k", tokens / 1000) }
}

/// Text models from OmniRoute with their tool capability and context window; free ones first
fn omni_catalog(answer: &Value) -> Vec<ModelMeta> {
    let mut found: Vec<(bool, bool, String, String, Option<u64>)> = answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["type"].as_str().is_none_or(|t| t == "chat"))
        .filter(|m| m["output_modalities"].as_array().is_none_or(|o| o.iter().any(|x| x == "text")))
        .filter_map(|m| {
            let free = m["free"] == true;
            let tool_calling = m["capabilities"]["tool_calling"] == true;
            let ctx = m["context_length"].as_u64().filter(|&w| w > 0);
            let window = ctx.map_or(String::new(), |w| format!("   {} context", size(w)));
            Some((free, tool_calling, m["id"].as_str()?.to_string(), format!("OmniRoute{}{window}", if free { "   free" } else { "" }), ctx))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.2.cmp(&b.2)));
    found
        .into_iter()
        .map(|(free, tool_calling, id, label, context_tokens)| ModelMeta {
            id: format!("omni:{id}"),
            label,
            free,
            tool_calling,
            context_tokens,
        })
        .collect()
}

/// Text models that can call tools, the ones that can work on files. Free ones first, they cost the least
fn omni_list(answer: &Value) -> Vec<(String, String)> {
    omni_catalog(answer).into_iter().filter(|m| m.tool_calling).map(|m| (m.id, m.label)).collect()
}

fn ollama_catalog(answer: &Value) -> Vec<ModelMeta> {
    answer["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let gigabytes = m["size"].as_f64().unwrap_or(0.0) / 1e9;
            // Ollama /api/tags does not report runtime context length; unknown memory is treated as small by the router
            let ctx = m["context_length"].as_u64().filter(|&w| w > 0);
            Some(ModelMeta {
                id: format!("ollama:{}", m["name"].as_str()?),
                label: format!("Ollama   on this PC   {gigabytes:.1} GB"),
                free: true,
                tool_calling: true,
                context_tokens: ctx,
            })
        })
        .collect()
}

fn ollama_list(answer: &Value) -> Vec<(String, String)> {
    ollama_catalog(answer).into_iter().map(|m| (m.id, m.label)).collect()
}

/// Everything the gateway offers right now with metadata for routing
pub fn catalog(by: &str) -> Result<Vec<ModelMeta>, String> {
    if by == "ollama" {
        return fetch("http://localhost:11434/api/tags", None, "3").map(|a| ollama_catalog(&a));
    }
    let key = std::env::var("OMNIROUTE_API_KEY").ok().filter(|k| !k.is_empty());
    let answer = fetch(&format!("http://localhost:{PORT}/v1/models"), key.as_deref(), "3").map_err(|e| format!("{e} /omni on starts OmniRoute"))?;
    if answer["data"].is_null() {
        return Err("OmniRoute refused the key, set OMNIROUTE_API_KEY".into());
    }
    Ok(omni_catalog(&answer))
}

/// Everything the gateway offers right now, "omni" or "ollama"
pub fn models(by: &str) -> Result<Vec<(String, String)>, String> {
    if by == "ollama" {
        return fetch("http://localhost:11434/api/tags", None, "20").map(|a| ollama_list(&a));
    }
    let key = std::env::var("OMNIROUTE_API_KEY").ok().filter(|k| !k.is_empty());
    let answer = fetch(&format!("http://localhost:{PORT}/v1/models"), key.as_deref(), "20").map_err(|e| format!("{e} /omni on starts OmniRoute"))?;
    if answer["data"].is_null() {
        return Err("OmniRoute refused the key, set OMNIROUTE_API_KEY".into());
    }
    Ok(omni_list(&answer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_text_models_that_use_tools_are_listed_free_first() {
        let answer = json!({"data": [
            {"id": "b/paid", "type": "chat", "capabilities": {"tool_calling": true}, "context_length": 200000},
            {"id": "a/free", "free": true, "capabilities": {"tool_calling": true}, "context_length": 1050000},
            {"id": "c/talk-only", "type": "chat", "capabilities": {"tool_calling": false}},
            {"id": "d/video", "type": "video", "capabilities": {"tool_calling": true}},
            {"id": "e/draws", "capabilities": {"tool_calling": true}, "output_modalities": ["image"]}
        ]});
        let list = omni_list(&answer);
        assert_eq!(list.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["omni:a/free", "omni:b/paid"]);
        assert_eq!(list[0].1, "OmniRoute   free   1M context");
        let catalog = omni_catalog(&answer);
        assert!(catalog.iter().any(|m| m.id == "omni:c/talk-only" && !m.tool_calling));
        let local = ollama_list(&json!({"models": [{"name": "gemma4:e4b", "size": 9.6e9}]}));
        assert_eq!(local, [("ollama:gemma4:e4b".to_string(), "Ollama   on this PC   9.6 GB".to_string())]);
    }

    /// Needs OmniRoute and Ollama running, and OMNIROUTE_API_KEY
    #[test]
    #[ignore]
    fn live_lists() {
        for by in ["omni", "ollama"] {
            let list = models(by).unwrap();
            println!("{by}: {} models, first {:?}", list.len(), list.first());
            assert!(!list.is_empty());
        }
    }
}
