// The Claude Code adapter: one process per turn, closed afterwards so an idle AI costs no RAM
use crate::limits;
use crate::link::{self, Event, Job, Link};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Error, Result, Write};
use std::process::{Command, Stdio};

pub fn program() -> String {
    std::env::var("ZWAKE_CLAUDE").unwrap_or_else(|_| match std::env::var("APPDATA") {
        Ok(data) => format!("{data}\\npm\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe"),
        Err(_) => "claude".into(),
    })
}

pub fn base() -> Command {
    let mut command = Command::new(program());
    command
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--strict-mcp-config"])
        .env_remove("CLAUDECODE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // anything printed straight to the terminal would tear the screen
        .stderr(Stdio::null());
    command
}

/// Claude has no command that lists models, but it reports them in its startup answer, before any message is sent
pub fn models() -> Result<Vec<(String, String)>> {
    let mut child = base().args(["--setting-sources", "", "--no-session-persistence"]).spawn()?;
    let mut input = child.stdin.take().ok_or_else(|| Error::other("no input pipe"))?;
    let output = child.stdout.take().ok_or_else(|| Error::other("no output pipe"))?;
    writeln!(input, "{}", json!({"type": "control_request", "request_id": "models", "request": {"subtype": "initialize"}}))?;
    let mut found = Vec::new();
    for line in BufReader::new(output).lines() {
        let Ok(event) = serde_json::from_str::<Value>(&line?) else { continue };
        if event["type"] == "control_response" {
            for model in event["response"]["response"]["models"].as_array().into_iter().flatten() {
                if let (Some(id), Some(label)) = (model["value"].as_str(), model["displayName"].as_str()) {
                    // the team screen already offers the default
                    if id != "default" {
                        found.push((id.to_string(), label.to_string()));
                    }
                }
            }
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(found)
}

fn reply(request_id: &Value, response: Value) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": request_id, "response": response}})
}

fn permission_reply(event: &Value, allow: bool) -> Value {
    let decision = if allow {
        json!({"behavior": "allow", "updatedInput": event["request"]["input"]})
    } else {
        json!({"behavior": "deny", "message": "Eng.Awni said no"})
    };
    reply(&event["request_id"], decision)
}

pub fn turn(job: Job, link: &Link) -> Result<()> {
    let mut command = base();
    command
        .args(["--permission-mode", "manual", "--permission-prompts", "host", "--permission-prompt-tool", "stdio"])
        // no user settings: an "auto" default there would approve without asking us
        .args(["--setting-sources", "project,local"])
        // its multiple choice questions have no screen here yet, it asks in plain text instead
        .args(["--disallowedTools", "AskUserQuestion"]);
    if let Some(model) = &job.model {
        command.args(["--model", model]);
    }
    if let Some(session) = &job.session {
        command.args(["--resume", session]);
    }
    let mut child = link::own_group(&mut command).stderr(link::error_output()).spawn()?;
    job.stop.started(child.id());
    let mut to_claude = child.stdin.take().ok_or_else(|| Error::other("no input pipe"))?;
    let output = child.stdout.take().ok_or_else(|| Error::other("no output pipe"))?;
    writeln!(to_claude, "{}", json!({"type": "user", "message": {"role": "user", "content": job.prompt}}))?;

    let mut finished = false;
    for line in BufReader::new(output).lines() {
        let Ok(event) = serde_json::from_str::<Value>(&line?) else { continue };
        match event["type"].as_str().unwrap_or("") {
            "system" if event["subtype"] == "init" => link.send(Event::Session {
                id: event["session_id"].as_str().unwrap_or("").into(),
                model: event["model"].as_str().unwrap_or("unknown").into(),
            }),
            "rate_limit_event" => link.send(Event::Limits(limits::from_claude_event(&event["rate_limit_info"]))),
            "assistant" => {
                for part in event["message"]["content"].as_array().into_iter().flatten() {
                    match part["type"].as_str().unwrap_or("") {
                        "text" => link.send(Event::Say(part["text"].as_str().unwrap_or("").into())),
                        "tool_use" => {
                            let input = &part["input"];
                            let target = ["file_path", "command", "pattern", "url"].iter().find_map(|k| input[*k].as_str()).unwrap_or("");
                            link.send(Event::Tool {
                                label: format!("{} {target}", part["name"].as_str().unwrap_or("?")),
                                file: input["file_path"].as_str().map(String::from),
                            });
                        }
                        _ => {}
                    }
                }
            }
            "control_request" if event["request"]["subtype"] == "can_use_tool" => {
                let allow = link.approve(event["request"]["tool_name"].as_str().unwrap_or("?"), &event["request"]["input"], false);
                writeln!(to_claude, "{}", permission_reply(&event, allow))?;
            }
            // an unanswered request would hang the turn forever
            "control_request" => writeln!(
                to_claude,
                "{}",
                json!({"type": "control_response", "response": {"subtype": "error", "request_id": event["request_id"], "error": "not supported by Zwake"}})
            )?,
            "result" => {
                finished = true;
                if event["is_error"] == true {
                    link.send(Event::Note(format!("turn ended with an error: {}", event["result"].as_str().unwrap_or("no details"))));
                }
                break; // streaming input keeps claude alive until its input closes
            }
            _ => {}
        }
    }
    drop(to_claude);
    let status = child.wait()?;
    job.stop.done();
    if !finished {
        return Err(Error::other(format!("it stopped early ({status}), is it signed in?")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_answers_the_same_request_with_the_same_input() {
        let event = json!({"request_id": "7", "request": {"input": {"file_path": "a"}}});
        let allow = permission_reply(&event, true);
        assert_eq!(allow["response"]["request_id"], "7");
        assert_eq!(allow["response"]["response"]["updatedInput"]["file_path"], "a");
        assert_eq!(permission_reply(&event, false)["response"]["response"]["behavior"], "deny");
    }
}
