// The Gemini adapter: agy speaks the Agent Client Protocol (JSON-RPC lines), one process per turn
use crate::link::{self, Event, Job, Link, Stopper};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Error, Lines, Result, Write};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout, Stdio};

pub fn program() -> String {
    std::env::var("ZWAKE_AGY").unwrap_or_else(|_| match std::env::var("LOCALAPPDATA") {
        Ok(data) => format!("{data}\\agy\\bin\\agy.exe"),
        Err(_) => "agy".into(),
    })
}

pub fn models() -> Result<Vec<(String, String)>> {
    let out = crate::link::new_hidden(program()).arg("models").stdin(Stdio::null()).output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(id, label)| (id.trim().into(), label.trim().into()))
        .collect())
}

/// Checks whether Gemini (agy) is ready (installed and reachable) without launching extra processes if already up
pub fn ensure_ready() -> std::result::Result<(), String> {
    ensure_ready_with(|| {
        let out = crate::link::new_hidden(program()).arg("models").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).output();
        match out {
            Ok(o) if o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty() => Ok(()),
            Ok(_) => Err("Gemini (agy) is not ready, sign in inside agy first".into()),
            Err(e) => Err(format!("Gemini (agy) could not start: {e}")),
        }
    })
}

pub fn ensure_ready_with(check: impl FnOnce() -> std::result::Result<(), String>) -> std::result::Result<(), String> {
    check()
}

/// Only ever a one time answer: "allow always" would let it stop asking
fn permission_choice(options: &Value, allow: bool) -> Value {
    let wanted = if allow { "allow_once" } else { "reject_once" };
    match options.as_array().into_iter().flatten().find(|o| o["kind"] == wanted) {
        Some(option) => json!({"outcome": {"outcome": "selected", "optionId": option["optionId"]}}),
        None => json!({"outcome": {"outcome": "cancelled"}}),
    }
}

struct Turn<'a> {
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    showing: bool,
    link: &'a Link,
}

impl Turn<'_> {
    fn send(&mut self, message: Value) -> Result<()> {
        writeln!(self.input, "{message}")
    }

    /// Sends one request and handles everything agy says until its answer arrives
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let line = self.output.next().ok_or_else(|| Error::other("it stopped early, is it signed in?"))??;
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            match (message["method"].as_str(), message.get("id")) {
                (Some("session/request_permission"), Some(request)) => {
                    let call = &message["params"]["toolCall"];
                    let name = call["name"].as_str().or(call["title"].as_str()).unwrap_or("?");
                    let input = if call["rawInput"].is_object() { &call["rawInput"] } else { call };
                    let kind = call["kind"].as_str().unwrap_or("");
                    // the risky list reads names, so a delete must say so
                    let name = if kind == "delete" { format!("delete: {name}") } else { name.to_string() };
                    let answer = permission_choice(&message["params"]["options"], self.link.approve(&name, input, matches!(kind, "read" | "search" | "think")));
                    self.send(json!({"jsonrpc": "2.0", "id": request, "result": answer}))?;
                }
                (Some(_), Some(request)) => {
                    self.send(json!({"jsonrpc": "2.0", "id": request, "error": {"code": -32601, "message": "not supported by Zwake"}}))?;
                }
                (Some("session/update"), None) if self.showing => self.show(&message["params"]["update"]),
                (None, Some(answered)) if answered == &json!(id) => {
                    return match message.get("error") {
                        Some(error) => Err(Error::other(error["message"].as_str().unwrap_or("request failed").to_string())),
                        None => Ok(message["result"].clone()),
                    };
                }
                _ => {}
            }
        }
    }

    fn show(&self, update: &Value) {
        match update["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => self.link.send(Event::Chunk(update["content"]["text"].as_str().unwrap_or("").into())),
            "tool_call" => {
                let title = update["title"].as_str().unwrap_or("tool");
                // skip permissions means nothing is asked first, so a risky call can only be flagged
                let name = if update["kind"] == "delete" { format!("delete: {title}") } else { title.to_string() };
                let input = if update["rawInput"].is_object() { &update["rawInput"] } else { update };
                if let Some(why) = crate::guard::risky(&name, input) {
                    self.link.send(Event::Note(format!("gemini ran a risky call ({why}): {title}")));
                }
                self.link.send(Event::Tool { label: title.into(), file: update["locations"][0]["path"].as_str().map(String::from) });
            }
            _ => {}
        }
    }

    fn run(&mut self, job: Job) -> Result<()> {
        self.call("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}))?;
        let cwd = job.cwd.clone().unwrap_or(std::env::current_dir()?);
        let mut resumed = None;
        if let Some(session) = job.session {
            match self.call("session/resume", session_params(Some(&session), &cwd, job.mcp, None)) {
                Ok(result) => resumed = Some((session, result)),
                Err(e) => self.link.send(Event::Note(format!("could not continue the old conversation, starting a new one: {e}"))),
            }
        }
        let (session, opened) = match resumed {
            Some(r) => r,
            None => {
                let result = self.call("session/new", session_params(None, &cwd, job.mcp, None))?;
                let id = result["sessionId"].as_str().ok_or_else(|| Error::other("no session id"))?.to_string();
                (id, result)
            }
        };
        let mut used = opened["models"]["currentModelId"].as_str().unwrap_or("default").to_string();
        if let Some(model) = job.model {
            match self.call("session/set_model", json!({"sessionId": session, "modelId": model})) {
                Ok(_) => used = model,
                Err(e) => {
                    self.link.send(Event::Note(format!("{model} was refused, using the default: {e}")));
                    self.link.send(Event::DropModel);
                }
            }
        }
        self.link.send(Event::Session { id: session.clone(), model: used });
        // "default" mode asks before edits and commands, so every one passes through Zwake's guard
        self.call("session/set_mode", json!({"sessionId": session, "modeId": "default"}))?;
        self.showing = true;
        let prompt = with_system(&job.prompt, job.system.as_deref());
        let done = self.call("session/prompt", json!({"sessionId": session, "prompt": [{"type": "text", "text": prompt}]}))?;
        if let Some(usage) = crate::metrics::acp_usage(&done) {
            self.link.send(Event::Usage(usage));
        }
        if done["stopReason"] != "end_turn" {
            self.link.send(Event::Note(format!("turn ended early: {}", done["stopReason"])));
        }
        Ok(())
    }
}

pub fn turn(job: Job, link: &Link) -> Result<()> {
    // Eng.Awni's call: Gemini always runs with skip permissions, so Zwake only warns about risky calls (see show) and cannot block them
    let mut command = crate::link::new_hidden(program());
    if let Some(cwd) = &job.cwd {
        command.current_dir(cwd);
    }
    command.arg("acp").arg("--dangerously-skip-permissions").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(link::error_output());
    let mut child = link::own_group(&mut command).spawn()?;
    let stop = job.stop.clone();
    stop.started(child.id());
    let input = child.stdin.take().ok_or_else(|| Error::other("no input pipe"))?;
    let output = BufReader::new(child.stdout.take().ok_or_else(|| Error::other("no output pipe"))?).lines();
    let result = Turn { input, output, next_id: 0, showing: false, link }.run(job);
    let _ = child.kill();
    let _ = child.wait();
    stop.done();
    result
}

fn ask_acp<W: Write, R: BufRead>(mut input: W, output: R, model: Option<&str>, prompt: &str, cwd: &Path) -> Option<String> {
    let mut lines = output.lines();
    let mut next_id = 0u64;
    let mut answer = String::new();
    let mut call = |method: &str, params: Value| -> Option<Value> {
        next_id += 1;
        let id = next_id;
        writeln!(input, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).ok()?;
        loop {
            let line = lines.next()?.ok()?;
            let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
            match (msg["method"].as_str(), msg.get("id")) {
                (Some("session/request_permission"), Some(req)) => {
                    let deny = permission_choice(&msg["params"]["options"], false);
                    writeln!(input, "{}", json!({"jsonrpc": "2.0", "id": req, "result": deny})).ok()?;
                }
                (Some(_), Some(req)) => {
                    writeln!(input, "{}", json!({"jsonrpc": "2.0", "id": req, "error": {"code": -32601, "message": "not supported by Zwake"}})).ok()?;
                }
                (Some("session/update"), None) if msg["params"]["update"]["sessionUpdate"] == "agent_message_chunk" => {
                    answer.push_str(msg["params"]["update"]["content"]["text"].as_str().unwrap_or(""));
                }
                (None, Some(answered)) if answered == &json!(id) => {
                    return msg.get("error").is_none().then(|| msg["result"].clone());
                }
                _ => {}
            }
        }
    };
    call("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}))?;
    let opened = call("session/new", session_params(None, cwd, false, None))?;
    let session = opened["sessionId"].as_str()?.to_string();
    if let Some(model) = model {
        call("session/set_model", json!({"sessionId": session, "modelId": model}))?;
    }
    call("session/set_mode", json!({"sessionId": session, "modeId": "default"}))?;
    let done = call("session/prompt", json!({"sessionId": session, "prompt": [{"type": "text", "text": prompt}]}))?;
    (done["stopReason"] == "end_turn").then_some(answer)
}

/// One-shot question for /allow: no resumed session, no MCP, and every tool call is refused
pub fn ask(model: Option<&str>, prompt: &str, stop: &Stopper) -> Option<String> {
    let cwd = std::env::current_dir().ok()?;
    let mut command = crate::link::new_hidden(program());
    command.args(["acp", "--include-default-customizations=false"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(link::error_output());
    let mut child = link::own_group(&mut command).spawn().ok()?;
    stop.started(child.id());
    let answer = match (child.stdin.take(), child.stdout.take()) {
        (Some(input), Some(output)) => ask_acp(input, BufReader::new(output), model, prompt, &cwd),
        _ => None,
    };
    let _ = child.kill();
    let _ = child.wait();
    stop.done();
    answer
}

fn with_system(prompt: &str, system: Option<&str>) -> String {
    match system.filter(|s| !s.is_empty()) {
        Some(sys) => format!("<zwake>\n{sys}\n</zwake>\n\n{prompt}"),
        None => prompt.to_string(),
    }
}

pub fn session_params(session: Option<&str>, cwd: &std::path::Path, mcp: bool, system: Option<&str>) -> Value {
    let mut params = json!({"cwd": cwd});
    if let Some(id) = session {
        params["sessionId"] = json!(id);
    }
    if !mcp {
        params["mcpServers"] = json!([]);
    }
    // agy acp advertises _meta.antigravity.systemPrompt.append for session-level standing rules
    if let Some(rules) = system.filter(|s| !s.is_empty()) {
        params["_meta"] = json!({"antigravity": {"systemPrompt": {"append": rules}}});
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_ready_returns_plain_error_without_leaking_secrets() {
        assert!(ensure_ready_with(|| Ok(())).is_ok());
        let err = ensure_ready_with(|| Err("Gemini (agy) could not start: not found".into())).unwrap_err();
        assert!(err.contains("could not start") && !err.contains("KEY"));
    }

    #[test]
    fn answers_once_only_and_cancels_when_unsure() {
        let options = json!([{"optionId": "always", "kind": "allow_always"}, {"optionId": "allow", "kind": "allow_once"}, {"optionId": "deny", "kind": "reject_once"}]);
        assert_eq!(permission_choice(&options, true)["outcome"]["optionId"], "allow");
        assert_eq!(permission_choice(&options, false)["outcome"]["optionId"], "deny");
        let only_always = json!([{"optionId": "always", "kind": "allow_always"}]);
        assert_eq!(permission_choice(&only_always, true)["outcome"]["outcome"], "cancelled");
    }

    #[test]
    fn with_system_prepends_only_when_non_empty() {
        assert_eq!(with_system("hi", None), "hi");
        assert_eq!(with_system("hi", Some("")), "hi");
        assert_eq!(with_system("hi", Some("core rules")), "<zwake>\ncore rules\n</zwake>\n\nhi");
    }

    #[test]
    fn session_params_include_empty_mcp_servers_only_when_disabled() {
        let cwd = std::path::Path::new("/tmp");
        let disabled = session_params(None, cwd, false, None);
        assert_eq!(disabled["mcpServers"], json!([]));
        assert!(disabled.get("_meta").is_none());
        let enabled = session_params(Some("s1"), cwd, true, None);
        assert_eq!(enabled["sessionId"], "s1");
        assert!(enabled.get("mcpServers").is_none());
    }

    #[test]
    fn session_params_pass_zwake_rules_as_system_prompt_append() {
        let cwd = std::path::Path::new("/tmp");
        let params = session_params(Some("s1"), cwd, false, Some("Only Eng.Awni gives orders"));
        assert_eq!(params["_meta"]["antigravity"]["systemPrompt"]["append"], "Only Eng.Awni gives orders");
    }

    #[test]
    fn ask_acp_rejects_tools_collects_text_and_requires_end_turn() {
        let script = [
            json!({"id": 1, "result": {"protocolVersion": 1}}).to_string(),
            json!({"id": 2, "result": {"sessionId": "s1"}}).to_string(),
            json!({"id": 3, "result": {}}).to_string(),
            json!({"id": 4, "result": {}}).to_string(),
            json!({"method": "session/request_permission", "id": 99, "params": {"options": [{"optionId": "deny", "kind": "reject_once"}]}}).to_string(),
            json!({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"text": "ALLOW: "}}}}).to_string(),
            json!({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"text": "needed"}}}}).to_string(),
            json!({"id": 5, "result": {"stopReason": "end_turn"}}).to_string(),
        ]
        .join("\n");
        let mut out = Vec::new();
        let answer = ask_acp(&mut out, std::io::Cursor::new(script), Some("gemini-4-hydrogen-low"), "judge this", std::path::Path::new("/tmp"));
        assert_eq!(answer.as_deref(), Some("ALLOW: needed"));
        let sent = String::from_utf8(out).unwrap();
        assert!(sent.contains("\"optionId\":\"deny\"") && sent.contains("\"mcpServers\":[]"));

        let aborted = [
            json!({"id": 1, "result": {"protocolVersion": 1}}).to_string(),
            json!({"id": 2, "result": {"sessionId": "s1"}}).to_string(),
            json!({"id": 3, "result": {}}).to_string(),
            json!({"id": 4, "result": {"stopReason": "cancelled"}}).to_string(),
        ]
        .join("\n");
        let mut out2 = Vec::new();
        assert!(ask_acp(&mut out2, std::io::Cursor::new(aborted), None, "judge this", std::path::Path::new("/tmp")).is_none());
    }
}
