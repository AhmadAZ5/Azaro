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

// Eng.Awni's pick: no MCP but Supabase, ever. Teammates skip user settings, so the list is passed here
const ONLY_SUPABASE: &str = r#"{"allowedMcpServers":[{"serverName":"supabase"},{"serverUrl":"https://mcp.supabase.com/*"}]}"#;

/// A cheap model reached through Claude Code: "ollama:name" runs on this PC, "omni:name" goes through OmniRoute
pub fn gateway(model: &str) -> Option<(&str, &str)> {
    model.split_once(':').filter(|(by, id)| matches!(*by, "ollama" | "omni") && !id.is_empty())
}

/// Points one turn at the gateway. Returns the name the gateway knows the model by
fn reroute<'a>(command: &mut Command, by: &str, id: &'a str) -> &'a str {
    let from = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let (url, key) = if by == "ollama" {
        ("http://localhost:11434".to_string(), None)
    } else {
        (from("ZWAKE_OMNI_URL").unwrap_or_else(|| "http://localhost:20128".into()), from("OMNIROUTE_API_KEY"))
    };
    command
        .env("ANTHROPIC_BASE_URL", url)
        // always set, even to a dummy: without it Claude Code would send your Claude sign in to the gateway
        .env("ANTHROPIC_AUTH_TOKEN", key.unwrap_or_else(|| "none".into()))
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
        .env_remove("ANTHROPIC_CUSTOM_HEADERS")
        // its small background jobs and helpers must not ask the gateway for Claude models
        .env("ANTHROPIC_DEFAULT_HAIKU_MODEL", id)
        .env("CLAUDE_CODE_SUBAGENT_MODEL", id)
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
    id
}

/// A build's reads are asked about too (inside the folder they are not unless a rule says so), and searches skip secrets
fn guarded_settings(mcp: bool) -> String {
    let mut settings = if mcp { serde_json::from_str(ONLY_SUPABASE).unwrap_or_else(|_| json!({})) } else { json!({}) };
    settings["permissions"] = json!({
        "ask": ["Read", "Grep", "Glob", "Edit", "Write"],
        "deny": ["Read(**/.env)", "Read(**/.env.local)", "Read(**/*.pem)", "Read(**/*.key)"]
    });
    settings.to_string()
}

pub fn base() -> Command {
    command_for(false)
}

pub fn command_for(mcp: bool) -> Command {
    with_settings(mcp, mcp.then(|| ONLY_SUPABASE.to_string()))
}

/// One --settings only, a second would drop the MCP list
fn with_settings(mcp: bool, settings: Option<String>) -> Command {
    let mut command = Command::new(program());
    command
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .env_remove("CLAUDECODE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // anything printed straight to the terminal would tear the screen
        .stderr(Stdio::null());
    if let Some(settings) = settings {
        command.args(["--settings", &settings]);
    }
    if !mcp {
        command.arg("--strict-mcp-config");
    }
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

/// Which error results end the turn as failed, so another model can take over
fn turn_error(why: &str, gateway: bool) -> Option<String> {
    (gateway || crate::router::classify_failure(why, false) == crate::router::FailureKind::RateLimit).then(|| why.to_string())
}

pub fn turn(job: Job, link: &Link) -> Result<()> {
    let mut command = if job.guarded { with_settings(job.mcp, Some(guarded_settings(job.mcp))) } else { command_for(job.mcp) };
    if let Some(cwd) = &job.cwd {
        command.current_dir(cwd);
    }
    command
        .args(["--permission-mode", "manual", "--permission-prompts", "host", "--permission-prompt-tool", "stdio"])
        // no user settings: an "auto" default there would approve without asking us
        .args(["--setting-sources", "project,local"])
        // its multiple choice questions have no screen here yet, it asks in plain text instead
        .args(["--disallowedTools", "AskUserQuestion"]);
    let via = job.model.as_deref().and_then(gateway);
    if let Some(model) = &job.model {
        let model = match via {
            Some((by, id)) => reroute(&mut command, by, id),
            None => model,
        };
        command.args(["--model", model]);
    }
    let tools = if job.no_tools {
        // Level 1 weak free models receive one file's text and must never call tools
        Some("")
    } else if job.one_file {
        Some("Read,Edit,Write,Grep")
    } else {
        // a local model has little room, the full tool list alone would fill it
        via.filter(|(by, _)| *by == "ollama").map(|_| "Read,Edit,Write,Glob,Grep,Bash")
    };
    if let Some(tools) = tools {
        command.args(["--tools", tools]);
    }
    if let Some(effort) = job.effort {
        command.args(["--effort", effort]);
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
    let mut failed = None;
    for line in BufReader::new(output).lines() {
        let Ok(event) = serde_json::from_str::<Value>(&line?) else { continue };
        match event["type"].as_str().unwrap_or("") {
            "system" if event["subtype"] == "init" => link.send(Event::Session {
                id: event["session_id"].as_str().unwrap_or("").into(),
                model: event["model"].as_str().unwrap_or("unknown").into(),
            }),
            // a gateway's figures are not your Claude plan
            "rate_limit_event" if via.is_none() => link.send(Event::Limits(limits::from_claude_event(&event["rate_limit_info"]))),
            "assistant" => {
                // a helper it started has its own, shorter conversation
                if event["parent_tool_use_id"].is_null() {
                    let usage = &event["message"]["usage"];
                    let size = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"].iter().filter_map(|k| usage[*k].as_u64()).sum();
                    link.send(Event::Context(size));
                }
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
                if let Some(usage) = crate::metrics::claude_usage(&event) {
                    link.send(Event::Usage(usage));
                }
                if event["is_error"] == true {
                    failed = turn_error(event["result"].as_str().unwrap_or("no details"), via.is_some());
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
    if let Some(why) = failed {
        return Err(Error::other(why));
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

    #[test]
    fn a_gateway_model_never_gets_the_claude_sign_in() {
        assert_eq!(gateway("ollama:qwen2.5-coder:7b"), Some(("ollama", "qwen2.5-coder:7b")));
        assert!(gateway("opus").is_none() && gateway("ollama:").is_none() && gateway("other:x").is_none());
        let mut command = Command::new("x");
        assert_eq!(reroute(&mut command, "omni", "glm"), "glm");
        let env: std::collections::HashMap<_, _> = command.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.is_some())).collect();
        assert!(env["ANTHROPIC_AUTH_TOKEN"] && env["ANTHROPIC_BASE_URL"] && !env["ANTHROPIC_API_KEY"] && !env["CLAUDE_CODE_OAUTH_TOKEN"]);
    }

    #[test]
    fn a_rate_limit_fails_the_turn_even_on_claude_itself() {
        assert!(turn_error("API Error: 429 rate_limit_error", false).is_some());
        assert!(turn_error("Claude AI usage limit reached", false).is_some());
        assert!(turn_error("reached max turns", false).is_none() && turn_error("reached max turns", true).is_some());
    }

    #[test]
    fn mcp_flag_controls_strict_mcp_config() {
        let disabled: Vec<String> = command_for(false).get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let enabled: Vec<String> = command_for(true).get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(disabled.iter().any(|a| a == "--strict-mcp-config"));
        assert!(!enabled.iter().any(|a| a == "--strict-mcp-config"));
        assert!(enabled.iter().any(|a| a == ONLY_SUPABASE) && serde_json::from_str::<Value>(ONLY_SUPABASE).is_ok());
        let guarded: Value = serde_json::from_str(&guarded_settings(true)).unwrap();
        assert!(guarded["allowedMcpServers"].is_array() && guarded["permissions"]["ask"].is_array());
    }
}
