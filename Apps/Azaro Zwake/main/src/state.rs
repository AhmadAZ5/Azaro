// What Zwake Main knows and does, independent of the window so everything is unit-testable.

use crate::limits::Meter;
use crate::board::Card;
use crate::platform;
use azaro_zwake::desk::{self, CalEvent, Desk, PlanItem, ReminderItem, RoomItem, StudyItem, TaskItem, TaskState, Timer, WeekGoal};
use azaro_zwake::link::{Event, Job, Link, Msg, RoomEvent, Stopper};
use azaro_zwake::room_run::{self, RoomJobConfig};
use azaro_zwake::store::Store;
use azaro_zwake::team::{self, Kind, Member};
use azaro_zwake::theme;
use azaro_zwake::{chat, claude, gemini, hq, registry};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel, RecvTimeoutError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const ZWAKE: &str = "Zwake";
/// Named after the window it explains, so a new window explains itself once
const FIRST_RUN: &str = "first-run-window.done";
/// The limits check starts a program, it may never hold a message back longer than this
const LIMITS_CAP: Duration = Duration::from_secs(3);
/// A session writes its status file every 5 s, silent this long means it is gone
pub const QUIET_SECS: u64 = 120;
const FINISHED_KEPT: usize = 20;
/// steps a job's live view holds, the oldest drop off
const STEPS_KEPT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgRole {
    You,
    Desk,
    System,
}

#[derive(Debug, Clone)]
pub struct ChatMsg {
    pub id: u64,
    pub role: MsgRole,
    pub sender: String,
    pub text: String,
}

/// The lists a person can add to, tick and remove from
/// What a yes can stand for beyond once: a tool, or deleting. Pushing, forcing and settings always ask
pub fn allow_key(name: &str, details: &[String]) -> Option<String> {
    match details.first() {
        Some(why) if why.starts_with("RISKY:") => (why == "RISKY: it deletes").then(|| why.clone()),
        _ => Some(name.to_string()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Plan,
    Week,
    Event,
    Task,
    Reminder,
    Study,
    Room,
}

impl List {
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "plan" => List::Plan,
            "week" => List::Week,
            "event" => List::Event,
            "task" => List::Task,
            "reminder" => List::Reminder,
            "study" => List::Study,
            "room" => List::Room,
            _ => return None,
        })
    }
}

pub enum PendingGate {
    Approval {
        room: String,
        who: String,
        name: String,
        details: Vec<String>,
        reply: Sender<bool>,
    },
    Product {
        room: String,
        who: String,
        question: String,
        reply: Sender<Option<String>>,
    },
}

pub struct ActiveRoomJob {
    pub id: u64,
    pub room_name: String,
    pub goal: String,
    pub stage: String,
    pub stop: Stopper,
    pub cancel: Arc<AtomicBool>,
    pub started: u64,
    /// (unix seconds, what happened), the story shown when the card is opened
    pub log: Vec<(u64, String)>,
    /// product questions Zwake already answered for him in this job
    pub answered: u32,
}

/// A job that ended, kept so its card and result stay readable and go can run it again
pub struct FinishedJob {
    pub id: u64,
    pub room_name: String,
    pub goal: String,
    /// done, waiting (it needs you) or stopped
    pub state: &'static str,
    pub summary: String,
    /// see proof::card, null when there was no save point to compare with
    pub proof: Value,
    pub started: u64,
    pub ended: u64,
    pub log: Vec<(u64, String)>,
}

/// A stop or go sent to a session in another window, until it reacts
pub struct SentCommand {
    pub command: &'static str,
    pub at: u64,
}

pub struct DeskTurn {
    pub id: u64,
    pub started: u64,
    pub stop: Stopper,
    pub cancel: Arc<AtomicBool>,
    pub draft: String,
    pub activity: String,
    /// what he asked for, to hand to a team if it turns out big
    pub asked: String,
    /// the room whose own chat this answer belongs to
    pub about: Option<String>,
}

pub enum AppMsg {
    Zwake(Msg),
    /// the first number is the turn it belongs to, a stopped turn can still send its last words
    DeskTurnChunk(u64, String),
    DeskTurnTool(u64, String),
    DeskTurnDone { turn: u64, reply: Result<String, String> },
    /// Zwake wants to change or run something during its own small job
    DeskAsk { turn: u64, name: String, details: Vec<String>, reply: Sender<bool> },
    /// the job hit a limit and was stopped: why, what it looked at and changed, what it had said
    DeskTooBig { turn: u64, why: &'static str, steps: Vec<String>, files: Vec<String>, said: String },
    Dropped(Vec<(PathBuf, Result<PathBuf, String>)>),
    CalSynced(Result<Vec<CalEvent>, String>),
    Note(String),
    Limits(serde_json::Value),
    Doctor { report: String, problem: String },
    /// the save point of a room job, taken before its team starts
    Saved(u64, crate::proof::Before),
}

/// Resolves the shared `azaro-zwake-data` directory so Main shares state with Zwake.
pub fn resolve_data_folder() -> std::io::Result<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        for candidate in [
            exe.parent().map(|d| d.join("azaro-zwake-data")),
            exe.parent().and_then(|d| d.parent()).and_then(|d| d.parent()).map(|d| d.join("Azaro Zwake").join("dist").join("azaro-zwake-data")),
            exe.parent().and_then(|d| d.parent()).map(|d| d.join("Azaro Zwake").join("dist").join("azaro-zwake-data")),
        ]
        .into_iter()
        .flatten()
        {
            if candidate.is_dir() {
                return Ok(candidate);
            }
        }
    }
    let known = Path::new(r"D:\AZ\Azaro\Apps\Azaro Zwake\dist\azaro-zwake-data");
    if known.is_dir() {
        return Ok(known.to_path_buf());
    }
    azaro_zwake::store::data_folder()
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Lines the desk writes for the program, not for a person
const DIRECTIVES: [&str; 18] = [
    "ROOM add:", "ROOM note:", "ROOM remove:", "TASK add:", "TASK state:", "TASK note:", "REMIND add:", "REMIND done:", "DROP:", "OPEN:", "RUN:", "CHECK:",
    "PLAN add:", "PLAN done:", "WEEK add:", "WEEK done:", "STUDY add:", "STUDY done:",
];

/// Only this window can start a Foreman, so only its agent is told about it
const CHECK_RULES: &str = "6- To look at folders without changing anything, propose: CHECK: room_name_or_full_folder_path => what to find out\n\
    It follows rule 4 like RUN: one plain sentence, ask if that is right, nothing else. When he names what he works on today (one thing or several), \
    propose one CHECK line for each, at most 3. After the reports are in the chat, suggest the next step and wait for his go.\n\
    7- Slash commands in this window: /model /add /remove /mute /promote /save /undo (all followed by a room name), /limiter /limits /task /remind /cal /room /open /metrics /usage /check /timer /sync /drop /copy /settings /stop /clear /help. Never ask him for any other.";

const HELP: &str = "Room team: /model /add /remove /mute /promote\n\
Safety: /save <room> /undo <room> /limiter /limits\n\
Night: /night <room> <job>, /night, /night pause|go|clear\n\
Fix: /doctor [what is wrong]\n\
Your day: /task /remind /cal /metrics /usage /room /open\n\
Also: /check /timer /sync /drop /copy /settings /stop /clear /help";

/// He asked for results, not questions. After this many in one job something is off and it goes to him
const AUTO_ANSWERS: u32 = 3;
/// this long without talking and the next message starts a new chat
const TALK_QUIET_SECS: u64 = 30 * 60;
const TALKS: &str = "talks.md";
const AUTO_ANSWER: &str = "Zwake answering for Eng.Awni: take the option you recommend (the safest one if you recommend none) and carry on. \
    Never delete, submit, send, push to main, spend money or use saved keys or passwords. List every choice you made this way in your final report.";

/// The job number of Zwake's own permission cards, no room job has it
pub const DESK: u64 = u64::MAX;

const DO_RULES: &str = "8- In this window rule 2 is different: do small jobs yourself (find, open, read, a change to one or two files, one short command). Use full paths. \
    Every change or command asks him on a card, so just try it. Zwake stops you after 10 steps, 2 changed files or a minute on one command and offers the job to a team, \
    so for anything clearly bigger go straight to RUN:. Start a message with what you did, not what you will do. To open a file for him run: explorer \"full path\"";

/// Marks a proposed job that only reads
const CHECK: &str = "check: ";

/// The CHECK lines of a reply as (folder or project, marked goal)
fn check_lines(reply: &str) -> Vec<(String, String)> {
    reply
        .lines()
        .filter_map(|l| l.trim().strip_prefix("CHECK:")?.split_once("=>"))
        .map(|(t, g)| (t.trim().to_string(), g.trim()))
        .filter(|(t, g)| !t.is_empty() && !g.is_empty())
        .map(|(t, g)| (t, format!("{CHECK}{g}")))
        .take(3)
        .collect()
}

/// A reply as a person reads it. While it still arrives, the last line may be a directive that is not complete yet
pub fn readable(raw: &str, arriving: bool) -> String {
    let count = raw.lines().count();
    let kept: Vec<&str> = raw
        .lines()
        .enumerate()
        .filter(|(i, line)| {
            let line = line.trim();
            let half = arriving && i + 1 == count && !line.is_empty() && DIRECTIVES.iter().any(|d| d.starts_with(line));
            !half && !DIRECTIVES.iter().any(|d| line.starts_with(d))
        })
        .map(|(_, line)| line)
        .collect();
    hq::plain(&kept.join("\n")).trim().to_string()
}

/// desk_route asks Claude for its limits by starting it, so it gets its own thread and a time limit
fn route_within(workspace: PathBuf, data: PathBuf, cap: Duration) -> Vec<(Kind, Option<String>, &'static str)> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        if let Ok(store) = Store::open(&workspace, &data) {
            let _ = tx.send(desk::desk_route(&store));
        }
    });
    // no answer in time counts as limits unknown, a turn that hits a real limit moves on to the next one anyway
    rx.recv_timeout(cap).unwrap_or_else(|_| vec![(Kind::Claude, Some("sonnet".into()), "claude"), (Kind::Gemini, None, "gemini")])
}

pub struct MainState {
    pub data_dir: PathBuf,
    pub main_dir: PathBuf,
    pub workspace: PathBuf,
    pub store: Option<Store>,
    pub desk: Desk,
    pub timer: Timer,
    /// One card per session status file
    pub cards: Vec<Card>,
    pub files: Vec<String>,
    pub chat: Vec<ChatMsg>,
    next_msg_id: u64,
    pub desk_turn: Option<DeskTurn>,
    next_turn_id: u64,
    /// Messages sent while an answer was still coming, they go next
    pub queued: Vec<String>,
    pub room_jobs: Vec<ActiveRoomJob>,
    pub finished: Vec<FinishedJob>,
    /// by job id, kept as long as its card so Undo works
    pub befores: std::collections::HashMap<u64, crate::proof::Before>,
    pub night: crate::night::Night,
    /// a newer exe was installed over this one
    pub update_ready: bool,
    pub stopping_for_update: bool,
    pub allowed_more: std::collections::HashSet<(u64, String)>,
    pub sent: HashMap<String, SentCommand>,
    pub next_job_id: u64,
    /// (its number, the job that asks, the question), oldest first
    pub gates: Vec<(u64, u64, PendingGate)>,
    next_gate_id: u64,
    pub cal_syncing: bool,
    pub status_line: String,
    pub tx: Sender<AppMsg>,
    pub rx: Receiver<AppMsg>,
    pub offline: bool,
    /// Jobs Zwake proposed, waiting for your yes or no
    pub pending_runs: Vec<(String, String)>,
    /// The first-run card that explains what to do, shown once per install
    pub welcome: bool,
    /// This window's own colours, apart from the terminal's
    pub theme_name: String,
    /// The desk before the last removal, for undo. Any later change drops it
    pub undo: Option<Desk>,
    pub phone: crate::link_phone::PhoneState,
    /// Dropped files that go with the next message
    pub attached: Vec<String>,
    pub(crate) wake_cb: Arc<dyn Fn() + Send + Sync>,
    /// the Metrics page's rows, read only when that page is opened
    pub stats: serde_json::Value,
    /// the Usage page's last reading
    pub usage: serde_json::Value,
    pub sampler: crate::usage::Sampler,
    /// what is left on each subscription, null until asked
    pub limits: serde_json::Value,
    /// the first message of the talk on screen, older ones are folded away and the AI is not told them
    pub talk_from: u64,
    /// when he or Zwake last said something, a long silence starts a new talk
    talked: std::time::SystemTime,
    /// the Settings panel's copy of ZWAKE.md, empty until opened
    pub rules: serde_json::Value,
    watch: crate::speak::Watch,
}

impl MainState {
    pub fn open(data_dir: PathBuf, offline: bool, wake_cb: Arc<dyn Fn() + Send + Sync>) -> Self {
        let workspace = desk::main_workspace(&data_dir);
        let store = Store::open(&workspace, &data_dir).ok();
        let mut s = Self::with_paths(data_dir, workspace, store, offline, wake_cb);
        // tests build the state through with_paths, so only a real launch shows the first run screens
        s.welcome = !s.main_dir.join(FIRST_RUN).exists();
        s
    }

    pub fn finish_welcome(&mut self) {
        self.welcome = false;
        let _ = fs::write(self.main_dir.join(FIRST_RUN), "shown\n");
    }

    pub fn theme(&self) -> theme::Theme {
        theme::get_theme_by_name(&self.theme_name).unwrap_or(theme::THEME_ZWAKE)
    }

    pub fn pick_theme(&mut self, name: &str) {
        let Some(theme) = theme::get_theme_by_name(name) else { return };
        self.theme_name = theme.name.into();
        if let Err(e) = fs::write(self.main_dir.join("window.json"), json!({"theme": theme.name}).to_string()) {
            self.status_line = format!("Could not save the theme: {e}");
        }
    }

    pub fn with_paths(data_dir: PathBuf, workspace: PathBuf, store: Option<Store>, offline: bool, wake_cb: Arc<dyn Fn() + Send + Sync>) -> Self {
        let main_dir = data_dir.join("main");
        let _ = fs::create_dir_all(&main_dir);
        let _ = fs::create_dir_all(workspace.join("DropPoint"));
        let desk_data = Desk::load(&main_dir);
        let (tx, rx) = channel();
        let theme_name = fs::read_to_string(main_dir.join("window.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["theme"].as_str().map(String::from))
            .unwrap_or_default();
        let mut s = Self {
            data_dir,
            main_dir,
            workspace,
            store,
            desk: desk_data,
            timer: Timer::default(),
            cards: Vec::new(),
            files: Vec::new(),
            chat: Vec::new(),
            next_msg_id: 1,
            desk_turn: None,
            next_turn_id: 1,
            queued: Vec::new(),
            room_jobs: Vec::new(),
            finished: Vec::new(),
            befores: Default::default(),
            night: Default::default(),
            update_ready: false,
            stopping_for_update: false,
            allowed_more: Default::default(),
            sent: HashMap::new(),
            next_job_id: 1,
            gates: Vec::new(),
            next_gate_id: 1,
            cal_syncing: false,
            status_line: String::new(),
            tx,
            rx,
            offline,
            pending_runs: Vec::new(),
            welcome: false,
            theme_name,
            undo: None,
            attached: Vec::new(),
            phone: Default::default(),
            wake_cb,
            stats: serde_json::Value::Null,
            usage: serde_json::Value::Null,
            sampler: Default::default(),
            limits: serde_json::Value::Null,
            talk_from: 0,
            talked: std::time::SystemTime::now(),
            rules: serde_json::Value::Null,
            watch: Default::default(),
        };
        s.read_limits();
        s.load_chat();
        s.load_night();
        s.load_resume();
        s.chat.retain(|m| !(m.role == MsgRole::You && (m.text == "Allowed" || m.text == "Denied")));
        s.refresh();
        if !offline && !s.desk.cal_urls.is_empty() {
            s.sync_calendars();
        }
        s
    }

    pub fn save_desk(&mut self) {
        self.undo = None;
        if let Err(e) = self.desk.save(&self.main_dir) {
            self.status_line = format!("Could not save: {e}");
        }
    }

    fn load_chat(&mut self) {
        let path = self.main_dir.join("main-chat.json");
        let saved = fs::metadata(&path).and_then(|m| m.modified()).ok();
        let Ok(raw) = fs::read_to_string(path) else { return };
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw) else { return };
        let start = items.len().saturating_sub(120);
        for item in &items[start..] {
            let role = match item["role"].as_str().unwrap_or("") {
                "you" => MsgRole::You,
                "desk" => MsgRole::Desk,
                _ => MsgRole::System,
            };
            let Some(text) = item["text"].as_str() else { continue };
            let id = self.message_id();
            // the assistant has one name, whatever an old chat file says
            let sender = match role {
                MsgRole::You => "You",
                MsgRole::Desk => ZWAKE,
                MsgRole::System => item["sender"].as_str().filter(|s| *s != "Desk").unwrap_or(ZWAKE),
            };
            if item["new"] == true {
                self.talk_from = id;
            }
            self.chat.push(ChatMsg { id, role, sender: sender.into(), text: text.into() });
        }
        if let Some(saved) = saved {
            self.talked = saved;
            if self.quiet_for_long() {
                self.new_chat();
            }
        }
    }

    fn quiet_for_long(&self) -> bool {
        self.talked.elapsed().is_ok_and(|quiet| quiet.as_secs() > TALK_QUIET_SECS)
    }

    pub fn new_chat(&mut self) {
        self.remember_talk();
        self.talk_from = self.next_msg_id;
    }

    /// A finished talk shrinks to one line, what he asked and how it ended, so the AI keeps the thread
    fn remember_talk(&self) {
        let talk = || self.chat.iter().filter(|m| m.id >= self.talk_from);
        let Some(asked) = talk().find(|m| m.role == MsgRole::You) else { return };
        let short = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(140).collect::<String>();
        let ended = talk().filter(|m| m.role != MsgRole::You).last().map_or("no answer".into(), |m| format!("{}: {}", m.sender, short(&m.text)));
        let line = format!("- asked: {} | ended: {ended}", short(&asked.text));
        let path = self.main_dir.join(TALKS);
        let mut lines: Vec<String> = fs::read_to_string(&path).unwrap_or_default().lines().map(String::from).collect();
        // a restart can close the same talk again
        if lines.last() != Some(&line) {
            lines.push(line);
            let from = lines.len().saturating_sub(50);
            let _ = fs::write(path, lines[from..].join("\n"));
        }
    }

    fn earlier_talks(&self) -> String {
        let all = fs::read_to_string(self.main_dir.join(TALKS)).unwrap_or_default();
        let lines: Vec<&str> = all.lines().collect();
        if lines.is_empty() {
            return String::new();
        }
        let last = lines[lines.len().saturating_sub(5)..].join("\n");
        format!("Earlier talks, background only (full messages in {}):\n{last}\n\n", self.main_dir.join("main-chat.json").display())
    }

    fn message_id(&mut self) -> u64 {
        self.next_msg_id += 1;
        self.next_msg_id - 1
    }

    fn save_chat(&self) {
        let start = self.chat.len().saturating_sub(120);
        let opens = self.chat.iter().find(|m| m.id >= self.talk_from).map(|m| m.id).filter(|_| self.talk_from > 0);
        let data: Vec<Value> = self.chat[start..]
            .iter()
            .map(|m| {
                let role = match m.role {
                    MsgRole::You => "you",
                    MsgRole::Desk => "desk",
                    MsgRole::System => "system",
                };
                json!({"role": role, "sender": m.sender, "text": m.text, "new": Some(m.id) == opens})
            })
            .collect();
        let _ = fs::write(self.main_dir.join("main-chat.json"), serde_json::to_string_pretty(&data).unwrap_or_default());
    }

    pub fn push_chat(&mut self, role: MsgRole, sender: &str, text: &str) {
        let clean = text.trim();
        if clean.is_empty() {
            return;
        }
        // reminders do not count as talking, so they never keep an old talk open
        if role != MsgRole::System {
            if role == MsgRole::You && self.quiet_for_long() {
                self.new_chat();
            }
            self.talked = std::time::SystemTime::now();
        }
        let id = self.message_id();
        self.chat.push(ChatMsg { id, role, sender: sender.into(), text: clean.into() });
        self.save_chat();
    }

    /// The status files and the DropPoint folder, read once a second
    pub fn refresh(&mut self) {
        self.cards = crate::board::load_cards(&crate::board::status_dir(&self.data_dir));
        self.files = self.droppoint_files();
    }

    pub fn tick(&mut self) {
        self.refresh();
        if self.timer.tick() {
            platform::chime();
            self.status_line = "Focus time is over".into();
            self.push_chat(MsgRole::System, "Timer", "Focus time is over.");
        }
        self.speak_first();
        self.night_tick();
    }

    /// What is due or changed, said once and remembered across restarts
    fn speak_first(&mut self) {
        let [y, m, d, hour, minute, _] = chat::local();
        let now = format!("{y:04}-{m:02}-{d:02} {hour:02}:{minute:02}");
        let file = self.data_dir.join("main").join("said.txt");
        let said = fs::read_to_string(&file).unwrap_or_default().lines().map(String::from).collect();
        let due = crate::speak::due(&self.desk, &now, &said);
        let mut lines = self.watch.sessions(&self.cards, unix_now());
        if !due.is_empty() {
            let mut all: Vec<&str> = said.iter().map(String::as_str).chain(due.iter().map(|l| l.0.as_str())).collect();
            all.sort_unstable();
            let _ = fs::create_dir_all(self.data_dir.join("main"));
            // not remembered means said again every second, so say nothing then
            if fs::write(&file, all.join("\n")).is_ok() {
                lines.extend(due.iter().map(|l| l.1.clone()));
            }
        }
        if !lines.is_empty() && !self.offline {
            platform::chime();
        }
        for line in lines {
            self.push_chat(MsgRole::System, ZWAKE, &line);
        }
    }

    /// Something still runs that closing the window must not kill
    pub fn busy(&self) -> bool {
        self.desk_turn.is_some() || !self.room_jobs.is_empty()
    }

    fn item_text(&self, list: List, i: usize) -> Option<&str> {
        let d = &self.desk;
        match list {
            List::Plan => d.plans.get(i).map(|x| x.text.as_str()),
            List::Week => d.week_goals.get(i).map(|x| x.text.as_str()),
            List::Event => d.events.get(i).map(|x| x.title.as_str()),
            List::Task => d.tasks.get(i).map(|x| x.text.as_str()),
            List::Reminder => d.reminders.get(i).map(|x| x.text.as_str()),
            List::Study => d.study_items.get(i).map(|x| x.topic.as_str()),
            List::Room => d.rooms.get(i).map(|x| x.name.as_str()),
        }
    }

    /// The desk may have changed the list since the page drew it, so the text must still match
    pub fn is_item(&self, list: List, i: usize, text: &str) -> bool {
        self.item_text(list, i) == Some(text)
    }

    pub fn toggle(&mut self, list: List, i: usize) {
        let d = &mut self.desk;
        match list {
            List::Plan => d.plans[i].done ^= true,
            List::Week => d.week_goals[i].done ^= true,
            List::Task => d.tasks[i].state = d.tasks[i].state.next(),
            List::Reminder => d.reminders[i].done ^= true,
            List::Study => d.study_items[i].done ^= true,
            List::Event | List::Room => return,
        }
        self.save_desk();
    }

    pub fn delete(&mut self, list: List, i: usize) {
        let before = self.desk.clone();
        let d = &mut self.desk;
        match list {
            List::Plan => drop(d.plans.remove(i)),
            List::Week => drop(d.week_goals.remove(i)),
            List::Event => drop(d.events.remove(i)),
            List::Task => drop(d.tasks.remove(i)),
            List::Reminder => drop(d.reminders.remove(i)),
            List::Study => drop(d.study_items.remove(i)),
            List::Room => drop(d.rooms.remove(i)),
        }
        self.save_desk();
        self.undo = Some(before);
    }

    pub fn undo_delete(&mut self) {
        if let Some(before) = self.undo.take() {
            self.desk = before;
            self.save_desk();
        }
    }

    /// `text` is the item, `when` its date, time or day, `extra` a note, a folder or a source
    pub fn add(&mut self, list: List, text: &str, date: &str, time: &str, extra: &str) {
        let (text, date, time, extra) = (text.trim().to_string(), date.trim().to_string(), time.trim().to_string(), extra.trim().to_string());
        if text.is_empty() {
            return;
        }
        let day = if date.is_empty() { desk::today_ymd() } else { date.clone() };
        let d = &mut self.desk;
        match list {
            List::Plan => d.plans.push(PlanItem { date: day, slot: time, text, done: false }),
            List::Week => d.week_goals.push(WeekGoal { text, done: false }),
            List::Event => d.events.push(CalEvent { date: day, time, title: text, source: "Main".into() }),
            List::Task => d.tasks.push(TaskItem { text, note: extra, state: TaskState::Empty }),
            List::Reminder => d.reminders.push(ReminderItem { when: format!("{date} {time}").trim().into(), text, done: false }),
            List::Study => d.study_items.push(StudyItem { topic: text, room: String::new(), notes: extra, done: false }),
            List::Room => {
                let path = extra.trim_matches('"').to_string();
                if !Path::new(&path).is_dir() {
                    self.status_line = "That folder does not exist".into();
                    return;
                }
                match d.rooms.iter_mut().find(|r| r.name.eq_ignore_ascii_case(&text)) {
                    Some(room) => room.path = path,
                    None => d.rooms.push(RoomItem { name: text, path, status: String::new() }),
                }
            }
        }
        self.save_desk();
    }

    pub fn add_calendar(&mut self, url: &str) {
        let url = url.trim();
        if !desk::valid_ics_url(url) {
            self.status_line = "That is not a calendar link, it should start with https://".into();
        } else if !self.desk.cal_urls.iter().any(|u| u == url) {
            self.desk.cal_urls.push(url.into());
            self.save_desk();
            self.sync_calendars();
        }
    }

    pub fn droppoint_files(&self) -> Vec<String> {
        let mut files: Vec<String> = fs::read_dir(self.workspace.join("DropPoint"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        files.sort();
        files
    }

    /// Files are copied into DropPoint on their own thread, a folder becomes a project
    pub fn drop_paths(&mut self, paths: Vec<PathBuf>) {
        let (folders, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.is_dir());
        for folder in folders {
            let name = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned());
            self.add(List::Room, &name, "", "", &folder.display().to_string());
            self.push_chat(MsgRole::System, ZWAKE, &format!("{name} is now one of your projects."));
        }
        if files.is_empty() {
            return;
        }
        let (tx, wake, workspace) = (self.tx.clone(), self.wake_cb.clone(), self.workspace.clone());
        thread::spawn(move || {
            let done = files.into_iter().map(|f| (f.clone(), desk::copy_to_droppoint(&workspace, &f))).collect();
            let _ = tx.send(AppMsg::Dropped(done));
            wake();
        });
    }

    pub fn sync_calendars(&mut self) {
        if self.desk.cal_urls.is_empty() {
            self.status_line = "Add a calendar link first, in Settings".into();
            return;
        }
        if self.cal_syncing || self.offline {
            return;
        }
        self.cal_syncing = true;
        self.status_line = "Syncing your calendar".into();
        let urls = self.desk.cal_urls.clone();
        let tx = self.tx.clone();
        let wake = self.wake_cb.clone();
        thread::spawn(move || {
            let res = desk::sync_feeds(&urls);
            let _ = tx.send(AppMsg::CalSynced(res));
            wake();
        });
    }

    pub fn open_room_in_terminal(&mut self, idx: usize) {
        let Some(room) = self.desk.rooms.get(idx).cloned() else { return };
        self.open_folder_in_zwake(&room.path, &room.name);
    }

    pub fn open_folder_in_zwake(&mut self, folder: &str, name: &str) {
        if self.offline {
            self.status_line = format!("Would open {name}");
            return;
        }
        let me = std::env::current_exe().unwrap_or_default();
        // desk::launch_room would start this window's own exe inside the terminal, the room needs the Zwake one
        let opened = match (desk::find_app_exe(&me, "Azaro Terminal"), desk::find_app_exe(&me, "Azaro Zwake Code")) {
            (Some(terminal), Some(zwake)) => desk::launch_room_command(&terminal, &zwake, Path::new(folder)).and_then(|mut c| c.spawn().map_err(|e| e.to_string())),
            (None, _) => Err("Azaro Terminal is not installed".into()),
            (_, None) => Err("Azaro Zwake Code is not installed".into()),
        };
        self.status_line = match opened {
            Ok(_) => format!("Opened {name} in Azaro Terminal"),
            Err(e) => format!("Could not open {name}: {e}"),
        };
    }

    /// What Enter does with the text in the box
    pub fn send_input(&mut self, raw: &str) {
        let text = raw.trim().to_string();
        if text.is_empty() {
            return;
        }
        // said inside a room's own chat: never an answer to another room's question
        if self.room_of(&text).is_some() {
            return self.send_to_desk(&text);
        }
        let word = text.to_ascii_lowercase();
        let yes = matches!(word.as_str(), "y" | "yes" | "allow" | "ok" | "go");
        let no = matches!(word.as_str(), "n" | "no" | "deny");
        match self.gates.first() {
            Some((id, _, PendingGate::Product { .. })) => return self.answer_gate(*id, Some(text)),
            // only a clear yes or no answers a permission, anything else is a normal message
            Some((id, _, PendingGate::Approval { .. })) if yes || no => return self.answer_gate(*id, yes.then_some(text)),
            _ => {}
        }
        if !self.pending_runs.is_empty() {
            if yes || no {
                return self.plan_answer(yes);
            }
            // any other message is a new talk, the old plan is dropped
            self.pending_runs.clear();
        }
        if text.strip_prefix('/').is_some_and(|rest| self.handle_slash(rest)) || self.action(&text) {
            return;
        }
        self.send_to_desk(&text);
    }

    /// Words from the phone only ever talk: no slash commands, and no shortcuts that open things
    pub fn send_from_phone(&mut self, text: &str) {
        self.pending_runs.clear();
        self.send_to_desk(text.trim());
    }

    /// The room a message from a room's own chat names, `About <room>: ...`
    fn room_of(&self, text: &str) -> Option<String> {
        let said = text.strip_prefix("About ")?;
        self.desk.rooms.iter().find(|r| said.strip_prefix(r.name.as_str()).is_some_and(|rest| rest.starts_with(": "))).map(|r| r.name.clone())
    }

    /// The Yes and No on the plan: yes starts every job, no asks the desk what to change
    pub fn plan_answer(&mut self, yes: bool) {
        if self.pending_runs.is_empty() {
            return;
        }
                let jobs = std::mem::take(&mut self.pending_runs);
        if yes {
            self.push_chat(MsgRole::You, "You", "Yes, start");
            for (room, goal) in jobs {
                match goal.strip_prefix(CHECK) {
                    Some(goal) => match self.check_target(&room, goal) {
                        Ok((folder, goal)) => self.start_check(folder, goal),
                        Err(why) => self.push_chat(MsgRole::System, ZWAKE, &why),
                    },
                    None => {
                        self.start_room_run(&room, &goal);
                    }
                }
            }
        } else {
            self.push_chat(MsgRole::You, "You", "No");
            self.ask_desk("Eng.Awni said no to that plan. Ask what to change, then make a new plan.".into());
        }
    }

    fn handle_slash(&mut self, rest: &str) -> bool {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim();
        match cmd.as_str() {
            "model" => {
                self.push_chat(MsgRole::You, "You", &format!("/{rest}"));
                let said = self.model_command(arg).unwrap_or_else(|why| why);
                self.push_chat(MsgRole::System, ZWAKE, &said);
                true
            }
            "help" => {
                self.push_chat(MsgRole::System, ZWAKE, HELP);
                true
            }
            "check" => {
                self.push_chat(MsgRole::You, "You", &format!("/check {arg}"));
                match self.check_job(arg) {
                    Ok((folder, goal)) => self.start_check(folder, goal),
                    Err(why) => self.push_chat(MsgRole::System, ZWAKE, &why),
                }
                true
            }
            "sync" => {
                self.sync_calendars();
                true
            }
            "clear" => {
                self.chat.clear();
                self.save_chat();
                true
            }
            "timer" => {
                if let Ok(mins) = arg.parse::<u64>() {
                    self.timer.set_minutes(mins);
                } else {
                    self.timer.toggle();
                }
                true
            }
            "drop" if !arg.is_empty() => {
                self.drop_paths(desk::detect_dropped_files(arg));
                true
            }
            "drop" => {
                self.push_chat(MsgRole::System, ZWAKE, "Say which file: /drop <path>");
                true
            }
            word if let Some(said) = self.command(word, arg) => {
                self.push_chat(MsgRole::You, "You", &format!("/{rest}"));
                let said = said.unwrap_or_else(|why| why);
                self.push_chat(MsgRole::System, ZWAKE, &said);
                true
            }
            // a mistyped or terminal-only command is answered here, a model could only guess at it
            word if word.chars().all(|c| c.is_ascii_alphabetic()) => {
                self.push_chat(MsgRole::System, ZWAKE, &format!("There is no /{word} here.\n{HELP}"));
                true
            }
            _ => false,
        }
    }

    /// `/model` lists each room's agents, `/model <room> [agent] <model>` changes one
    fn model_command(&self, arg: &str) -> Result<String, String> {
        let words: Vec<&str> = arg.split_whitespace().collect();
        let open = |room: &RoomItem| Store::open(Path::new(&room.path), &self.data_dir).map_err(|e| format!("Can't open {}: {e}", room.name));
        let working = |team: &[Member]| team.iter().filter(|m| m.last && !m.banned && !m.muted).map(|m| m.name.clone()).collect::<Vec<_>>();
        let Some(&room_name) = words.first() else {
            let mut lines = vec!["Who works in each room. Change one with /model <room> <agent> <model>".to_string()];
            for room in self.desk.rooms.iter().filter(|r| Path::new(&r.path).is_dir()) {
                let team = open(room)?.team();
                let agents: Vec<String> = team.iter().filter(|m| working(&team).contains(&m.name)).map(|m| format!("{} on {}", m.name, m.model.as_deref().unwrap_or(m.kind.name()))).collect();
                lines.push(format!("{}: {}", room.name, if agents.is_empty() { "a new team next run".to_string() } else { agents.join(", ") }));
            }
            return Ok(lines.join("\n"));
        };
        let room = self.desk.rooms.iter().find(|r| r.name.eq_ignore_ascii_case(room_name) && Path::new(&r.path).is_dir()).ok_or_else(|| format!("There is no room called {room_name}. Type /model to see them"))?;
        let store = open(room)?;
        let mut team = store.team();
        let names = working(&team);
        let (agent, model) = match words[1..] {
            [model] if names.len() == 1 => (names[0].clone(), model),
            [agent, model] => (agent.to_string(), model),
            _ => return Err(format!("Say which agent and model: /model {} <agent> <model>. Agents: {}", room.name, names.join(", "))),
        };
        if !crate::commands::known_model(model) {
            return Err(format!("I don't know the model {model}. Use sonnet, opus, haiku, gemini, or a full model name"));
        }
        let member = team.iter_mut().find(|m| m.name.eq_ignore_ascii_case(&agent)).ok_or_else(|| format!("{} has no agent called {agent}", room.name))?;
        let kind = if model == "default" { member.kind } else { Kind::of_model(model) };
        member.set_program(kind, team::real_model(model).map(String::from));
        store.save_team(&team::to_json(&team)).map_err(|e| format!("Could not save: {e}"))?;
        Ok(format!("{agent} in {} is on {model} from the next run", room.name))
    }

    /// `/check <folder or project> <what you want to know>`, quotes around a folder with spaces
    fn check_job(&self, arg: &str) -> Result<(PathBuf, String), String> {
        let (name, goal) = match arg.strip_prefix('"').and_then(|r| r.split_once('"')) {
            Some((name, goal)) => (name, goal),
            None => arg.split_once(char::is_whitespace).unwrap_or((arg, "")),
        };
        self.check_target(name, goal)
    }

    fn check_target(&self, name: &str, goal: &str) -> Result<(PathBuf, String), String> {
        let folder = self.desk.rooms.iter().find(|r| r.name.eq_ignore_ascii_case(name)).map_or_else(|| PathBuf::from(name), |r| PathBuf::from(&r.path));
        if name.is_empty() || !folder.is_dir() {
            return Err("Say which folder or project: /check \"D:\\Uni\\Y3S1\" what is missing".into());
        }
        if azaro_zwake::job::parts_of(&folder).is_empty() {
            return Err(format!("{} has no files to read", folder.display()));
        }
        let goal = goal.trim();
        Ok((folder, if goal.is_empty() { "Check what is done and what is missing".into() } else { goal.into() }))
    }

    /// The Foreman runs as its own process, so it carries on if this window closes
    fn start_check(&mut self, folder: PathBuf, goal: String) {
        let exe = desk::find_app_exe(&std::env::current_exe().unwrap_or_default(), "Azaro Zwake Code");
        let Some(exe) = exe else {
            return self.push_chat(MsgRole::System, ZWAKE, "Azaro Zwake Code.exe is missing, so I can't start the Foreman");
        };
        self.push_chat(MsgRole::System, ZWAKE, &format!("Started a Foreman on {}. Operations shows it, I'll tell you when the report is ready. It only reads", folder.display()));
        let (tx, wake) = (self.tx.clone(), self.wake_cb.clone());
        thread::spawn(move || {
            let done = azaro_zwake::link::new_hidden(exe).arg("foreman").arg(&folder).arg(&goal).output();
            let line = match done {
                Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
                Ok(out) => format!("The Foreman stopped: {}", String::from_utf8_lossy(&out.stderr).trim()),
                Err(e) => format!("The Foreman did not start: {e}"),
            };
            let _ = tx.send(AppMsg::Note(line));
            wake();
        });
    }

    /// None is no to a permission, and skip to a question
    pub fn answer_gate(&mut self, id: u64, answer: Option<String>) {
        let Some(pos) = self.gates.iter().position(|(g, ..)| *g == id) else { return };
        match self.gates.remove(pos).2 {
            PendingGate::Approval { reply, .. } => {
                let _ = reply.send(answer.is_some());
            }
            PendingGate::Product { reply, .. } => {
                self.push_chat(MsgRole::You, "You", answer.as_deref().unwrap_or("Skipped"));
                let _ = reply.send(answer);
            }
        }
    }

    /// "Allow for this job": yes now, and no more asking about this kind until the job ends
    pub fn allow_for_job(&mut self, id: u64) {
        let key = self.gates.iter().find(|(g, ..)| *g == id).and_then(|(_, job, gate)| match gate {
            PendingGate::Approval { name, details, .. } => Some((*job, allow_key(name, details)?)),
            PendingGate::Product { .. } => None,
        });
        if let Some(key) = key {
            self.allowed_more.insert(key);
            self.answer_gate(id, Some("yes".into()));
        }
    }

    /// Stops the answer being written, jobs keep running
    pub fn stop_turn(&mut self) {
        let Some(turn) = self.desk_turn.take() else { return };
        halt(&turn.stop, &turn.cancel);
        self.queued.clear();
        self.gates.retain(|(_, j, _)| *j != DESK);
        let said = readable(&turn.draft, false);
        self.push_chat(MsgRole::Desk, ZWAKE, &said);
        self.push_chat(MsgRole::System, ZWAKE, "Stopped.");
    }

    pub fn stop_job(&mut self, id: u64) {
        let Some(job) = self.room_jobs.iter_mut().find(|j| j.id == id) else { return };
        halt(&job.stop, &job.cancel);
        job.stage = "STOPPING".into();
        // dropping the question answers it with no, so the job does not wait for you to end
        self.gates.retain(|(_, j, _)| *j != id);
        if self.offline {
            self.handle_room_event(id, RoomEvent::Finished { confirmed: false, summary: "stopped".into(), stopped: true });
        }
    }

    pub fn stop_everything(&mut self) {
        self.stop_turn();
        for id in self.room_jobs.iter().map(|j| j.id).collect::<Vec<_>>() {
            self.stop_job(id);
        }
    }

    pub fn send_command(&mut self, name: &str, command: &'static str) {
        match registry::write_control(&self.data_dir, name, command) {
            Ok(_) => {
                self.sent.insert(name.into(), SentCommand { command, at: unix_now() });
            }
            Err(e) => self.status_line = format!("Could not reach {name}: {e}"),
        }
    }

    pub fn undo_job(&mut self, id: u64) {
        let Some(job) = self.finished.iter_mut().find(|j| j.id == id) else { return };
        let Some(before) = self.befores.get(&id) else { return };
        if self.room_jobs.iter().any(|j| j.room_name == job.room_name) {
            self.status_line = format!("{} is working, stop it before undoing", job.room_name);
            return;
        }
        match crate::proof::undo(before) {
            Ok(n) => {
                job.proof["undo"] = false.into();
                job.proof["undone"] = true.into();
                let said = format!("Undid the last job: {n} files are as they were before it");
                let room = job.room_name.clone();
                self.push_chat(MsgRole::System, &room, &said);
            }
            Err(e) => self.status_line = format!("Not undone: {e}"),
        }
    }

    /// Runs a finished job again with the same goal
    pub fn go_again(&mut self, id: u64) {
        let Some(pos) = self.finished.iter().position(|j| j.id == id) else { return };
        let (room, goal) = (self.finished[pos].room_name.clone(), self.finished[pos].goal.clone());
        if self.start_room_run(&room, &goal) {
            self.finished.remove(pos);
        }
    }

    /// Takes a card away. A live session writes its file again in 5 seconds, so only a silent one can go
    pub fn clear_card(&mut self, name: &str) {
        if self.cards.iter().any(|c| c.name == name && c.quiet_secs(unix_now()) > QUIET_SECS) {
            let _ = fs::remove_file(crate::board::status_dir(&self.data_dir).join(name));
            self.refresh();
        }
    }

    pub fn send_to_desk(&mut self, user_text: &str) {
        self.push_chat(MsgRole::You, "You", user_text);
        self.ask_desk(user_text.to_string());
    }

    fn ask_desk(&mut self, prompt: String) {
        if self.desk_turn.is_some() {
            self.queued.push(prompt);
        } else {
            self.launch_desk_prompt(prompt, false);
        }
    }

    fn launch_desk_prompt(&mut self, user_prompt: String, is_wake: bool) {
        let today = desk::today_ymd();
        let mut brief = desk::briefing(&self.desk, &self.workspace, &today);
        if let Some(store) = &self.store {
            brief.push_str(&format!("\nHis general rules (ZWAKE.md):\n{}", store.zwake_core()));
        }
        let picked = self.auto_models().then(|| crate::brain::choose(&user_prompt, self.claude_week(), false).0.to_string());
        let history: String = self
            .chat
            .iter()
            .rev()
            .take_while(|m| m.id >= self.talk_from)
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|m| format!("{}: {}", m.sender, m.text))
            .collect::<Vec<_>>()
            .join("\n");
        let earlier = self.earlier_talks();
        let full_prompt = if is_wake {
            format!("<zwake>\n{brief}\n{CHECK_RULES}\n{DO_RULES}\n</zwake>\n\n{user_prompt}")
        } else {
            format!("<zwake>\n{brief}\n{CHECK_RULES}\n{DO_RULES}\n</zwake>\n\n{earlier}Recent conversation:\n{history}\n\nEng.Awni says: {user_prompt}")
        };
        let about = self.room_of(&user_prompt);
        let full_prompt = match &about {
            Some(room) => format!("{full_prompt}\n\nHe is in the {room} room's own chat: talk about {room} only"),
            None => full_prompt,
        };
        let free = user_prompt.to_lowercase().starts_with("you do it");
        let team_wanted = user_prompt.to_lowercase().starts_with("team:");
        let full_prompt = if team_wanted { format!("{full_prompt}\n\nHe wants a team for this one: do not do it yourself, propose it with RUN:") } else { full_prompt };
        let stop = Stopper::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let turn = self.next_turn_id;
        self.next_turn_id += 1;
        self.desk_turn = Some(DeskTurn {
            id: turn,
            started: unix_now(),
            stop: stop.clone(),
            cancel: cancel.clone(),
            draft: String::new(),
            activity: String::new(),
            asked: user_prompt.clone(),
            about,
        });

        if self.offline {
            return;
        }
        let tx = self.tx.clone();
        let wake = self.wake_cb.clone();
        let store_opt = self.store.as_ref().map(|s| s.data.clone());
        let ws = self.workspace.clone();
        thread::spawn(move || {
            let route = match &store_opt {
                Some(data) => route_within(ws.clone(), data.clone(), LIMITS_CAP),
                None => vec![(Kind::Gemini, None, "gemini")],
            };
            let mut last_err = String::from("No provider succeeded");
            for (kind, model, _) in route {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let (ltx, lrx) = channel();
                let link = Link { who: "desk".into(), tx: ltx };
                let job = Job {
                    prompt: full_prompt.clone(),
                    model: if kind == Kind::Claude { picked.clone().or(model) } else { model },
                    session: None,
                    effort: (kind == Kind::Claude).then_some("low"),
                    mcp: false,
                    read_only: false,
                    cwd: Some(ws.clone()),
                    stop: stop.clone(),
                    system: None,
                };
                let stopper = stop.clone();
                let handle = thread::spawn(move || match kind {
                    Kind::Claude => claude::turn(job, &link),
                    Kind::Gemini => gemini::turn(job, &link),
                    Kind::Codex => Err(std::io::Error::other("codex not wired")),
                });
                let mut reply = String::new();
                let mut err_note = None;
                let mut meter = Meter { free, ..Default::default() };
                let too_big = loop {
                    let ev = match lrx.recv_timeout(Duration::from_secs(1)) {
                        Ok(Msg::From(_, ev)) => ev,
                        Err(RecvTimeoutError::Timeout) => match meter.too_long() {
                            Some(why) => break Some(why),
                            None => continue,
                        },
                        Ok(_) => continue,
                        Err(RecvTimeoutError::Disconnected) => break None,
                    };
                    if !matches!(ev, Event::Tool { .. } | Event::Ask { .. }) {
                        meter.settled();
                    }
                    match ev {
                        Event::Say(s) => {
                            if !reply.is_empty() && !reply.ends_with('\n') {
                                reply.push('\n');
                            }
                            reply.push_str(&s);
                            let _ = tx.send(AppMsg::DeskTurnChunk(turn, format!("\n{s}")));
                            wake();
                        }
                        Event::Chunk(c) => {
                            reply.push_str(&c);
                            let _ = tx.send(AppMsg::DeskTurnChunk(turn, c));
                            wake();
                        }
                        Event::Tool { label: t, .. } => {
                            if let Some(why) = meter.step(&t) {
                                break Some(why);
                            }
                            let _ = tx.send(AppMsg::DeskTurnTool(turn, hq::short(&t)));
                            wake();
                        }
                        Event::Ask { name, input, looks, reply: answer } => {
                            // the file limit counts every change, asked about or not
                            if !looks
                                && !matches!(name.as_str(), "Read" | "Glob" | "Grep")
                                && let Some(why) = meter.change(&input)
                            {
                                let _ = answer.send(false);
                                break Some(why);
                            }
                            if !crate::limits::needs_him(&name, &input, looks) {
                                let _ = answer.send(true);
                                continue;
                            }
                            let (ask, got) = channel();
                            let _ = tx.send(AppMsg::DeskAsk { turn, name, details: crate::limits::details(&input), reply: ask });
                            wake();
                            let _ = answer.send(got.recv().unwrap_or(false));
                            meter.answered();
                        }
                        Event::Limits(ls) if kind == Kind::Claude => {
                            if let (Some(data), Some(week)) = (&store_opt, ls.iter().find(|l| l.label == "week"))
                                && let Ok(st) = Store::open(&ws, data)
                            {
                                let mut limiter = st.limiter();
                                let _ = limiter.read(100 - week.left.min(100), week.resets, &chat::stamp());
                                let _ = st.save_limiter(&limiter);
                            }
                        }
                        Event::Note(n) if n.starts_with("turn ended with an error") => err_note = Some(n),
                        _ => {}
                    }
                };
                if let Some(why) = too_big {
                    stopper.stop();
                    let _ = handle.join();
                    let _ = tx.send(AppMsg::DeskTooBig { turn, why, steps: meter.steps, files: meter.files, said: reply });
                    wake();
                    return;
                }
                match handle.join() {
                    Ok(Ok(())) if err_note.is_none() && !reply.trim().is_empty() => {
                        let _ = tx.send(AppMsg::DeskTurnDone { turn, reply: Ok(reply) });
                        wake();
                        return;
                    }
                    Ok(Ok(())) => last_err = err_note.unwrap_or_else(|| "empty reply".into()),
                    Ok(Err(e)) => last_err = e.to_string(),
                    Err(_) => last_err = "turn panicked".into(),
                }
            }
            let _ = tx.send(AppMsg::DeskTurnDone { turn, reply: Err(last_err) });
            wake();
        });
    }

    /// true when the job started
    pub fn start_room_run(&mut self, room_query: &str, goal: &str) -> bool {
        let q = room_query.trim().to_ascii_lowercase();
        let found = self
            .desk
            .rooms
            .iter()
            .find(|r| r.name.to_ascii_lowercase() == q)
            .or_else(|| self.desk.rooms.iter().find(|r| r.name.to_ascii_lowercase().contains(&q)))
            .cloned();
        let Some(room) = found else {
            self.push_chat(MsgRole::System, ZWAKE, &format!("I do not know a project called {room_query}. Add it in Projects first."));
            return false;
        };
        let room_path = PathBuf::from(&room.path);
        if !room_path.is_dir() {
            self.push_chat(MsgRole::System, ZWAKE, &format!("The folder is gone: {}", room_path.display()));
            return false;
        }
        if self.room_jobs.iter().any(|j| j.room_name.eq_ignore_ascii_case(&room.name)) {
            self.push_chat(MsgRole::System, ZWAKE, &format!("{} already has a job running", room.name));
            return false;
        }
        let id = self.next_job_id;
        self.next_job_id += 1;
        if let Some(r) = self.desk.rooms.iter_mut().find(|r| r.name == room.name) {
            r.status = "running".into();
            self.save_desk();
        }
        let stop = Stopper::default();
        let cancel = Arc::new(AtomicBool::new(false));
        if !self.offline {
            let (ztx, zrx) = channel();
            let mut cfg = RoomJobConfig::from_main(id, room.name.clone(), room_path, self.data_dir.clone(), goal.to_string(), stop.clone(), cancel.clone(), ztx);
            cfg.checks = self.workspace.join("checks");
            if self.auto_models() {
                let coursework = cfg.room_path.join("AB").is_dir();
                let (model, why) = crate::brain::choose(goal, self.claude_week(), coursework);
                cfg.claude_model = Some(model.into());
                self.push_chat(MsgRole::System, &room.name, &format!("I put this team on {model}: {why}"));
            }
            let saved = self.tx.clone();
            let folder = cfg.room_path.clone();
            thread::spawn(move || {
                let _ = saved.send(AppMsg::Saved(id, crate::proof::take(&folder)));
                room_run::spawn(cfg);
            });
            let tx = self.tx.clone();
            let wake = self.wake_cb.clone();
            thread::spawn(move || {
                while let Ok(msg) = zrx.recv() {
                    let _ = tx.send(AppMsg::Zwake(msg));
                    wake();
                }
            });
        }
        self.room_jobs.push(ActiveRoomJob {
            id,
            room_name: room.name.clone(),
            goal: goal.to_string(),
            stage: "STARTING".into(),
            stop,
            cancel,
            started: unix_now(),
            log: vec![(unix_now(), "Started".into())],
            answered: 0,
        });
        self.push_chat(MsgRole::System, &room.name, &format!("Started: {goal}"));
        true
    }

    pub fn drain_messages(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                AppMsg::DeskTurnChunk(turn, c) => {
                    if let Some(t) = self.desk_turn.as_mut().filter(|t| t.id == turn) {
                        t.draft.push_str(&c);
                    }
                }
                AppMsg::DeskTurnTool(turn, tool) => {
                    if let Some(t) = self.desk_turn.as_mut().filter(|t| t.id == turn) {
                        t.activity = tool;
                    }
                }
                AppMsg::DeskAsk { turn, name, details, reply } => {
                    // a stopped turn's question is dropped, which answers it with no
                    if self.desk_turn.as_ref().is_some_and(|t| t.id == turn) {
                        self.ask_you(DESK, PendingGate::Approval { room: ZWAKE.into(), who: ZWAKE.into(), name, details, reply });
                    }
                }
                AppMsg::DeskTooBig { turn, why, steps, files, said } => {
                    if self.desk_turn.as_ref().is_none_or(|t| t.id != turn) {
                        continue;
                    }
                    let asked = self.desk_turn.take().map(|t| t.asked).unwrap_or_default();
                    self.gates.retain(|(_, j, _)| *j != DESK);
                    self.hand_over(why, &asked, &steps, &files, &said);
                    if !self.queued.is_empty() {
                        let next = std::mem::take(&mut self.queued).join("\n\n");
                        self.launch_desk_prompt(next, false);
                    }
                }
                AppMsg::DeskTurnDone { turn, reply } => {
                    if self.desk_turn.as_ref().is_none_or(|t| t.id != turn) {
                        continue;
                    }
                    let about = self.desk_turn.take().and_then(|t| t.about);
                    let first = self.chat.len();
                    self.finish_turn(reply);
                    self.tag(first, about);
                    if !self.queued.is_empty() {
                        let next = std::mem::take(&mut self.queued).join("\n\n");
                        self.launch_desk_prompt(next, false);
                    }
                }
                AppMsg::Note(line) => self.push_chat(MsgRole::System, ZWAKE, &line),
                AppMsg::Limits(found) => self.limits = found,
                AppMsg::Doctor { report, problem } => {
                    self.push_chat(MsgRole::System, ZWAKE, &report);
                    if !problem.is_empty() && self.desk_turn.is_none() {
                        self.launch_desk_prompt(format!("Quick checks of Zwake and this laptop:\n{report}\n\nWhat he says is wrong: {problem}\nFind the cause and say what to do"), true);
                    }
                }
                AppMsg::Saved(id, before) => {
                    self.befores.insert(id, before);
                }
                AppMsg::Dropped(done) => {
                    self.files = self.droppoint_files();
                    let mut kept = Vec::new();
                    for (from, result) in done {
                        match result {
                            Ok(dest) => kept.push(dest.file_name().unwrap_or_default().to_string_lossy().into_owned()),
                            Err(e) => self.status_line = format!("Could not take {}: {e}", from.file_name().unwrap_or_default().to_string_lossy()),
                        }
                    }
                    self.attached.extend(kept);
                }
                AppMsg::CalSynced(res) => {
                    self.cal_syncing = false;
                    match res {
                        Ok(feeds) => {
                            // Keep manual events (source == "Main" or "") while refreshing ICS events
                            self.desk.events.retain(|e| e.source.is_empty() || e.source == "Main");
                            let count = feeds.len();
                            self.desk.events.extend(feeds);
                            self.save_desk();
                            self.status_line = format!("Calendar is up to date, {count} events");
                        }
                        Err(e) => {
                            self.status_line = e;
                        }
                    }
                }
                AppMsg::Zwake(Msg::From(_, Event::Room { id, event })) => {
                    self.handle_room_event(id, event);
                }
                AppMsg::Zwake(_) => {}
            }
        }
        changed
    }

    /// Puts Zwake's answers since `first` into that room's chat too
    fn tag(&mut self, first: usize, about: Option<String>) {
        let Some(room) = about else { return };
        for m in self.chat.iter_mut().skip(first).filter(|m| m.role != MsgRole::You) {
            m.sender = room.clone();
        }
        self.save_chat();
    }

    fn finish_turn(&mut self, reply: Result<String, String>) {
        let raw = match reply {
            Ok(raw) => raw,
            Err(e) => return self.push_chat(MsgRole::System, ZWAKE, &format!("I could not finish that: {e}")),
        };
        let outcome = desk::apply_reply(&raw, &mut self.desk, &self.workspace);
        if outcome.changed {
            self.save_desk();
        }
        self.push_chat(MsgRole::Desk, ZWAKE, &readable(&raw, false));
        for note in outcome.notes {
            self.push_chat(MsgRole::System, ZWAKE, &note);
        }
        if let Some(idx) = outcome.open_room.and_then(|room| self.desk.rooms.iter().position(|r| r.name.eq_ignore_ascii_case(&room))) {
            self.open_room_in_terminal(idx);
        }
        // work waits for your yes, nothing starts from the desk alone
        let mut jobs = outcome.run_jobs;
        jobs.extend(check_lines(&raw));
        if !jobs.is_empty() {
            self.pending_runs = jobs;
        }
    }

    /// A job too big for Zwake becomes a plan for the team whose folder it was in
    fn hand_over(&mut self, why: &str, asked: &str, steps: &[String], files: &[String], said: &str) {
        let low = |text: &str| text.to_lowercase().replace('\\', "/");
        let touched: Vec<String> = steps.iter().chain(files).map(|s| low(s)).chain([low(asked)]).collect();
        // the deepest room folder that holds what it was working on
        let room = self
            .desk
            .rooms
            .iter()
            .filter(|r| Path::new(&r.path).is_dir() && touched.iter().any(|t| t.contains(&low(&r.path))))
            .max_by_key(|r| r.path.len())
            .map(|r| r.name.clone());
        if !said.trim().is_empty() {
            self.push_chat(MsgRole::Desk, ZWAKE, &readable(said, false));
        }
        let looked: Vec<String> = steps.iter().take(10).map(|s| hq::short(s)).collect();
        match room {
            Some(room) => {
                self.push_chat(MsgRole::System, ZWAKE, &format!("I stopped: this needs {why}, so it is a team job. Say yes to give it to {room}"));
                self.pending_runs = vec![(room, format!("{asked}\nZwake already did this much, do not repeat it: {}", looked.join("; ")))];
            }
            None => self.push_chat(MsgRole::System, ZWAKE, &format!("I stopped: this needs {why}. Tell me which room should take it, or start with \"you do it:\"")),
        }
    }

    fn handle_room_event(&mut self, id: u64, event: RoomEvent) {
        let Some(pos) = self.room_jobs.iter().position(|j| j.id == id) else { return };
        let room_name = self.room_jobs[pos].room_name.clone();
        match event {
            RoomEvent::Stage(stage) => {
                let job = &mut self.room_jobs[pos];
                // a step that was already under way may still report after stop
                if job.stage != "STOPPING" {
                    job.stage = stage.clone();
                }
                job.log.push((unix_now(), stage));
            }
            RoomEvent::Doing(step) => {
                let log = &mut self.room_jobs[pos].log;
                log.push((unix_now(), step));
                if log.len() > STEPS_KEPT {
                    log.remove(0);
                }
            }
            RoomEvent::AskApproval { who, name, details, reply } => {
                self.room_jobs[pos].log.push((unix_now(), format!("{who} asked to use {name}")));
                // he already said yes to this kind of thing for this job
                if allow_key(&name, &details).is_some_and(|key| self.allowed_more.contains(&(id, key))) {
                    let _ = reply.send(true);
                    return;
                }
                self.ask_you(id, PendingGate::Approval { room: room_name, who, name, details, reply });
            }
            RoomEvent::AskProduct { who, question, reply } => {
                self.room_jobs[pos].log.push((unix_now(), format!("{who} asked: {question}")));
                let check_list = question.starts_with(azaro_zwake::room_run::CHECK_LIST);
                // nobody is up at night to read it
                if check_list && self.night.running == Some(id) {
                    let _ = reply.send(Some("a".into()));
                    return;
                }
                if !check_list && self.room_jobs[pos].answered < AUTO_ANSWERS {
                    self.room_jobs[pos].answered += 1;
                    self.push_chat(MsgRole::System, &room_name, "The team had a question. I told it to take its own recommended choice, you will see it in the report.");
                    let _ = reply.send(Some(AUTO_ANSWER.into()));
                    return;
                }
                self.push_chat(MsgRole::System, &room_name, &format!("{who} asks: {question}"));
                self.ask_you(id, PendingGate::Product { room: room_name, who, question, reply });
            }
            RoomEvent::Finished { confirmed, summary, stopped } => {
                let mut job = self.room_jobs.remove(pos);
                self.gates.retain(|(_, j, _)| *j != id);
                self.allowed_more.retain(|(j, _)| *j != id);
                if let Some(r) = self.desk.rooms.iter_mut().find(|r| r.name == job.room_name) {
                    r.status = if stopped {
                        "stopped".into()
                    } else if confirmed {
                        "done".into()
                    } else {
                        "needs you".into()
                    };
                    self.save_desk();
                }
                job.log.push((unix_now(), if stopped { "Stopped" } else if confirmed { "Finished" } else { "Ended, not confirmed" }.into()));
                let proof = self.befores.get(&id).map_or(Value::Null, |before| crate::proof::card(before, &job.room_name, &self.workspace.join("checks"), &job.goal, &summary, confirmed, stopped));
                self.finished.insert(
                    0,
                    FinishedJob {
                        proof,
                        id,
                        room_name: job.room_name.clone(),
                        goal: job.goal.clone(),
                        state: if stopped { "stopped" } else if confirmed { "done" } else { "waiting" },
                        summary: summary.clone(),
                        started: job.started,
                        ended: unix_now(),
                        log: job.log,
                    },
                );
                self.finished.truncate(FINISHED_KEPT);
                let proof = &self.finished[0].proof;
                let verdict = proof["verdict"].as_str().unwrap_or(if confirmed { "NOT CHECKED" } else { "NOT DONE" }).to_string();
                let files = proof["count"].as_u64().unwrap_or(0);
                // the night's jobs go in the brief, no model is woken for each
                if self.night_done(id, &verdict, files) {
                } else if stopped {
                    self.push_chat(MsgRole::System, &job.room_name, "Stopped.");
                } else {
                    let msg = desk::wake_prompt(&job.room_name, &job.goal, confirmed, &summary);
                    if self.desk_turn.is_none() && !self.offline {
                        self.launch_desk_prompt(msg, true);
                        if let Some(turn) = &mut self.desk_turn {
                            turn.about = Some(job.room_name.clone());
                        }
                    } else {
                        self.push_chat(MsgRole::System, &job.room_name, &summary);
                    }
                }
            }
        }
    }

    pub(crate) fn ask_you(&mut self, job: u64, gate: PendingGate) {
        self.gates.push((self.next_gate_id, job, gate));
        self.next_gate_id += 1;
    }
}

/// Killing a program's tree waits for taskkill, so it never runs on the window's thread
fn halt(stop: &Stopper, cancel: &AtomicBool) {
    cancel.store(true, Ordering::Relaxed);
    let stop = stop.clone();
    thread::spawn(move || stop.stop());
}

#[cfg(test)]
pub mod tests {
    #[test]
    fn a_room_chat_never_answers_another_rooms_question() {
        let root = std::env::temp_dir().join(format!("zwake-roomchat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("lab")).unwrap();
        let mut s = MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        s.command("room", &format!("lab {}", root.join("lab").display())).unwrap().unwrap();
        let (reply, asked) = std::sync::mpsc::channel();
        s.ask_you(1, PendingGate::Product { room: "uni".into(), who: "z".into(), question: "which?".into(), reply });
        s.send_input("About lab: what is left");
        assert!(asked.try_recv().is_err() && s.gates.len() == 1);
        assert_eq!(s.desk_turn.as_ref().unwrap().about.as_deref(), Some("lab"));
        let first = s.chat.len();
        s.push_chat(MsgRole::Desk, ZWAKE, "two things");
        s.tag(first, Some("lab".into()));
        assert_eq!(s.chat.last().unwrap().sender, "lab");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn model_changes_a_rooms_agent_and_an_unknown_command_never_reaches_a_model() {
        let root = std::env::temp_dir().join(format!("zwake-model-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let room = root.join("room");
        std::fs::create_dir_all(room.join(".zwake")).unwrap();
        std::fs::write(room.join(".zwake/settings.json"), r#"{"salah":{"kind":"claude","alive":true,"last":true,"model":"omni:x/y:free"}}"#).unwrap();
        let mut s = MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        s.desk.rooms.push(RoomItem { name: "Uni".into(), path: room.display().to_string(), status: String::new() });
        assert!(s.model_command("").unwrap().contains("salah on omni:x/y:free"));
        assert!(s.model_command("uni nonsense").is_err());
        s.model_command("uni sonnet").unwrap();
        assert!(s.model_command("").unwrap().contains("salah on sonnet"));
        assert!(s.handle_slash("models"), "answered here, not sent on");
        assert!(s.desk_turn.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn check_lines_become_read_only_jobs_that_wait_for_yes() {
        let jobs = check_lines("I will look. Right?\nCHECK: Uni => what is due\n  CHECK: D:\\x => y\nCHECK: => no\nCHECK: z => ");
        assert_eq!(jobs, [("Uni".to_string(), "check: what is due".to_string()), ("D:\\x".to_string(), "check: y".to_string())]);
        assert_eq!(readable("Right?\nCHECK: Uni => x", false).trim(), "Right?");
    }

    #[test]
    fn check_takes_a_quoted_folder_and_a_goal_and_refuses_an_empty_one() {
        let root = std::env::temp_dir().join(format!("zwake-check-{}", std::process::id()));
        let uni = root.join("my uni");
        std::fs::create_dir_all(uni.join("maths")).unwrap();
        std::fs::write(uni.join("maths/brief.md"), "x").unwrap();
        let s = MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        let (folder, goal) = s.check_job(&format!("\"{}\" what is due", uni.display())).unwrap();
        assert_eq!((folder, goal.as_str()), (uni.clone(), "what is due"));
        assert!(s.check_job(&format!("\"{}\"", uni.join("maths").display())).is_ok(), "only files: one agent");
        assert!(s.check_job(&format!("\"{}\"", root.join("nowhere").display())).is_err());
        assert!(s.check_job("").is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    use super::*;
    use std::sync::atomic::AtomicU32;

    /// An offline state in its own folder beside the test exe, so nothing real is touched and no model starts
    pub fn offline() -> MainState {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::current_exe().unwrap().parent().unwrap().join(format!("zwake-main-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let data = root.join("data");
        MainState::with_paths(data.clone(), data.join("main").join("workspace"), None, true, Arc::new(|| {}))
    }

    pub fn reopened(s: &MainState) -> MainState {
        MainState::with_paths(s.data_dir.clone(), s.workspace.clone(), None, true, Arc::new(|| {}))
    }

    pub fn with_room(s: &mut MainState, name: &str) {
        let folder = s.data_dir.join(name);
        fs::create_dir_all(&folder).unwrap();
        s.add(List::Room, name, "", "", &folder.display().to_string());
    }

    pub fn reply(s: &mut MainState, text: &str) {
        let turn = s.desk_turn.as_ref().unwrap().id;
        s.tx.send(AppMsg::DeskTurnDone { turn, reply: Ok(text.into()) }).unwrap();
        s.drain_messages();
    }

    pub fn room_event(s: &mut MainState, id: u64, event: RoomEvent) {
        s.tx.send(AppMsg::Zwake(Msg::From("room".into(), Event::Room { id, event }))).unwrap();
        s.drain_messages();
    }

    #[test]
    fn lists_are_saved_ticked_removed_and_undone() {
        let mut s = offline();
        s.add(List::Plan, "Submit the lab", "2026-12-22", "18:00", "");
        s.add(List::Week, "Finish Kastana", "", "", "");
        s.add(List::Task, "Review notes", "", "", "ch 2");
        s.add(List::Reminder, "Meeting", "2026-12-09", "09:00", "");
        s.add(List::Study, "OS", "", "", "scheduling");
        s.add(List::Event, "Exam", "2026-12-28", "09:00", "");
        s.add(List::Task, "   ", "", "", "");
        s.toggle(List::Plan, 0);
        s.toggle(List::Task, 0);
        let again = reopened(&s);
        assert!(again.desk.plans[0].done && again.desk.plans[0].slot == "18:00");
        assert_eq!((again.desk.tasks.len(), again.desk.tasks[0].state, again.desk.tasks[0].note.as_str()), (1, TaskState::Half, "ch 2"));
        assert_eq!(again.desk.reminders[0].when, "2026-12-09 09:00");
        assert_eq!((again.desk.week_goals.len(), again.desk.study_items.len(), again.desk.events.len()), (1, 1, 1));

        s.delete(List::Task, 0);
        assert!(reopened(&s).desk.tasks.is_empty());
        s.undo_delete();
        assert_eq!(reopened(&s).desk.tasks[0].text, "Review notes");
        s.delete(List::Task, 0);
        s.add(List::Week, "Something new", "", "", "");
        s.undo_delete();
        assert_eq!(s.desk.week_goals.len(), 2, "an old undo must not throw away newer changes");
    }

    #[test]
    fn a_reply_reads_like_a_person_wrote_it() {
        let raw = "I added it.\nTASK add: Check build | ci\n  RUN: uni => lab\nDone **now**";
        assert_eq!(readable(raw, false), "I added it.\nDone now");
        assert_eq!(readable("Hello\nTASK a", true), "Hello");
        assert_eq!(readable("Hello\nTASK a", false), "Hello\nTASK a");
    }

    #[test]
    fn work_waits_for_yes_and_no_asks_for_changes() {
        let mut s = offline();
        with_room(&mut s, "uni");
        s.send_input("do my lab");
        reply(&mut s, "You want the lab done, right?\nRUN: uni => finish lab 3");
        assert_eq!(s.pending_runs, vec![("uni".to_string(), "finish lab 3".to_string())]);
        assert!(s.room_jobs.is_empty(), "nothing starts before yes");
        s.send_input("no");
        assert!(s.pending_runs.is_empty() && s.room_jobs.is_empty() && s.desk_turn.is_some());
        reply(&mut s, "Then what?\nRUN: uni => finish lab 4");
        s.send_input("yes");
        assert_eq!((s.room_jobs.len(), s.room_jobs[0].goal.as_str()), (1, "finish lab 4"));
    }

    #[test]
    fn messages_sent_while_busy_wait_and_go_next_in_order() {
        let mut s = offline();
        for text in ["one", "two", "three"] {
            s.send_input(text);
        }
        assert_eq!(s.queued, ["two", "three"]);
        let said: Vec<_> = s.chat.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(said, ["one", "two", "three"], "all of them show at once");
        let first = s.desk_turn.as_ref().unwrap().id;
        reply(&mut s, "answer");
        assert!(s.queued.is_empty() && s.desk_turn.as_ref().unwrap().id != first);
    }

    #[test]
    fn the_last_words_of_a_stopped_turn_do_not_end_the_next_one() {
        let mut s = offline();
        s.send_input("one");
        let old = s.desk_turn.as_ref().unwrap().id;
        s.stop_turn();
        assert!(s.desk_turn.is_none());
        s.send_input("two");
        s.tx.send(AppMsg::DeskTurnDone { turn: old, reply: Err("killed".into()) }).unwrap();
        s.drain_messages();
        assert!(s.desk_turn.is_some());
        assert!(s.chat.iter().all(|m| !m.text.contains("killed")));
    }

    #[test]
    fn two_agents_can_ask_at_once_and_a_normal_message_is_not_a_no() {
        let mut s = offline();
        with_room(&mut s, "uni");
        assert!(s.start_room_run("uni", "lab"));
        let id = s.room_jobs[0].id;
        let ((a, got_a), (b, got_b)) = (channel(), channel());
        for (name, reply) in [("Bash", a), ("Write", b)] {
            room_event(&mut s, id, RoomEvent::AskApproval { who: "zaid".into(), name: name.into(), details: vec!["rm old.txt".into()], reply });
        }
        assert_eq!(s.gates.len(), 2);
        s.send_input("what is that file for?");
        assert_eq!(s.gates.len(), 2);
        assert!(got_a.try_recv().is_err(), "nobody was answered");
        let second = s.gates[1].0;
        s.answer_gate(second, None);
        s.send_input("yes");
        assert!(got_a.recv().unwrap() && !got_b.recv().unwrap());

        let (auto, got_auto) = channel();
        room_event(&mut s, id, RoomEvent::AskProduct { who: "zaid".into(), question: "a or b".into(), reply: auto });
        assert!(got_auto.recv().unwrap().unwrap().contains("recommend"), "Zwake answers for him");
        s.room_jobs[0].answered = AUTO_ANSWERS;
        let (c, got_c) = channel();
        room_event(&mut s, id, RoomEvent::AskProduct { who: "zaid".into(), question: "a or b".into(), reply: c });
        s.send_input("b please");
        assert_eq!(got_c.recv().unwrap().as_deref(), Some("b please"));
    }

    #[test]
    fn stopping_one_job_leaves_the_other_and_answers_its_question() {
        let mut s = offline();
        with_room(&mut s, "uni");
        with_room(&mut s, "kastana");
        s.start_room_run("uni", "lab");
        s.start_room_run("kastana", "task 1");
        assert!(!s.start_room_run("uni", "again"), "one job per project");
        let id = s.room_jobs[0].id;
        let (tx, rx) = channel::<bool>();
        room_event(&mut s, id, RoomEvent::AskApproval { who: "z".into(), name: "Bash".into(), details: vec![], reply: tx });
        let cancel = s.room_jobs[0].cancel.clone();
        s.stop_job(id);
        assert!(cancel.load(Ordering::Relaxed) && rx.recv().is_err());
        assert_eq!((s.room_jobs.len(), s.room_jobs[0].room_name.as_str()), (1, "kastana"));
        assert_eq!((s.finished[0].state, s.busy()), ("stopped", true));
        s.go_again(id);
        assert!(s.finished.is_empty() && s.room_jobs[1].goal == "lab");
    }

    #[test]
    fn dropped_files_are_copied_and_a_dropped_folder_is_a_project() {
        let mut s = offline();
        let (file, folder) = (s.data_dir.join("brief.txt"), s.data_dir.join("Semester 1"));
        fs::write(&file, "specs").unwrap();
        fs::create_dir_all(&folder).unwrap();
        s.drop_paths(vec![file.clone(), folder]);
        let copied = s.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        s.tx.send(copied).unwrap();
        s.drain_messages();
        assert_eq!((s.files.clone(), s.attached.clone()), (vec!["brief.txt".to_string()], vec!["brief.txt".to_string()]));
        assert!(file.exists(), "the original stays");
        assert_eq!(s.desk.rooms[0].name, "Semester 1");
    }

    #[test]
    fn the_limits_check_has_a_time_limit() {
        // a store that can't open never answers, like a program that hangs
        let begin = std::time::Instant::now();
        let route = route_within(PathBuf::from("\0"), PathBuf::from("\0"), Duration::from_millis(200));
        assert!(begin.elapsed() < Duration::from_secs(2) && !route.is_empty());
    }

    #[test]
    fn the_window_starts_black_and_yellow_and_keeps_its_own_theme() {
        let mut s = offline();
        fs::write(s.data_dir.join("options.json"), r#"{"theme_name":"Forest"}"#).unwrap();
        assert_eq!(reopened(&s).theme(), theme::THEME_ZWAKE);
        s.pick_theme("Paper");
        s.pick_theme("Neon Pink");
        assert_eq!(reopened(&s).theme().name, "Paper");
        assert!(fs::read_to_string(s.data_dir.join("options.json")).unwrap().contains("Forest"), "the terminal keeps its own");
    }

    #[test]
    fn a_new_talk_folds_the_old_one_and_is_remembered() {
        let root = std::env::temp_dir().join(format!("zwake-talk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let open = || MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        let mut s = open();
        s.push_chat(MsgRole::You, "You", "old job");
        s.new_chat();
        s.push_chat(MsgRole::You, "You", "new job");
        assert_eq!(s.chat.last().map(|m| m.id), Some(s.talk_from));
        let again = open();
        assert_eq!(again.chat.iter().find(|m| m.id == again.talk_from).map(|m| m.text.as_str()), Some("new job"));
        let mut quiet = open();
        quiet.talked -= std::time::Duration::from_secs(TALK_QUIET_SECS + 60);
        quiet.push_chat(MsgRole::You, "You", "next day");
        assert!(quiet.earlier_talks().contains("asked: new job"));
        assert_eq!(quiet.earlier_talks().matches("asked: old job").count(), 1);
        assert_eq!(quiet.chat.last().map(|m| m.id), Some(quiet.talk_from));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_assistant_is_always_called_zwake() {
        let s = offline();
        fs::write(s.main_dir.join("main-chat.json"), r#"[{"role":"desk","sender":"Someone","text":"hi"},{"role":"system","sender":"Desk","text":"note"}]"#).unwrap();
        assert!(reopened(&s).chat.iter().all(|m| m.sender == ZWAKE));
    }
}
