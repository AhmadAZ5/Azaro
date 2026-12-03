// Who is on the team, who is alive, which model each one uses, and what gets saved
use crate::limits::Limit;
use crate::{claude, gemini};
use serde_json::{Value, json};
use std::process::Command;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Claude,
    Gemini,
    Codex,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Claude, Kind::Gemini, Kind::Codex];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::Gemini => "gemini",
            Kind::Codex => "codex",
        }
    }

    pub fn role(self) -> &'static str {
        match self {
            Kind::Claude => "manager",
            _ => "worker",
        }
    }

    /// Eng.Awni asked for Gemini to run with no approvals at all: it edits, deletes and runs anything unasked
    pub fn skips_approvals(self) -> bool {
        self == Kind::Gemini
    }

    /// Codex can be set up, but nothing runs it yet
    pub fn wired(self) -> bool {
        self != Kind::Codex
    }

    /// (id, label) straight from each program, so a new model shows up without touching Zwake
    pub fn models(self) -> std::io::Result<Vec<(String, String)>> {
        match self {
            Kind::Claude => claude::models(),
            Kind::Gemini => gemini::models(),
            Kind::Codex => codex_models(),
        }
    }
}

fn codex_models() -> std::io::Result<Vec<(String, String)>> {
    let program = if cfg!(windows) { "codex.cmd" } else { "codex" };
    let out = Command::new(program).args(["debug", "models"]).output()?;
    let catalog: Value = serde_json::from_slice(&out.stdout)?;
    Ok(catalog["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| Some((m["slug"].as_str()?.into(), m["display_name"].as_str()?.into())))
        .collect())
}

pub struct Member {
    pub kind: Kind,
    pub alive: bool,
    /// None means the program's own default
    pub model: Option<String>,
    /// [global, private], kept apart so nothing private carries into global
    pub sessions: [Option<String>; 2],
    /// version of the rules each conversation was last told
    pub briefed: [u64; 2],
    /// how many global messages this AI has been given
    pub seen: usize,
    pub used_model: String,
    pub turns: u32,
    pub last_file: String,
    pub previous_file: String,
    pub working_since: Option<Instant>,
    pub limits: Vec<Limit>,
}

impl Member {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            alive: kind == Kind::Claude,
            model: None,
            sessions: [None, None],
            briefed: [0; 2],
            seen: 0,
            used_model: String::new(),
            turns: 0,
            last_file: "-".into(),
            previous_file: "-".into(),
            working_since: None,
            limits: Vec::new(),
        }
    }

    pub fn memory(&self) -> Value {
        json!({"global": {"session": self.sessions[0], "briefed": self.briefed[0]}, "private": {"session": self.sessions[1], "briefed": self.briefed[1]}, "seen": self.seen})
    }

    pub fn remember(&mut self, saved: &Value) {
        for (slot, name) in ["global", "private"].into_iter().enumerate() {
            self.sessions[slot] = saved[name]["session"].as_str().map(String::from);
            self.briefed[slot] = saved[name]["briefed"].as_u64().unwrap_or(0);
        }
        self.seen = saved["seen"].as_u64().unwrap_or(0) as usize;
    }

    pub fn model_label(&self) -> &str {
        self.model.as_deref().unwrap_or(if self.used_model.is_empty() { "default model" } else { &self.used_model })
    }
}

pub fn from_json(saved: &Value) -> Vec<Member> {
    Kind::ALL
        .into_iter()
        .map(|kind| {
            let mut member = Member::new(kind);
            let entry = &saved[kind.name()];
            member.alive = kind.wired() && entry["alive"].as_bool().unwrap_or(member.alive);
            member.model = entry["model"].as_str().map(String::from);
            member
        })
        .collect()
}

pub fn to_json(team: &[Member]) -> Value {
    Value::Object(team.iter().map(|m| (m.kind.name().to_string(), json!({"alive": m.alive, "model": m.model}))).collect())
}

/// Who answers a line typed in a chat. Chat 0 is global: everyone alive, or the one named with @
pub fn route<'a>(team: &[Member], chat: usize, line: &'a str) -> Result<(Vec<usize>, &'a str), String> {
    let ready = |i: usize| match &team[i] {
        m if !m.kind.wired() => Err(format!("{} is not wired yet", m.kind.name())),
        m if !m.alive => Err(format!("{} is asleep, F2 to wake", m.kind.name())),
        _ => Ok(i),
    };
    if let Some(private) = chat.checked_sub(1) {
        return Ok((vec![ready(private)?], line));
    }
    if let Some(rest) = line.strip_prefix('@') {
        let (name, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let index = team.iter().position(|m| m.kind.name().eq_ignore_ascii_case(name)).ok_or(format!("nobody is called {name}"))?;
        if text.trim().is_empty() {
            return Err(format!("write something after @{name}"));
        }
        return Ok((vec![ready(index)?], text.trim()));
    }
    let alive: Vec<usize> = (0..team.len()).filter(|&i| team[i].alive).collect();
    if alive.is_empty() {
        return Err("everyone is asleep, F2 to wake".into());
    }
    Ok((alive, line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_codex_stays_dead() {
        let mut team = from_json(&Value::Null);
        assert!(team[0].alive && !team[1].alive);
        team[1].alive = true;
        team[1].model = Some("m".into());
        let mut saved = to_json(&team);
        saved["codex"]["alive"] = json!(true);
        let back = from_json(&saved);
        assert!(back[1].alive && back[1].model.as_deref() == Some("m") && !back[2].alive);
    }

    #[test]
    fn global_reaches_everyone_alive_and_private_only_its_owner() {
        let mut team = from_json(&Value::Null);
        assert_eq!(route(&team, 0, "hi"), Ok((vec![0], "hi")));
        assert!(route(&team, 0, "@gemini hi").is_err() && route(&team, 0, "@bob hi").is_err() && route(&team, 2, "hi").is_err());
        team[1].alive = true;
        assert_eq!(route(&team, 0, "hi"), Ok((vec![0, 1], "hi")));
        assert_eq!(route(&team, 0, "@Gemini  hi there"), Ok((vec![1], "hi there")));
        assert!(route(&team, 0, "@gemini").is_err() && route(&team, 3, "hi").is_err());
        assert_eq!(route(&team, 1, "@gemini is slow"), Ok((vec![0], "@gemini is slow")));
        team[0].alive = false;
        team[1].alive = false;
        assert!(route(&team, 0, "hi").is_err());
    }
}
