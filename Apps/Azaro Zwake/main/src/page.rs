// The border between the page and Rust: which commands the page may send, and what data it gets back.
use crate::stats;
use std::path::PathBuf;
use crate::usage;
use crate::board::Card;
use crate::platform;
use crate::state::{List, MainState, MsgRole, PendingGate, QUIET_SECS, readable, unix_now};
use azaro_zwake::theme;
use serde_json::{Value, json};
use std::collections::HashMap;

/// One line about this version, on the start screen (CLAUDE.md rule 8)
pub const NEWS: &str = "One click on Resume my work finds where you stopped.";

/// Longer than any real message, short enough that a broken page can't fill the memory
const MAX_COMMAND: usize = 4_000_000;

fn job_id(card: &str) -> Option<u64> {
    card.strip_prefix("job:")?.parse().ok()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    Ready,
    Send { text: String, cid: u64 },
    Stop,
    Plan(bool),
    Gate { id: u64, yes: bool },
    Detach(String),
    Toggle { list: List, i: usize, text: String },
    Delete { list: List, i: usize, text: String },
    Undo,
    Add { list: List, text: String, date: String, time: String, extra: String },
    AddCalendar(String),
    SyncCalendar,
    TimerToggle,
    TimerReset,
    TimerMinutes(u64),
    Theme(String),
    RoomOpen { i: usize, text: String },
    RoomRun { i: usize, text: String, goal: String },
    CardStop(String),
    CardGo(String),
    CardOpen(String),
    CardClear(String),
    CardFolder(String),
    CardUndo(String),
    AllowJob(u64),
    Answer { id: u64, text: String },
    Update,
    CheckUpdate,
    Ping,
    CardShots(String),
    /// typed on the PC for the phone
    PhoneSay(String),
    /// typed on the phone for the PC
    PcSay(String),
    PhoneLink(bool),
    PhoneAim(bool),
    PhoneOpen,
    OpenDropPoint,
    Metrics,
    ExportMetrics(String),
    Usage,
    EndApp(String),
    Limits,
    NewChat,
    Rules,
    SaveRules(String),
    AutoModels(bool),
    WelcomeDone,
    Quit,
    /// Only the hidden self check sends this, the window ignores it otherwise
    Check(Value),
}

impl Cmd {
    /// None for anything that is not a known command with all its parts
    pub fn parse(raw: &str) -> Option<Cmd> {
        if raw.len() > MAX_COMMAND {
            return None;
        }
        let v: Value = serde_json::from_str(raw).ok()?;
        let text = |key: &str| v[key].as_str().map(String::from);
        let flag = |key: &str| v[key].as_bool();
        let number = |key: &str| v[key].as_u64();
        let index = |key: &str| v[key].as_u64().map(|n| n as usize);
        let list = || List::parse(v["list"].as_str()?);
        Some(match v["cmd"].as_str()? {
            "ready" => Cmd::Ready,
            "send" => Cmd::Send { text: text("text")?, cid: number("cid")? },
            "stop" => Cmd::Stop,
            "plan" => Cmd::Plan(flag("yes")?),
            "gate" => Cmd::Gate { id: number("id")?, yes: flag("yes")? },
            "allow_job" => Cmd::AllowJob(number("id")?),
            "answer" => Cmd::Answer { id: number("id")?, text: text("text")? },
            "update" => Cmd::Update,
            "check_update" => Cmd::CheckUpdate,
            "ping" => Cmd::Ping,
            "detach" => Cmd::Detach(text("name")?),
            "toggle" => Cmd::Toggle { list: list()?, i: index("i")?, text: text("text")? },
            "delete" => Cmd::Delete { list: list()?, i: index("i")?, text: text("text")? },
            "undo" => Cmd::Undo,
            "add" => Cmd::Add {
                list: list()?,
                text: text("text")?,
                date: text("date").unwrap_or_default(),
                time: text("time").unwrap_or_default(),
                extra: text("extra").unwrap_or_default(),
            },
            "add_calendar" => Cmd::AddCalendar(text("url")?),
            "sync_calendar" => Cmd::SyncCalendar,
            "timer_toggle" => Cmd::TimerToggle,
            "timer_reset" => Cmd::TimerReset,
            "timer_minutes" => Cmd::TimerMinutes(number("minutes")?),
            "theme" => Cmd::Theme(text("name")?),
            "room_open" => Cmd::RoomOpen { i: index("i")?, text: text("text")? },
            "room_run" => Cmd::RoomRun { i: index("i")?, text: text("text")?, goal: text("goal")? },
            "card_stop" => Cmd::CardStop(text("id")?),
            "card_go" => Cmd::CardGo(text("id")?),
            "card_open" => Cmd::CardOpen(text("id")?),
            "card_clear" => Cmd::CardClear(text("id")?),
            "card_folder" => Cmd::CardFolder(text("id")?),
            "card_undo" => Cmd::CardUndo(text("id")?),
            "card_shots" => Cmd::CardShots(text("id")?),
            "phone_say" => Cmd::PhoneSay(text("text")?),
            "pc_say" => Cmd::PcSay(text("text")?),
            "phone_link" => Cmd::PhoneLink(flag("on")?),
            "phone_aim" => Cmd::PhoneAim(flag("on")?),
            "phone_open" => Cmd::PhoneOpen,
            "open_droppoint" => Cmd::OpenDropPoint,
            "metrics" => Cmd::Metrics,
            "usage" => Cmd::Usage,
            "end_app" => Cmd::EndApp(text("name")?),
            "limits" => Cmd::Limits,
            "new_chat" => Cmd::NewChat,
            "rules" => Cmd::Rules,
            "save_rules" => Cmd::SaveRules(text("text")?),
            "auto_models" => Cmd::AutoModels(v["on"].as_bool()?),
            "export_metrics" => Cmd::ExportMetrics(text("html")?),
            "welcome_done" => Cmd::WelcomeDone,
            "quit" => Cmd::Quit,
            "check" => Cmd::Check(v["result"].clone()),
            _ => return None,
        })
    }
}

/// Does what the page asked. Ready, Quit and Check belong to the window and do nothing here
pub fn apply(s: &mut MainState, cmd: Cmd) {
    match cmd {
        Cmd::Ready | Cmd::Quit | Cmd::Update | Cmd::CheckUpdate | Cmd::Check(_) => {}
        Cmd::Ping => platform::chime(),
        Cmd::PhoneSay(text) => s.phone.say(true, &text),
        Cmd::PcSay(text) => s.phone.say(false, &text),
        Cmd::PhoneLink(on) => s.phone.want = Some(on),
        Cmd::PhoneAim(on) => s.phone.aim = on,
        Cmd::PhoneOpen => platform::open_folder(std::path::Path::new(crate::link_phone::INBOX)),
        Cmd::Send { text, .. } => {
            let mut text = text;
            if !s.attached.is_empty() {
                text = format!("{}\n\nFiles in DropPoint: {}", text.trim(), s.attached.join(", "));
                s.attached.clear();
            }
            s.send_input(&text);
        }
        Cmd::Stop => s.stop_turn(),
        Cmd::Plan(yes) => s.plan_answer(yes),
        Cmd::Gate { id, yes } => s.answer_gate(id, yes.then(|| "yes".into())),
        Cmd::AllowJob(id) => s.allow_for_job(id),
        Cmd::Answer { id, text } if !text.trim().is_empty() => s.answer_gate(id, Some(text.trim().to_string())),
        Cmd::Answer { .. } => {}
        Cmd::Detach(name) => s.attached.retain(|f| *f != name),
        Cmd::Toggle { list, i, text } if s.is_item(list, i, &text) => s.toggle(list, i),
        Cmd::Delete { list, i, text } if s.is_item(list, i, &text) => s.delete(list, i),
        Cmd::Toggle { .. } | Cmd::Delete { .. } => {}
        Cmd::Undo => s.undo_delete(),
        Cmd::Add { list, text, date, time, extra } => s.add(list, &text, &date, &time, &extra),
        Cmd::AddCalendar(url) => s.add_calendar(&url),
        Cmd::SyncCalendar => s.sync_calendars(),
        Cmd::TimerToggle => s.timer.toggle(),
        Cmd::TimerReset => s.timer.reset(),
        Cmd::TimerMinutes(m) => s.timer.set_minutes(m),
        Cmd::Theme(name) => s.pick_theme(&name),
        Cmd::RoomOpen { i, text } if s.is_item(List::Room, i, &text) => s.open_room_in_terminal(i),
        Cmd::RoomRun { i, text, goal } if s.is_item(List::Room, i, &text) && !goal.trim().is_empty() => {
            s.start_room_run(&text, goal.trim());
        }
        Cmd::RoomOpen { .. } | Cmd::RoomRun { .. } => {}
        Cmd::CardStop(id) => match card_id(s, &id) {
            Some(CardId::Job(n)) => s.stop_job(n),
            Some(CardId::Session(name)) => s.send_command(&name, "stop"),
            None => {}
        },
        Cmd::CardGo(id) => match card_id(s, &id) {
            Some(CardId::Job(n)) => s.go_again(n),
            Some(CardId::Session(name)) => s.send_command(&name, "go"),
            None => {}
        },
        Cmd::CardUndo(id) => {
            if let Some(id) = job_id(&id) {
                s.undo_job(id);
            }
        }
        Cmd::CardShots(id) => {
            let folder = job_id(&id).and_then(|id| s.finished.iter().find(|j| j.id == id)).and_then(|j| j.proof["shots"].as_str());
            if let Some(folder) = folder {
                platform::open_folder(std::path::Path::new(folder));
            }
        }
        Cmd::CardFolder(id) => {
            // the page names a card, never a path
            let folder = cards(s, unix_now()).as_array().and_then(|all| all.iter().find(|c| c["id"] == id.as_str())).and_then(|c| c["folder"].as_str().map(PathBuf::from));
            if let Some(folder) = folder {
                platform::open_folder(&folder);
            }
        }
        Cmd::CardOpen(id) => {
            if let Some(CardId::Session(name)) = card_id(s, &id)
                && let Some(folder) = s.cards.iter().find(|c| c.name == name).map(|c| c.folder.clone())
            {
                s.open_folder_in_zwake(&folder, &name);
            }
        }
        Cmd::CardClear(id) => match card_id(s, &id) {
            Some(CardId::Job(n)) => s.finished.retain(|j| j.id != n),
            Some(CardId::Session(name)) => s.clear_card(&name),
            None => {}
        },
        Cmd::Metrics => s.stats = stats::gather(s),
        Cmd::Usage => s.usage = s.sampler.sample(),
        Cmd::Limits => s.read_limits(),
        Cmd::NewChat => s.new_chat(),
        Cmd::Rules => s.read_rules(),
        Cmd::SaveRules(text) => s.save_rules(&text),
        Cmd::AutoModels(on) => s.set_auto_models(on),
        Cmd::EndApp(name) => {
            s.status_line = usage::end(&name);
            s.usage = s.sampler.sample();
        }
        Cmd::ExportMetrics(body) => match stats::export(&s.data_dir, &body) {
            Ok(file) => {
                s.status_line = format!("Saved {}", file.display());
                platform::open_folder(file.parent().unwrap_or(&s.data_dir));
            }
            Err(why) => s.status_line = format!("Could not save the page: {why}"),
        },
        Cmd::OpenDropPoint => platform::open_folder(&s.workspace.join("DropPoint")),
        Cmd::WelcomeDone => s.finish_welcome(),
    }
}

enum CardId {
    Job(u64),
    Session(String),
}

/// Only a card that is on the screen can be acted on, the page can't name any other file
fn card_id(s: &MainState, id: &str) -> Option<CardId> {
    match id.split_once(':')? {
        ("job", n) => n.parse().ok().map(CardId::Job),
        ("session", name) => s.cards.iter().any(|c| c.name == name).then(|| CardId::Session(name.into())),
        _ => None,
    }
}

/// Sends a section again only when it changed, so typing never waits for a redraw of everything
#[derive(Default)]
pub struct Pusher {
    last: HashMap<&'static str, String>,
}

impl Pusher {
    /// The page was loaded again and knows nothing
    pub fn forget(&mut self) {
        self.last.clear();
    }

    /// The changed sections as one JSON object, None when the page is up to date
    pub fn changes(&mut self, s: &MainState) -> Option<String> {
        let mut parts = Vec::new();
        for (name, value) in sections(s) {
            let text = value.to_string();
            if self.last.get(name) != Some(&text) {
                parts.push(format!("\"{name}\":{text}"));
                self.last.insert(name, text);
            }
        }
        (!parts.is_empty()).then(|| format!("{{{}}}", parts.join(",")))
    }
}

pub fn sections(s: &MainState) -> Vec<(&'static str, Value)> {
    vec![
        ("about", json!({"version": env!("CARGO_PKG_VERSION"), "news": NEWS, "welcome": s.welcome})),
        ("theme", theme_json(s)),
        ("stats", s.stats.clone()),
        ("usage", s.usage.clone()),
        ("limits", s.limits.clone()),
        ("rules", s.rules.clone()),
        ("chat", s.chat.iter().map(message).collect()),
        ("talk", s.talk_from.into()),
        ("turn", turn(s)),
        ("asks", asks(s)),
        ("update", serde_json::json!(s.update_ready.then(|| s.room_jobs.iter().map(|j| j.room_name.clone()).collect::<Vec<_>>()))),
        ("cards", cards(s, unix_now())),
        ("desk", desk(s)),
        ("phone", s.phone.page()),
        ("timer", json!({"total": s.timer.total_secs, "left": s.timer.remaining, "running": s.timer.running})),
        ("files", json!({"all": s.files, "attached": s.attached})),
    ]
}

fn theme_json(s: &MainState) -> Value {
    let hex = |c: u32| format!("#{c:06X}");
    let picked = s.theme();
    let p = picked.palette();
    let light = p.bg >> 16 > 0x80;
    // grey on cream needs to be darker than grey on black to be as readable
    let muted = if light { theme::mix(p.fg, p.bg, 0.12) } else { p.muted };
    // the palette's own choice is for its darker button colour, here buttons are the full accent
    let [r, g, b] = [p.accent >> 16, p.accent >> 8 & 0xFF, p.accent & 0xFF];
    let on_accent = if 299 * r + 587 * g + 114 * b > 115_000 { "#1A1A1A" } else { "#FFFFFF" };
    let choices: Vec<Value> = theme::THEMES
        .iter()
        .rev()
        .map(|t| {
            let p = t.palette();
            json!({"name": t.name, "label": t.name.split(" (").next().unwrap_or(t.name), "bg": hex(p.bg), "fg": hex(p.fg), "accent": hex(p.accent)})
        })
        .collect();
    json!({
        "name": picked.name, "light": light, "choices": choices,
        "colors": {"bg": hex(p.bg), "surface": hex(p.surface), "raised": hex(p.surface_alt), "line": hex(p.border), "fg": hex(p.fg), "muted": hex(muted), "dim": hex(p.dim), "accent": hex(p.accent), "on-accent": on_accent},
    })
}

fn message(m: &crate::state::ChatMsg) -> Value {
    let role = match m.role {
        MsgRole::You => "you",
        MsgRole::Desk => "zwake",
        MsgRole::System => "note",
    };
    json!({"id": m.id, "role": role, "from": m.sender, "text": m.text})
}

fn turn(s: &MainState) -> Value {
    match &s.desk_turn {
        Some(t) => json!({"since": t.started, "doing": t.activity.trim_matches(['[', ']']), "text": readable(&t.draft, true), "queued": s.queued.len(), "about": t.about}),
        None => Value::Null,
    }
}

fn asks(s: &MainState) -> Value {
    let mut out: Vec<Value> = s
        .gates
        .iter()
        .map(|(id, job, gate)| match gate {
            PendingGate::Approval { room, who, name, details, .. } => json!({"kind": "allow", "id": id, "room": room, "who": who, "what": name, "details": details.join("\n"), "more": *job != crate::state::DESK && crate::state::allow_key(name, details).is_some()}),
            PendingGate::Product { room, who, question, .. } => json!({"kind": "question", "id": id, "room": room, "who": who, "what": question}),
        })
        .collect();
    if !s.pending_runs.is_empty() {
        let jobs: Vec<Value> = s.pending_runs.iter().map(|(room, goal)| json!({"room": room, "goal": goal})).collect();
        out.push(json!({"kind": "plan", "jobs": jobs}));
    }
    out.into()
}

/// STAGE names from the engine as plain words
fn plain_stage(stage: &str) -> String {
    let low = stage.to_lowercase();
    let mut chars = low.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn rank(state: &str, needs: bool) -> u8 {
    match state {
        _ if needs => 0,
        "working" => 1,
        "waiting" => 2,
        "gone" => 3,
        _ => 4,
    }
}

pub fn cards(s: &MainState, now: u64) -> Value {
    let mut out: Vec<(u8, Value)> = Vec::new();
    let folder_of = |room: &str| s.desk.rooms.iter().find(|r| r.name == room).map(|r| r.path.clone()).unwrap_or_default();
    let log = |entries: &[(u64, String)]| -> Value { entries.iter().map(|(at, what)| json!([at, plain_stage(what)])).collect() };
    for j in &s.room_jobs {
        let ask = s.gates.iter().find(|(_, job, _)| *job == j.id).map(|(.., gate)| match gate {
            PendingGate::Approval { who, name, .. } => format!("{who} wants to use {name}"),
            PendingGate::Product { question, .. } => question.clone(),
        });
        let state = if j.stage == "STOPPING" { "stopping" } else { "working" };
        out.push((
            rank(state, ask.is_some()),
            json!({
                "id": format!("job:{}", j.id), "name": j.room_name, "folder": folder_of(&j.room_name), "foreman": "", "task": j.goal,
                "doing": plain_stage(&j.stage), "state": state, "since": j.started, "needs": ask, "answer": ask.is_some(),
                "stop": state == "working", "log": log(&j.log),
            }),
        ));
    }
    for c in &s.cards {
        out.push(session_card(s, c, now));
    }
    for j in &s.finished {
        let needs = (j.state == "waiting").then_some("It ended without being confirmed. Read the result");
        out.push((
            rank(j.state, needs.is_some()),
            json!({
                "id": format!("job:{}", j.id), "name": j.room_name, "folder": folder_of(&j.room_name), "foreman": "", "task": j.goal, "doing": j.goal,
                "state": j.state, "since": j.started, "ended": j.ended, "needs": needs, "go": true, "clear": true, "result": j.summary, "proof": j.proof, "log": log(&j.log),
            }),
        ));
    }
    out.sort_by_key(|(rank, _)| *rank);
    out.into_iter().map(|(_, card)| card).collect()
}

fn session_card(s: &MainState, c: &Card, now: u64) -> (u8, Value) {
    let silent = c.quiet_secs(now) > QUIET_SECS;
    let state = match c.state.as_str() {
        "running" | "waiting" if silent => "gone",
        "running" => "working",
        "dead" => "gone",
        other => other,
    };
    // the session reads its command file and removes it, so what is left tells if it listened
    let sent = s.sent.get(&c.name).filter(|x| now.saturating_sub(x.at) < 60).and_then(|x| {
        let late = now.saturating_sub(x.at) > 15;
        match (x.command, state) {
            ("stop", "stopped") | ("go", "working") => None,
            ("stop", _) if !late => Some("Stopping"),
            ("stop", _) => Some("It did not stop. Stop it in its own window"),
            _ if !late => Some("Asked it to go on"),
            _ => Some("It did not go on. Type go in its own window"),
        }
    });
    let needs = (c.wants_you() && !silent).then(|| c.needs_you.clone());
    let doing = if state == "gone" { "It stopped answering".to_string() } else { c.task.clone() };
    let live = matches!(state, "working" | "waiting");
    let cost = if c.cost.trim_start_matches('$').parse::<f64>().is_ok_and(|n| n == 0.0) { "" } else { &c.cost };
    let card = json!({
        "id": format!("session:{}", c.name), "name": c.name, "folder": c.folder, "foreman": c.foreman, "task": c.task, "doing": doing,
        "state": state, "heard": c.last_ping, "needs": needs, "cost": cost, "note": sent,
        "stop": live, "go": state == "stopped" && !silent, "open": silent && !c.folder.is_empty(), "clear": silent,
    });
    (rank(state, needs.is_some()), card)
}

fn desk(s: &MainState) -> Value {
    let d = &s.desk;
    json!({
        "plan": d.plans.iter().map(|p| json!({"text": p.text, "date": p.date, "time": p.slot, "done": p.done})).collect::<Vec<_>>(),
        "week": d.week_goals.iter().map(|g| json!({"text": g.text, "done": g.done})).collect::<Vec<_>>(),
        "event": d.events.iter().map(|e| json!({"text": e.title, "date": e.date, "time": e.time, "from": e.source})).collect::<Vec<_>>(),
        "task": d.tasks.iter().map(|t| json!({"text": t.text, "extra": t.note, "state": t.state.as_str()})).collect::<Vec<_>>(),
        "reminder": d.reminders.iter().map(|r| json!({"text": r.text, "when": r.when, "done": r.done})).collect::<Vec<_>>(),
        "study": d.study_items.iter().map(|x| json!({"text": x.topic, "extra": x.notes, "room": x.room, "done": x.done})).collect::<Vec<_>>(),
        "room": d.rooms.iter().map(|r| json!({"text": r.name, "extra": r.path, "status": r.status})).collect::<Vec<_>>(),
        "calendars": d.cal_urls.len(), "syncing": s.cal_syncing, "undo": s.undo.is_some(),
    })
}

/// The page's own files. Nothing else can be loaded
pub fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/" | "/index.html" => ("text/html; charset=utf-8", include_bytes!("../ui/index.html")),
        "/app.css" => ("text/css; charset=utf-8", include_bytes!("../ui/app.css")),
        "/wave.svg" => ("image/svg+xml", include_bytes!("../ui/wave.svg")),
        "/fx.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/fx.js")),
        "/cursor-arrow.svg" => ("image/svg+xml", include_bytes!("../ui/cursor-arrow.svg")),
        "/cursor-hand.svg" => ("image/svg+xml", include_bytes!("../ui/cursor-hand.svg")),
        "/app.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/app.js")),
        "/mark.png" => ("image/png", include_bytes!("../../docs/icon/azaro-zwake-32.png")),
        "/zwake48.txt" => ("text/plain; charset=utf-8", include_bytes!("../../docs/icon/zwake48.txt")),
        "/blade.svg" => ("image/svg+xml", include_bytes!("../ui/blade.svg")),
        "/wordmark.svg" => ("image/svg+xml", include_bytes!("../../../../brand/logo/svg/wordmark.svg")),
        _ => return None,
    })
}

pub const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The page itself and nothing on the internet. Windows serves zwake://localhost as http://zwake.localhost
pub fn is_own_page(url: &str) -> bool {
    ["zwake://localhost", "http://zwake.localhost"].iter().any(|own| url.strip_prefix(own).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{offline, reply, room_event, with_room};
    use azaro_zwake::link::RoomEvent;
    use azaro_zwake::registry;
    use std::fs;

    fn run(s: &mut MainState, raw: Value) {
        apply(s, Cmd::parse(&raw.to_string()).unwrap_or_else(|| panic!("not a command: {raw}")));
    }

    fn section(s: &MainState, name: &str) -> Value {
        sections(s).into_iter().find(|(n, _)| *n == name).unwrap().1
    }

    #[test]
    fn only_known_and_complete_commands_are_read() {
        for bad in ["", "hello", "[]", "{}", r#"{"cmd":"format_disk"}"#, r#"{"cmd":"send"}"#, r#"{"cmd":"send","text":5,"cid":1}"#, r#"{"cmd":"toggle","list":"../x","i":0,"text":"a"}"#, r#"{"cmd":"gate","id":1}"#, r#"{"cmd":"delete","list":"task","i":-1,"text":"a"}"#] {
            assert_eq!(Cmd::parse(bad), None, "{bad}");
        }
        assert_eq!(Cmd::parse(&"x".repeat(MAX_COMMAND + 1)), None);
        assert_eq!(Cmd::parse(r#"{"cmd":"send","text":"hi\n<b>","cid":3}"#), Some(Cmd::Send { text: "hi\n<b>".into(), cid: 3 }));
    }

    #[test]
    fn a_message_goes_in_and_the_answer_comes_out_unchanged() {
        let mut s = offline();
        let long = "word ".repeat(10_000) + "end";
        run(&mut s, json!({"cmd": "send", "text": long, "cid": 1}));
        assert_eq!(section(&s, "chat")[0]["text"], long.as_str());
        assert!(section(&s, "turn")["since"].as_u64().is_some());
        reply(&mut s, "<script>alert(1)</script>");
        assert_eq!(section(&s, "turn"), Value::Null);
        assert_eq!(section(&s, "chat")[1], json!({"id": 2, "role": "zwake", "from": "Zwake", "text": "<script>alert(1)</script>"}));
    }

    #[test]
    fn attached_files_go_with_the_message_once() {
        let mut s = offline();
        s.attached = vec!["a.pdf".into(), "b.pdf".into()];
        run(&mut s, json!({"cmd": "detach", "name": "a.pdf"}));
        run(&mut s, json!({"cmd": "send", "text": "read it", "cid": 1}));
        assert_eq!(s.chat[0].text, "read it\n\nFiles in DropPoint: b.pdf");
        assert!(s.attached.is_empty());
    }

    #[test]
    fn a_plan_becomes_an_ask_then_a_card_then_a_stopped_card() {
        let mut s = offline();
        with_room(&mut s, "Uni");
        run(&mut s, json!({"cmd": "send", "text": "do it", "cid": 1}));
        reply(&mut s, "Right?\nRUN: Uni => finish lab 3");
        assert_eq!(section(&s, "asks"), json!([{"kind": "plan", "jobs": [{"room": "Uni", "goal": "finish lab 3"}]}]));
        run(&mut s, json!({"cmd": "plan", "yes": true}));
        assert_eq!(section(&s, "asks"), json!([]));
        let card = section(&s, "cards")[0].clone();
        assert_eq!((card["name"].as_str(), card["state"].as_str(), card["stop"].as_bool()), (Some("Uni"), Some("working"), Some(true)));

        let id = s.room_jobs[0].id;
        room_event(&mut s, id, RoomEvent::Stage("BUILDING".into()));
        let (tx, rx) = std::sync::mpsc::channel();
        room_event(&mut s, id, RoomEvent::AskApproval { who: "zaid".into(), name: "Bash".into(), details: vec!["rm x".into()], reply: tx });
        let card = section(&s, "cards")[0].clone();
        assert_eq!((card["doing"].as_str(), card["needs"].as_str(), card["answer"].as_bool()), (Some("Building"), Some("zaid wants to use Bash"), Some(true)));
        let ask = section(&s, "asks")[0].clone();
        assert_eq!((ask["kind"].as_str(), ask["details"].as_str()), (Some("allow"), Some("rm x")));
        run(&mut s, json!({"cmd": "gate", "id": ask["id"], "yes": true}));
        assert!(rx.recv().unwrap());

        run(&mut s, json!({"cmd": "card_stop", "id": card["id"]}));
        let card = section(&s, "cards")[0].clone();
        assert_eq!((card["state"].as_str(), card["go"].as_bool()), (Some("stopped"), Some(true)));
        run(&mut s, json!({"cmd": "card_clear", "id": card["id"]}));
        assert_eq!(section(&s, "cards"), json!([]));
    }

    #[test]
    fn session_cards_tell_the_truth_and_obey() {
        let mut s = offline();
        let now = unix_now();
        let put = |name: &str, state: &str, ping: u64, needs: &str| {
            let text = format!("folder: D:/AZ/{name}\nforeman: Z\ntask: essay\nstate: {state}\ncost: $0.00\nlast_ping: {ping}\nneeds_you: {needs}\n");
            fs::create_dir_all(registry::status_dir(&s.data_dir)).unwrap();
            fs::write(registry::status_dir(&s.data_dir).join(name), text).unwrap();
        };
        put("busy", "running", now, "");
        put("silent", "running", now - 600, "");
        put("asks", "waiting", now, "pick a or b");
        s.refresh();
        let all = cards(&s, now);
        let names: Vec<_> = all.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["asks", "busy", "silent"], "what needs you is first");
        assert_eq!((all[0]["needs"].as_str(), all[0]["cost"].as_str()), (Some("pick a or b"), Some("")));
        assert_eq!((all[2]["state"].as_str(), all[2]["stop"].as_bool(), all[2]["open"].as_bool()), (Some("gone"), Some(false), Some(true)));

        run(&mut s, json!({"cmd": "card_stop", "id": "session:busy"}));
        assert_eq!(registry::read_control(&s.data_dir, "busy").as_deref(), Some("stop"));
        assert_eq!(cards(&s, now)[1]["note"], "Stopping");
        assert_eq!(cards(&s, unix_now() + 20)[1]["note"], "It did not stop. Stop it in its own window");

        run(&mut s, json!({"cmd": "card_stop", "id": "session:../../evil"}));
        run(&mut s, json!({"cmd": "card_clear", "id": "session:busy"}));
        assert_eq!(s.cards.len(), 3, "a live session can't be removed");
        run(&mut s, json!({"cmd": "card_clear", "id": "session:silent"}));
        assert_eq!(s.cards.len(), 2);
        assert_eq!(fs::read_dir(registry::control_dir(&s.data_dir)).unwrap().count(), 1);
    }

    #[test]
    fn a_click_on_an_old_list_never_hits_another_item() {
        let mut s = offline();
        run(&mut s, json!({"cmd": "add", "list": "task", "text": "one"}));
        run(&mut s, json!({"cmd": "add", "list": "task", "text": "two"}));
        run(&mut s, json!({"cmd": "delete", "list": "task", "i": 0, "text": "one"}));
        run(&mut s, json!({"cmd": "delete", "list": "task", "i": 0, "text": "one"}));
        run(&mut s, json!({"cmd": "toggle", "list": "task", "i": 7, "text": "two"}));
        assert_eq!(section(&s, "desk")["task"], json!([{"text": "two", "extra": "", "state": "empty"}]));
        assert_eq!(section(&s, "desk")["undo"], true);
    }

    #[test]
    fn only_what_changed_is_sent_again() {
        let mut s = offline();
        let mut p = Pusher::default();
        let all: Value = serde_json::from_str(&p.changes(&s).unwrap()).unwrap();
        assert_eq!(all.as_object().unwrap().len(), sections(&s).len());
        assert_eq!(p.changes(&s), None);
        run(&mut s, json!({"cmd": "timer_minutes", "minutes": 15}));
        let some: Value = serde_json::from_str(&p.changes(&s).unwrap()).unwrap();
        assert_eq!(some, json!({"timer": {"total": 900, "left": 900, "running": true}}));
        run(&mut s, json!({"cmd": "theme", "name": "Azaro"}));
        assert!(p.changes(&s).unwrap().contains("#00F1E7"));
        p.forget();
        assert!(p.changes(&s).unwrap().contains("\"chat\""));
    }

    #[test]
    fn the_page_can_only_be_itself() {
        for own in ["zwake://localhost/", "http://zwake.localhost/", "http://zwake.localhost/index.html"] {
            assert!(is_own_page(own), "{own}");
        }
        for other in ["https://example.com", "http://zwake.localhost.evil.com/", "zwake://localhost.evil", "file:///D:/x.html", "about:blank", "javascript:1"] {
            assert!(!is_own_page(other), "{other}");
        }
        assert!(asset("/app.js").is_some() && asset("/../desk.json").is_none() && asset("/selfcheck.js").is_none());
        let html = include_str!("../ui/index.html");
        assert!(!html.contains("http"), "the page loads nothing from outside");
        let js = include_str!("../ui/app.js");
        for risky in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval("] {
            assert!(!js.contains(risky), "{risky} would let an agent's text become code");
        }
    }

    #[test]
    fn every_theme_keeps_text_and_buttons_readable() {
        let part = |c: u32| { let c = f64::from(c & 0xFF) / 255.0; if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } };
        let light = |hex: &str| { let c = u32::from_str_radix(&hex[1..], 16).unwrap(); 0.2126 * part(c >> 16) + 0.7152 * part(c >> 8) + 0.0722 * part(c) };
        let mut s = offline();
        for t in theme::THEMES.iter() {
            s.pick_theme(t.name);
            let c = section(&s, "theme")["colors"].clone();
            for (text, back) in [("fg", "bg"), ("fg", "raised"), ("muted", "bg"), ("muted", "raised"), ("on-accent", "accent")] {
                let (a, b) = (light(c[text].as_str().unwrap()), light(c[back].as_str().unwrap()));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 4.5, "{} {text} on {back} is only {ratio:.1}", t.name);
            }
        }
    }
}
