// Who is on the team, who is alive, which model each one uses, and what gets saved
use crate::limits::Limit;
use crate::{claude, gemini};
use crate::group;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// The program a teammate runs on. Any number of teammates can share one
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Claude,
    Gemini,
    Codex,
}

/// The agent behind /doctor: it has a tab, but it is not part of the team
pub const DOCTOR: &str = "doctor";

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Claude, Kind::Gemini, Kind::Codex];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::Gemini => "gemini",
            Kind::Codex => "codex",
        }
    }

    /// The program that runs this model, no model means Claude
    pub fn of_model(model: &str) -> Kind {
        if model.starts_with("gemini") {
            Kind::Gemini
        } else if model.starts_with("gpt") || model.starts_with("codex") {
            Kind::Codex
        } else {
            Kind::Claude
        }
    }

    /// Eng.Awni asked for Gemini to never bother him: Zwake says yes for him, except to what guard.rs calls risky
    pub fn trusted(self) -> bool {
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
    let out = crate::link::new_hidden(program).args(["debug", "models"]).output()?;
    let catalog: Value = serde_json::from_slice(&out.stdout)?;
    Ok(catalog["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| Some((m["slug"].as_str()?.into(), m["display_name"].as_str()?.into())))
        .collect())
}

/// "claude", "gemini" or "default" name no model, the program rejects them: they mean its own default
pub fn real_model(model: &str) -> Option<&str> {
    (model != "default" && !Kind::ALL.iter().any(|k| k.name() == model)).then_some(model)
}

/// How a name reads in a chat, "claude" is "Claude"
pub fn display(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| first.to_ascii_uppercase().to_string() + letters.as_str())
}

/// A name becomes a folder inside .zwake, and settings.json can come from anyone, so only plain ones pass
pub fn valid_name(name: &str) -> bool {
    const TAKEN: [&str; 10] = ["global", "skills", DOCTOR, "eng", "zwake", "all", "con", "prn", "aux", "nul"];
    let windows_device = name.len() == 4 && (name.starts_with("com") || name.starts_with("lpt")) && name.ends_with(|c: char| c.is_ascii_digit());
    (1..=16).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !TAKEN.contains(&name)
        && !windows_device
}

/// What an AI remembers of one chat, kept apart so nothing private carries into global or a group
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Talk {
    pub session: Option<String>,
    /// who was on the team when it was last told
    pub roster: u64,
    /// version of the rules this conversation was last told
    pub briefed: u64,
    /// how many messages of the chat it has been given
    pub seen: usize,
    /// what /compact kept, handed over until a turn has taken it in
    pub summary: Option<String>,
    /// told once that it is getting long
    pub nudged: bool,
}

pub struct Member {
    pub name: String,
    pub kind: Kind,
    pub alive: bool,
    pub muted: bool,
    pub banned: bool,
    /// on the team the last time anyone was, /resume brings these
    pub last: bool,
    /// Eng.Awni's right hand, only one at a time
    pub promoted: bool,
    /// None means the program's own default
    pub model: Option<String>,
    /// "global", "private" or "group:<name>"
    pub talks: BTreeMap<String, Talk>,
    pub used_model: String,
    pub turns: u32,
    pub last_file: String,
    pub previous_file: String,
    pub working_since: Option<Instant>,
    pub limits: Vec<Limit>,
    /// (needs you, chat it happened in), until you look
    pub ring: Option<(bool, usize)>,
}

impl Member {
    pub fn new(name: &str, kind: Kind) -> Self {
        Self {
            name: name.into(),
            kind,
            alive: false,
            muted: false,
            banned: false,
            last: true,
            promoted: false,
            model: None,
            talks: BTreeMap::new(),
            used_model: String::new(),
            turns: 0,
            last_file: "-".into(),
            previous_file: "-".into(),
            working_since: None,
            limits: Vec::new(),
            ring: None,
        }
    }

    /// Runs on your Claude plan, not on a gateway model that only borrows Claude Code
    pub fn paid(&self) -> bool {
        self.kind == Kind::Claude && self.model.as_deref().and_then(claude::gateway).is_none()
    }

    /// Switching programs or between Claude and a gateway starts each conversation over
    pub fn set_program(&mut self, kind: Kind, model: Option<String>) -> bool {
        let via = |m: &Option<String>| m.as_deref().and_then(claude::gateway).map(|(by, _)| by.to_string());
        let reset = self.kind != kind || via(&self.model) != via(&model);
        if reset {
            self.talks.values_mut().for_each(|talk| {
                (talk.session, talk.briefed, talk.roster, talk.nudged) = (None, 0, 0, false);
            });
            self.limits.clear();
        }
        self.kind = kind;
        self.model = model;
        self.used_model.clear();
        reset
    }

    pub fn set_model(&mut self, model: Option<String>) {
        self.set_program(self.kind, model);
    }

    pub fn is_doctor(&self) -> bool {
        self.name == DOCTOR
    }

    pub fn role(&self) -> &'static str {
        if self.promoted { "right hand" } else { "worker" }
    }

    pub fn memory(&self) -> Value {
        Value::Object(self.talks.iter().map(|(chat, t)| (chat.clone(), json!({"session": t.session, "briefed": t.briefed, "seen": t.seen, "roster": t.roster, "summary": t.summary, "nudged": t.nudged}))).collect())
    }

    pub fn remember(&mut self, saved: &Value) {
        for (chat, entry) in saved.as_object().into_iter().flatten().filter(|(_, e)| e.is_object()) {
            // older files kept one count for global beside the chats
            let seen = entry["seen"].as_u64().or(saved["seen"].as_u64().filter(|_| chat == "global")).unwrap_or(0);
            let talk = Talk { session: entry["session"].as_str().map(String::from), briefed: entry["briefed"].as_u64().unwrap_or(0), seen: seen as usize, roster: entry["roster"].as_u64().unwrap_or(0), summary: entry["summary"].as_str().map(String::from), nudged: entry["nudged"].as_bool().unwrap_or(false) };
            self.talks.insert(chat.clone(), talk);
        }
    }

    pub fn model_label(&self) -> &str {
        self.model.as_deref().unwrap_or(if self.used_model.is_empty() { "default model" } else { &self.used_model })
    }
}

/// Everyone this folder has had and not removed. None of them is here until /add or /resume
pub fn from_json(saved: &Value) -> Vec<Member> {
    let mut crowned = false;
    saved
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, entry)| {
            // older files did not say which program claude, gemini and codex run on
            let kind = Kind::ALL.into_iter().find(|k| entry["kind"] == k.name() || (entry["kind"].is_null() && name == k.name()))?;
            // a program Zwake cannot run was never really on the team
            if !valid_name(name) || !kind.wired() {
                return None;
            }
            let mut member = Member::new(name, kind);
            member.banned = entry["banned"].as_bool().unwrap_or(false);
            member.muted = entry["muted"].as_bool().unwrap_or(false);
            // files from before this was kept say nothing, those all come back
            member.last = entry["last"].as_bool().unwrap_or(true);
            member.promoted = !crowned && entry["promoted"].as_bool().unwrap_or(false);
            crowned |= member.promoted;
            member.alive = !member.banned && entry["alive"].as_bool().unwrap_or(false);
            member.model = entry["model"].as_str().and_then(real_model).map(String::from);
            Some(member)
        })
        .collect()
}

pub fn to_json<'a>(team: impl IntoIterator<Item = &'a Member>) -> Value {
    let entry = |m: &Member| json!({"kind": m.kind.name(), "alive": m.alive, "model": m.model, "muted": m.muted, "banned": m.banned, "promoted": m.promoted, "last": m.last});
    Value::Object(team.into_iter().filter(|m| !m.is_doctor()).map(|m| (m.name.clone(), entry(m))).collect())
}

/// claude, gemini and codex, for tests that need a team already there
#[cfg(test)]
pub fn starters() -> Vec<Member> {
    let mut team: Vec<Member> = Kind::ALL.into_iter().map(|k| Member::new(k.name(), k)).collect();
    team[0].alive = true;
    team
}

pub fn find(team: &[Member], name: &str) -> Option<usize> {
    team.iter().position(|m| m.name.eq_ignore_ascii_case(name))
}

/// Who answers a line typed in a chat. Chat 0 is global: everyone alive, or the one named with @
pub fn route<'a>(team: &[Member], chat: usize, line: &'a str) -> Result<(Vec<usize>, &'a str), String> {
    let ready = |i: usize| match &team[i] {
        m if !m.kind.wired() => Err(format!("{} is not wired yet", m.name)),
        m if m.banned => Err(format!("{0} is banned, /ban {0} lifts it", m.name)),
        m if m.muted => Err(format!("{0} is muted, /mute {0} lifts it", m.name)),
        m if !m.alive => Err(format!("{} is asleep, F2 to wake", m.name)),
        _ => Ok(i),
    };
    if let Some(private) = chat.checked_sub(1) {
        // the doctor is always there to talk to
        if team[private].is_doctor() {
            return Ok((vec![private], line));
        }
        return Ok((vec![ready(private)?], line));
    }
    let non_doctor = || -> Vec<&str> { team.iter().filter(|m| !m.is_doctor()).map(|m| m.name.as_str()).collect() };
    let line = if group::mentions_all(line) {
        group::strip_leading_all(line)?
    } else if let Some(rest) = line.strip_prefix('@') {
        let (name, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let index = find(team, name).filter(|&i| !team[i].is_doctor()).ok_or(format!("nobody is called {name}"))?;
        if text.trim().is_empty() {
            return Err(format!("write something after @{name}"));
        }
        let tagged = group::mentioned_in(line, &non_doctor());
        // Strip leading @name only when it is the sole teammate tagged; multi-tag keeps the full line so all see who was asked
        if tagged.len() <= 1 {
            return Ok((vec![ready(index)?], text.trim()));
        }
        let ready_tagged: Vec<usize> = tagged.iter().filter_map(|n| find(team, n)).filter(|&i| !team[i].is_doctor() && ready(i).is_ok()).collect();
        return if ready_tagged.is_empty() { Err(ready(index).unwrap_err()) } else { Ok((ready_tagged, line)) };
    } else {
        let tagged = group::mentioned_in(line, &non_doctor());
        if !tagged.is_empty() {
            let indices: Vec<usize> = tagged.iter().filter_map(|n| find(team, n)).filter(|&i| !team[i].is_doctor()).collect();
            let ready_tagged: Vec<usize> = indices.iter().copied().filter(|&i| ready(i).is_ok()).collect();
            // Do not fall back to global listeners when every tagged teammate is muted, banned, or asleep
            return if ready_tagged.is_empty() { Err(ready(indices[0]).unwrap_err()) } else { Ok((ready_tagged, line)) };
        }
        line
    };
    let mut all: Vec<usize> = (0..team.len()).filter(|&i| !team[i].is_doctor() && ready(i).is_ok()).collect();
    // the right hand speaks first
    all.sort_by_key(|&i| !team[i].promoted);
    if all.is_empty() {
        return Err(if team.iter().all(Member::is_doctor) { "nobody is here yet, /add name or /resume" } else { "nobody can answer, F2 to see why" }.into());
    }
    Ok((all, line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_members_survive_a_round_trip_and_bad_names_do_not() {
        assert!(from_json(&Value::Null).is_empty(), "a new folder has nobody");
        let mut z = Member::new("z", Kind::Claude);
        z.alive = true;
        z.promoted = true;
        z.model = Some("m".into());
        let team = [z, Member::new(DOCTOR, Kind::Claude)];
        let mut saved = to_json(&team);
        saved["..\\up"] = json!({"kind": "claude"});
        saved["claude"] = json!({"alive": true});
        saved["codex"] = json!({"alive": true});
        let back = from_json(&saved);
        assert_eq!(back.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["claude", "z"]);
        assert!(back[1].promoted && back[1].alive && back[1].model.as_deref() == Some("m"));
        assert!(valid_name("sara-2") && !valid_name("com1") && !valid_name("global") && !valid_name("a b") && !valid_name(""));
    }

    #[test]
    fn a_program_name_is_not_a_model() {
        assert!(real_model("claude").is_none() && real_model("gemini").is_none() && real_model("default").is_none());
        assert_eq!(real_model("opus"), Some("opus"));
        let back = from_json(&json!({"z": {"kind": "claude", "model": "claude"}}));
        assert!(back[0].model.is_none(), "an already broken setting heals");
    }

    #[test]
    fn global_reaches_everyone_who_can_talk_and_the_right_hand_first() {
        assert!(route(&[], 0, "hi").unwrap_err().contains("/resume"));
        let mut team = starters();
        assert_eq!(route(&team, 0, "hi"), Ok((vec![0], "hi")));
        assert!(route(&team, 0, "@gemini hi").is_err() && route(&team, 0, "@bob hi").is_err() && route(&team, 2, "hi").is_err());
        team[1].alive = true;
        assert_eq!(route(&team, 0, "hi"), Ok((vec![0, 1], "hi")));
        team[1].promoted = true;
        assert_eq!(route(&team, 0, "hi"), Ok((vec![1, 0], "hi")));
        assert_eq!(route(&team, 0, "@Gemini  hi there"), Ok((vec![1], "hi there")));
        assert!(route(&team, 0, "@gemini").is_err() && route(&team, 3, "hi").is_err());
        assert_eq!(route(&team, 1, "@gemini is slow"), Ok((vec![0], "@gemini is slow")));
        team[0].muted = true;
        assert_eq!(route(&team, 0, "hi"), Ok((vec![1], "hi")));
        assert!(route(&team, 0, "@claude hi").is_err());
        team[1].banned = true;
        assert!(route(&team, 0, "hi").is_err());
    }

    #[test]
    fn global_wakes_midline_tags_and_skips_emails_unknown_and_doctor() {
        let mut team = vec![Member::new("z", Kind::Claude), Member::new("sara", Kind::Gemini), Member::new(DOCTOR, Kind::Claude)];
        team[0].alive = true;
        team[0].promoted = true;
        team[1].alive = true;

        // Mid-line tags wake only the tagged ones in order of appearance and keep the full line
        assert_eq!(route(&team, 0, "hey @sara check this"), Ok((vec![1], "hey @sara check this")));
        assert_eq!(route(&team, 0, "ask @sara then @z"), Ok((vec![1, 0], "ask @sara then @z")));
        // Emails, unknown handles, @allx, and doctor are ignored as tags and route normally
        assert_eq!(route(&team, 0, "mail a@sara.com"), Ok((vec![0, 1], "mail a@sara.com")));
        assert_eq!(route(&team, 0, "hey @bob and @doctor and @allx"), Ok((vec![0, 1], "hey @bob and @doctor and @allx")));
        assert_eq!(route(&team, 0, "hey @"), Ok((vec![0, 1], "hey @")));
        // @all wins over single tags
        assert_eq!(route(&team, 0, "hey @sara @all check this"), Ok((vec![0, 1], "hey @sara @all check this")));

        // Muted or asleep mid-line tagged teammate: skips unready when another is tagged, errors when none are ready
        team[1].muted = true;
        assert_eq!(route(&team, 0, "ask @z and @sara"), Ok((vec![0], "ask @z and @sara")));
        assert!(route(&team, 0, "hey @sara check this").unwrap_err().contains("muted"));
        team[1].muted = false;
        team[1].alive = false;
        assert!(route(&team, 0, "hey @sara check this").unwrap_err().contains("asleep"));
    }
}
