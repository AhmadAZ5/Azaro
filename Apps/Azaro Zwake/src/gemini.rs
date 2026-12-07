// The Gemini adapter: agy speaks the Agent Client Protocol (JSON-RPC lines), one process per turn
use crate::link::{self, Event, Job, Link};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Error, Lines, Result, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

pub fn program() -> String {
    std::env::var("ZWAKE_AGY").unwrap_or_else(|_| match std::env::var("LOCALAPPDATA") {
        Ok(data) => format!("{data}\\agy\\bin\\agy.exe"),
        Err(_) => "agy".into(),
    })
}

pub fn models() -> Result<Vec<(String, String)>> {
    let out = Command::new(program()).arg("models").stdin(Stdio::null()).output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(id, label)| (id.trim().into(), label.trim().into()))
        .collect())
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
            "tool_call" => self.link.send(Event::Tool {
                label: update["title"].as_str().unwrap_or("tool").into(),
                file: update["locations"][0]["path"].as_str().map(String::from),
            }),
            _ => {}
        }
    }

    fn run(&mut self, job: Job) -> Result<()> {
        self.call("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}))?;
        let cwd = job.cwd.clone().unwrap_or(std::env::current_dir()?);
        let mut resumed = None;
        if let Some(session) = job.session {
            match self.call("session/resume", session_params(Some(&session), &cwd, job.mcp)) {
                Ok(result) => resumed = Some((session, result)),
                Err(e) => self.link.send(Event::Note(format!("could not continue the old conversation, starting a new one: {e}"))),
            }
        }
        let (session, opened) = match resumed {
            Some(r) => r,
            None => {
                let result = self.call("session/new", session_params(None, &cwd, job.mcp))?;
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
        let done = self.call("session/prompt", json!({"sessionId": session, "prompt": [{"type": "text", "text": job.prompt}]}))?;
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
    // no --dangerously-skip-permissions: then agy would never ask, and risky commands could not be stopped
    let mut command = Command::new(program());
    if let Some(cwd) = &job.cwd {
        command.current_dir(cwd);
    }
    command.arg("acp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(link::error_output());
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

fn session_params(session: Option<&str>, cwd: &std::path::Path, mcp: bool) -> Value {
    let mut params = json!({"cwd": cwd});
    if let Some(id) = session {
        params["sessionId"] = json!(id);
    }
    if !mcp {
        params["mcpServers"] = json!([]);
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_once_only_and_cancels_when_unsure() {
        let options = json!([{"optionId": "always", "kind": "allow_always"}, {"optionId": "allow", "kind": "allow_once"}, {"optionId": "deny", "kind": "reject_once"}]);
        assert_eq!(permission_choice(&options, true)["outcome"]["optionId"], "allow");
        assert_eq!(permission_choice(&options, false)["outcome"]["optionId"], "deny");
        let only_always = json!([{"optionId": "always", "kind": "allow_always"}]);
        assert_eq!(permission_choice(&only_always, true)["outcome"]["outcome"], "cancelled");
    }

    #[test]
    fn session_params_include_empty_mcp_servers_only_when_disabled() {
        let cwd = std::path::Path::new("/tmp");
        let disabled = session_params(None, cwd, false);
        assert_eq!(disabled["mcpServers"], json!([]));
        let enabled = session_params(Some("s1"), cwd, true);
        assert_eq!(enabled["sessionId"], "s1");
        assert!(enabled.get("mcpServers").is_none());
    }
}
