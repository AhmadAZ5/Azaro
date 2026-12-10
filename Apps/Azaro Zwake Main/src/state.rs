// Pure operations-room state for Azaro Zwake Main, independent of the window loop so everything is unit-testable.

use crate::platform;
use crate::rema_view::{RemaAnim, RemaAssets, WardrobeLook};
use azaro_zwake::link::{Event, Job, Link, Msg, RoomEvent, Stopper};
use azaro_zwake::rema::{self, CalEvent, Desk, PlanItem, ReminderItem, RoomItem, StudyItem, TaskItem, TaskState, Timer, WeekGoal};
use azaro_zwake::room_run::{self, RoomJobConfig};
use azaro_zwake::store::Store;
use azaro_zwake::team::Kind;
use azaro_zwake::{chat, claude, gemini, hq};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardTab {
    Today,
    Tasks,
    Study,
    Rooms,
    More,
}

impl BoardTab {
    pub const ALL: [BoardTab; 5] = [BoardTab::Today, BoardTab::Tasks, BoardTab::Study, BoardTab::Rooms, BoardTab::More];

    pub fn label(self) -> &'static str {
        match self {
            BoardTab::Today => "Day & Week",
            BoardTab::Tasks => "Tasks & Remind",
            BoardTab::Study => "Study & Timer",
            BoardTab::Rooms => "Rooms & Drop",
            BoardTab::More => "More",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgRole {
    You,
    Rema,
    System,
}

#[derive(Debug, Clone)]
pub struct ChatMsg {
    pub role: MsgRole,
    pub sender: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineKind {
    DayPlan,
    WeekGoal,
    Event,
    Task,
    Reminder,
    Study,
    Room,
    CalUrl,
    DelegateRoom(usize),
}

impl InlineKind {
    pub fn hint(&self) -> &'static str {
        match self {
            InlineKind::DayPlan => "New day plan (e.g. 18:00 | Submit Adalo Lab)",
            InlineKind::WeekGoal => "New week goal (e.g. Finish Kastana MVP)",
            InlineKind::Event => "New calendar event (e.g. 14:30 | Team sync)",
            InlineKind::Task => "New task (e.g. Review slides | ch 4)",
            InlineKind::Reminder => "New reminder (e.g. 2026-12-09 10:00 | Call client)",
            InlineKind::Study => "New study item (e.g. Distributed Systems | notes)",
            InlineKind::Room => "New room (name => folder path)",
            InlineKind::CalUrl => "Private Google/Outlook ICS link",
            InlineKind::DelegateRoom(_) => "What should this room team build or finish?",
        }
    }
}

#[derive(Debug, Clone)]
pub struct InlineDraft {
    pub kind: InlineKind,
    pub text: String,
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
}

pub struct RemaTurn {
    pub stop: Stopper,
    pub cancel: Arc<AtomicBool>,
    pub draft: String,
    pub activity: String,
}

pub enum AppMsg {
    Zwake(Msg),
    RemaTurnChunk(String),
    RemaTurnTool(String),
    RemaTurnDone { reply: Result<String, String>, provider: String },
    CalSynced(Result<Vec<CalEvent>, String>),
}

/// Resolves the shared `azaro-zwake-data` directory so Main shares state with Zwake and Rema.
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

#[derive(Debug, Clone)]
pub struct IntroState {
    pub done: bool,
    pub elapsed: f32,
    pub rise: f32,
    pub skipped: bool,
}

impl IntroState {
    pub fn new() -> Self {
        Self { done: false, elapsed: 0.0, rise: 0.0, skipped: false }
    }

    pub fn active(&self) -> bool {
        !self.done
    }

    pub fn tick(&mut self, dt: f32) {
        if self.done {
            return;
        }
        self.elapsed += dt.clamp(0.0, 0.25);
        if !self.skipped {
            self.rise = (self.elapsed / 1.4).clamp(0.0, 1.0);
        }
    }

    /// Click or Enter during rise completes the sunrise first; after rise, enters the desk.
    pub fn advance(&mut self) -> bool {
        if self.done {
            return false;
        }
        if self.rise < 1.0 {
            self.rise = 1.0;
            self.skipped = true;
            self.elapsed = self.elapsed.max(1.4);
        } else {
            self.done = true;
        }
        true
    }
}

pub fn local_hour() -> u16 {
    chat::local()[3]
}

pub fn time_of_day_greeting(hour: u16) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

pub struct MainState {
    pub data_dir: PathBuf,
    pub main_dir: PathBuf,
    pub workspace: PathBuf,
    pub store: Option<Store>,
    pub desk: Desk,
    pub timer: Timer,
    pub tab: BoardTab,
    pub selected_date: String,
    pub cal_year: i32,
    pub cal_month: u32,
    pub chat: Vec<ChatMsg>,
    pub chat_scroll: usize,
    pub board_scroll: usize,
    pub input: String,
    pub draft: Option<InlineDraft>,
    pub rema_turn: Option<RemaTurn>,
    pub room_jobs: Vec<ActiveRoomJob>,
    pub next_job_id: u64,
    pub gate: Option<PendingGate>,
    pub cal_syncing: bool,
    pub status_line: String,
    pub rema_exe: Option<PathBuf>,
    pub azaroify_exe: Option<PathBuf>,
    pub intro: IntroState,
    pub rema_assets: RemaAssets,
    pub rema_look: WardrobeLook,
    pub rema_anim: RemaAnim,
    pub tx: Sender<AppMsg>,
    pub rx: Receiver<AppMsg>,
    pub offline: bool,
    wake_cb: Arc<dyn Fn() + Send + Sync>,
}

impl MainState {
    pub fn open(wake_cb: Arc<dyn Fn() + Send + Sync>) -> Self {
        let data_dir = resolve_data_folder().unwrap_or_else(|_| PathBuf::from("azaro-zwake-data"));
        let workspace = rema::main_workspace(&data_dir);
        let store = Store::open(&workspace, &data_dir).ok();
        let exe = std::env::current_exe().unwrap_or_default();
        let rema_exe = rema::find_rema_exe(&exe);
        let azaroify_exe = rema::find_app_exe(&exe, "Azaroify");
        Self::with_paths(data_dir, workspace, store, rema_exe, azaroify_exe, false, wake_cb)
    }

    pub fn with_paths(
        data_dir: PathBuf,
        workspace: PathBuf,
        store: Option<Store>,
        rema_exe: Option<PathBuf>,
        azaroify_exe: Option<PathBuf>,
        offline: bool,
        wake_cb: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let main_dir = data_dir.join("main");
        let _ = fs::create_dir_all(&main_dir);
        let _ = fs::create_dir_all(workspace.join("DropPoint"));
        let desk = Desk::load(&main_dir);
        let rema_assets = RemaAssets::load_if_installed(rema_exe.as_deref(), &main_dir);
        let rema_look = WardrobeLook::load(&main_dir);
        let desk_mtime = fs::metadata(main_dir.join("desk.json")).and_then(|m| m.modified()).ok();
        let mut rema_anim = RemaAnim::default();
        rema_anim.desk_mtime = desk_mtime;
        let (y, m, _) = rema::today_parts();
        let selected_date = rema::today_ymd();
        let (tx, rx) = channel();
        let mut s = Self {
            data_dir,
            main_dir,
            workspace,
            store,
            desk,
            timer: Timer::default(),
            tab: BoardTab::Today,
            selected_date,
            cal_year: y,
            cal_month: m,
            chat: Vec::new(),
            chat_scroll: 0,
            board_scroll: 0,
            input: String::new(),
            draft: None,
            rema_turn: None,
            room_jobs: Vec::new(),
            next_job_id: 1,
            gate: None,
            cal_syncing: false,
            status_line: "Ready".into(),
            rema_exe,
            azaroify_exe,
            intro: IntroState::new(),
            rema_assets,
            rema_look,
            rema_anim,
            tx,
            rx,
            offline,
            wake_cb,
        };
        s.load_chat();
        if s.chat.is_empty() {
            s.chat.push(ChatMsg {
                role: MsgRole::Rema,
                sender: "Rema".into(),
                text: "Welcome to Zwake Main. Tell me what you want to plan, study, or delegate to a room.".into(),
            });
        }
        if !offline && !s.desk.cal_urls.is_empty() {
            s.sync_calendars();
        }
        s
    }

    pub fn save_desk(&mut self) {
        if let Err(e) = self.desk.save(&self.main_dir) {
            self.status_line = format!("Save error: {e}");
        }
    }

    fn load_chat(&mut self) {
        let path = self.main_dir.join("main-chat.json");
        let Ok(raw) = fs::read_to_string(path) else { return };
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw) else { return };
        let start = items.len().saturating_sub(120);
        for item in &items[start..] {
            let role = match item["role"].as_str().unwrap_or("") {
                "you" => MsgRole::You,
                "rema" => MsgRole::Rema,
                _ => MsgRole::System,
            };
            let Some(text) = item["text"].as_str() else { continue };
            let sender = item["sender"].as_str().unwrap_or(match role {
                MsgRole::You => "You",
                MsgRole::Rema => "Rema",
                MsgRole::System => "Desk",
            });
            self.chat.push(ChatMsg { role, sender: sender.into(), text: text.into() });
        }
    }

    fn save_chat(&self) {
        let start = self.chat.len().saturating_sub(120);
        let data: Vec<Value> = self.chat[start..]
            .iter()
            .map(|m| {
                let role = match m.role {
                    MsgRole::You => "you",
                    MsgRole::Rema => "rema",
                    MsgRole::System => "system",
                };
                json!({"role": role, "sender": m.sender, "text": m.text})
            })
            .collect();
        let _ = fs::write(self.main_dir.join("main-chat.json"), serde_json::to_string_pretty(&data).unwrap_or_default());
    }

    pub fn push_chat(&mut self, role: MsgRole, sender: &str, text: &str) {
        let clean = text.trim();
        if clean.is_empty() {
            return;
        }
        self.chat.push(ChatMsg { role, sender: sender.into(), text: clean.into() });
        self.chat_scroll = 0;
        self.save_chat();
    }

    pub fn prev_month(&mut self) {
        if self.cal_month == 1 {
            self.cal_month = 12;
            self.cal_year -= 1;
        } else {
            self.cal_month -= 1;
        }
    }

    pub fn next_month(&mut self) {
        if self.cal_month == 12 {
            self.cal_month = 1;
            self.cal_year += 1;
        } else {
            self.cal_month += 1;
        }
    }

    pub fn select_day(&mut self, day: u32) {
        self.selected_date = format!("{:04}-{:02}-{:02}", self.cal_year, self.cal_month, day);
    }

    pub fn show_rema_panel(&self) -> bool {
        self.rema_exe.is_some() && self.rema_assets.has_layers()
    }

    pub fn today_plan_counts(&self) -> (usize, usize) {
        let today = rema::today_ymd();
        let mut total = 0usize;
        let mut remaining = 0usize;
        for p in &self.desk.plans {
            if p.date == today {
                total += 1;
                if !p.done {
                    remaining += 1;
                }
            }
        }
        (remaining, total)
    }

    pub fn open_task_count(&self) -> usize {
        self.desk.tasks.iter().filter(|t| matches!(t.state, TaskState::Empty | TaskState::Half)).count()
    }

    pub fn tick_rema_anim(&mut self, dt: f32) -> bool {
        if !self.show_rema_panel() {
            return false;
        }
        let is_thinking = self.rema_turn.as_ref().is_some_and(|t| t.draft.trim().is_empty());
        let is_talking = self.rema_turn.as_ref().is_some_and(|t| !t.draft.trim().is_empty());
        let needs_you = self.gate.is_some();
        self.rema_anim.tick(dt, is_thinking, is_talking, needs_you);
        if self.rema_anim.poll_accum >= 1.0 {
            self.rema_anim.poll_accum = 0.0;
            let mtime = fs::metadata(self.main_dir.join("desk.json")).and_then(|m| m.modified()).ok();
            if mtime != self.rema_anim.desk_mtime {
                self.rema_anim.desk_mtime = mtime;
                self.rema_look = WardrobeLook::load(&self.main_dir);
            }
        }
        true
    }

    pub fn tick_timer(&mut self) -> bool {
        if self.timer.tick() {
            platform::chime();
            self.status_line = "Timer finished".into();
            self.push_chat(MsgRole::System, "Timer", "Focus timer finished.");
            return true;
        }
        false
    }

    pub fn toggle_plan(&mut self, idx: usize) {
        if let Some(item) = self.desk.plans.get_mut(idx) {
            item.done = !item.done;
            self.save_desk();
        }
    }

    pub fn delete_plan(&mut self, idx: usize) {
        if idx < self.desk.plans.len() {
            self.desk.plans.remove(idx);
            self.save_desk();
        }
    }

    pub fn toggle_week(&mut self, idx: usize) {
        if let Some(item) = self.desk.week_goals.get_mut(idx) {
            item.done = !item.done;
            self.save_desk();
        }
    }

    pub fn delete_week(&mut self, idx: usize) {
        if idx < self.desk.week_goals.len() {
            self.desk.week_goals.remove(idx);
            self.save_desk();
        }
    }

    pub fn cycle_task(&mut self, idx: usize) {
        if let Some(t) = self.desk.tasks.get_mut(idx) {
            t.state = t.state.next();
            self.save_desk();
        }
    }

    pub fn delete_task(&mut self, idx: usize) {
        if idx < self.desk.tasks.len() {
            self.desk.tasks.remove(idx);
            self.save_desk();
        }
    }

    pub fn toggle_reminder(&mut self, idx: usize) {
        if let Some(r) = self.desk.reminders.get_mut(idx) {
            r.done = !r.done;
            self.save_desk();
        }
    }

    pub fn delete_reminder(&mut self, idx: usize) {
        if idx < self.desk.reminders.len() {
            self.desk.reminders.remove(idx);
            self.save_desk();
        }
    }

    pub fn toggle_study(&mut self, idx: usize) {
        if let Some(s) = self.desk.study_items.get_mut(idx) {
            s.done = !s.done;
            self.save_desk();
        }
    }

    pub fn delete_study(&mut self, idx: usize) {
        if idx < self.desk.study_items.len() {
            self.desk.study_items.remove(idx);
            self.save_desk();
        }
    }

    pub fn delete_event(&mut self, idx: usize) {
        if idx < self.desk.events.len() {
            self.desk.events.remove(idx);
            self.save_desk();
        }
    }

    pub fn delete_room(&mut self, idx: usize) {
        if idx < self.desk.rooms.len() {
            self.desk.rooms.remove(idx);
            self.save_desk();
        }
    }

    pub fn submit_draft(&mut self) {
        let Some(draft) = self.draft.take() else { return };
        let raw = draft.text.trim().to_string();
        if raw.is_empty() {
            return;
        }
        match draft.kind {
            InlineKind::DayPlan => {
                let (slot, text) = raw.split_once('|').map_or_else(|| (String::new(), raw.clone()), |(s, t)| (s.trim().into(), t.trim().into()));
                if !text.is_empty() {
                    self.desk.plans.push(PlanItem { date: self.selected_date.clone(), slot, text, done: false });
                    self.save_desk();
                }
            }
            InlineKind::WeekGoal => {
                self.desk.week_goals.push(WeekGoal { text: raw, done: false });
                self.save_desk();
            }
            InlineKind::Event => {
                let (time, title) = raw.split_once('|').map_or_else(|| (String::new(), raw.clone()), |(s, t)| (s.trim().into(), t.trim().into()));
                if !title.is_empty() {
                    self.desk.events.push(CalEvent { date: self.selected_date.clone(), time, title, source: "Main".into() });
                    self.save_desk();
                }
            }
            InlineKind::Task => {
                let (text, note) = raw.split_once('|').map_or_else(|| (raw.clone(), String::new()), |(t, n)| (t.trim().into(), n.trim().into()));
                if !text.is_empty() {
                    self.desk.tasks.push(TaskItem { text, note, state: TaskState::Empty });
                    self.save_desk();
                }
            }
            InlineKind::Reminder => {
                let (when, text) = raw.split_once('|').map_or_else(|| (self.selected_date.clone(), raw.clone()), |(w, t)| (w.trim().into(), t.trim().into()));
                if !text.is_empty() {
                    self.desk.reminders.push(ReminderItem { when, text, done: false });
                    self.save_desk();
                }
            }
            InlineKind::Study => {
                let parts: Vec<&str> = raw.split('|').map(str::trim).collect();
                let (topic, room, notes): (String, String, String) = match parts.as_slice() {
                    [t, r, n] => ((*t).into(), (*r).into(), (*n).into()),
                    [t, n] => ((*t).into(), String::new(), (*n).into()),
                    [t] => ((*t).into(), String::new(), String::new()),
                    _ => return,
                };
                if !topic.is_empty() {
                    self.desk.study_items.push(StudyItem { topic, room, notes, done: false });
                    self.save_desk();
                }
            }
            InlineKind::Room => {
                let Some((name, rhs)) = raw.split_once("=>") else {
                    self.status_line = "Use: name => folder path".into();
                    return;
                };
                let (name, path) = (name.trim(), rhs.trim());
                if !name.is_empty() && !path.is_empty() {
                    if let Some(r) = self.desk.rooms.iter_mut().find(|r| r.name.eq_ignore_ascii_case(name)) {
                        r.path = path.into();
                    } else {
                        self.desk.rooms.push(RoomItem { name: name.into(), path: path.into(), status: String::new() });
                    }
                    self.save_desk();
                }
            }
            InlineKind::CalUrl => {
                if rema::valid_ics_url(&raw) && !self.desk.cal_urls.iter().any(|u| u == &raw) {
                    self.desk.cal_urls.push(raw);
                    self.save_desk();
                    self.sync_calendars();
                } else {
                    self.status_line = "Invalid ICS link".into();
                }
            }
            InlineKind::DelegateRoom(idx) => {
                if let Some(room) = self.desk.rooms.get(idx).map(|r| r.name.clone()) {
                    self.start_room_run(&room, &raw);
                }
            }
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

    pub fn drop_file(&mut self, path: &Path) {
        match rema::copy_to_droppoint(&self.workspace, path) {
            Ok(dest) => {
                let name = dest.file_name().and_then(|s| s.to_str()).unwrap_or("file");
                self.status_line = format!("Dropped {name}");
                self.push_chat(MsgRole::System, "DropPoint", &format!("Saved {name} into DropPoint."));
            }
            Err(e) => {
                self.status_line = e.clone();
                self.push_chat(MsgRole::System, "DropPoint", &e);
            }
        }
    }

    pub fn sync_calendars(&mut self) {
        if self.desk.cal_urls.is_empty() {
            self.status_line = "Add an ICS calendar link first".into();
            return;
        }
        if self.cal_syncing || self.offline {
            return;
        }
        self.cal_syncing = true;
        self.status_line = "Syncing calendars...".into();
        let urls = self.desk.cal_urls.clone();
        let tx = self.tx.clone();
        let wake = self.wake_cb.clone();
        thread::spawn(move || {
            let res = rema::sync_feeds(&urls);
            let _ = tx.send(AppMsg::CalSynced(res));
            wake();
        });
    }

    pub fn open_room_in_terminal(&mut self, idx: usize) {
        let Some(room) = self.desk.rooms.get(idx).cloned() else { return };
        if self.offline {
            self.status_line = format!("Would open {}", room.name);
            return;
        }
        match rema::launch_room(Path::new(&room.path)) {
            Ok(()) => self.status_line = format!("Opened {} in Azaro Terminal", room.name),
            Err(e) => self.status_line = e,
        }
    }

    pub fn open_or_wake_rema_ui(&mut self) {
        if self.rema_exe.is_none() {
            return;
        }
        match rema::launch_or_wake_rema() {
            Ok(msg) => self.status_line = msg,
            Err(e) => self.status_line = e,
        }
    }

    pub fn send_input(&mut self) {
        let text = self.input.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.input.clear();
        if let Some(gate) = self.gate.take() {
            self.push_chat(MsgRole::You, "You", &text);
            match gate {
                PendingGate::Approval { room, reply, .. } => {
                    let yes = matches!(text.to_ascii_lowercase().as_str(), "y" | "yes" | "allow" | "ok" | "go");
                    let _ = reply.send(yes);
                    self.status_line = format!("{room}: {}", if yes { "allowed" } else { "denied" });
                }
                PendingGate::Product { room, reply, .. } => {
                    let _ = reply.send(Some(text));
                    self.status_line = format!("{room}: answered");
                }
            }
            return;
        }
        if let Some(rest) = text.strip_prefix('/') {
            if self.handle_slash(rest) {
                return;
            }
        }
        self.send_to_rema(&text);
    }

    fn handle_slash(&mut self, rest: &str) -> bool {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim();
        match cmd.as_str() {
            "sync" => {
                self.sync_calendars();
                true
            }
            "clear" => {
                self.chat.clear();
                self.save_chat();
                self.status_line = "Chat cleared".into();
                true
            }
            "timer" => {
                if let Ok(mins) = arg.parse::<u64>() {
                    self.timer.set_minutes(mins);
                    self.status_line = format!("Timer set to {mins}m");
                } else {
                    self.timer.toggle();
                }
                true
            }
            "drop" if !arg.is_empty() => {
                for p in rema::detect_dropped_files(arg) {
                    self.drop_file(&p);
                }
                true
            }
            _ => false,
        }
    }

    pub fn answer_gate_bool(&mut self, allow: bool) {
        let Some(gate) = self.gate.take() else { return };
        match gate {
            PendingGate::Approval { room, reply, .. } => {
                let _ = reply.send(allow);
                self.push_chat(MsgRole::You, "You", if allow { "Allowed" } else { "Denied" });
                self.status_line = format!("{room}: {}", if allow { "allowed" } else { "denied" });
            }
            PendingGate::Product { room, reply, .. } => {
                let ans = if allow { "yes" } else { "no" }.to_string();
                let _ = reply.send(Some(ans.clone()));
                self.push_chat(MsgRole::You, "You", &ans);
                self.status_line = format!("{room}: answered");
            }
        }
    }

    pub fn stop_active(&mut self) {
        if let Some(turn) = self.rema_turn.take() {
            turn.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            turn.stop.stop();
            self.status_line = "Stopped Rema".into();
            self.push_chat(MsgRole::System, "Desk", "Stopped active turn.");
        }
        if let Some(gate) = self.gate.take() {
            match gate {
                PendingGate::Approval { reply, .. } => {
                    let _ = reply.send(false);
                }
                PendingGate::Product { reply, .. } => {
                    let _ = reply.send(None);
                }
            }
        }
        for job in &self.room_jobs {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            job.stop.stop();
        }
    }

    pub fn send_to_rema(&mut self, user_text: &str) {
        if self.rema_turn.is_some() {
            self.status_line = "Rema is still answering (Esc stops)".into();
            return;
        }
        self.push_chat(MsgRole::You, "You", user_text);
        self.launch_rema_prompt(user_text.to_string(), false);
    }

    fn launch_rema_prompt(&mut self, user_prompt: String, is_wake: bool) {
        let today = rema::today_ymd();
        let brief = rema::briefing(&self.desk, &self.workspace, &today);
        let history: String = self
            .chat
            .iter()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|m| format!("{}: {}", m.sender, m.text))
            .collect::<Vec<_>>()
            .join("\n");
        let full_prompt = if is_wake {
            format!("<zwake>\n{brief}\n</zwake>\n\n{user_prompt}")
        } else {
            format!("<zwake>\n{brief}\n</zwake>\n\nRecent conversation:\n{history}\n\nEng.Awni says: {user_prompt}")
        };
        let stop = Stopper::default();
        let cancel = Arc::new(AtomicBool::new(false));
        self.rema_turn = Some(RemaTurn {
            stop: stop.clone(),
            cancel: cancel.clone(),
            draft: String::new(),
            activity: "Thinking...".into(),
        });
        self.status_line = "Rema is working...".into();
        rema::write_status(&self.main_dir, "working", "rema", "Rema is thinking");

        if self.offline {
            return;
        }
        let route = match &self.store {
            Some(st) => rema::rema_route(st),
            None => vec![(Kind::Gemini, None, "gemini")],
        };
        let tx = self.tx.clone();
        let wake = self.wake_cb.clone();
        let store_opt = self.store.as_ref().map(|s| s.data.clone());
        let ws = self.workspace.clone();
        thread::spawn(move || {
            let mut last_err = String::from("No provider succeeded");
            for (kind, model, label) in route {
                let (ltx, lrx) = channel();
                let link = Link { who: "rema".into(), tx: ltx };
                let job = Job {
                    prompt: full_prompt.clone(),
                    model,
                    session: None,
                    effort: (kind == Kind::Claude).then_some("low"),
                    mcp: false,
                    cwd: Some(ws.clone()),
                    stop: stop.clone(),
                };
                let handle = thread::spawn(move || match kind {
                    Kind::Claude => claude::turn(job, &link),
                    Kind::Gemini => gemini::turn(job, &link),
                    Kind::Codex => Err(std::io::Error::other("codex not wired")),
                });
                let mut reply = String::new();
                let mut err_note = None;
                while let Ok(Msg::From(_, ev)) = lrx.recv() {
                    match ev {
                        Event::Say(s) => {
                            if !reply.is_empty() && !reply.ends_with('\n') {
                                reply.push('\n');
                            }
                            reply.push_str(&s);
                            let _ = tx.send(AppMsg::RemaTurnChunk(format!("\n{s}")));
                            wake();
                        }
                        Event::Chunk(c) => {
                            reply.push_str(&c);
                            let _ = tx.send(AppMsg::RemaTurnChunk(c));
                            wake();
                        }
                        Event::Tool { label: t, .. } => {
                            let _ = tx.send(AppMsg::RemaTurnTool(hq::short(&t)));
                            wake();
                        }
                        Event::Ask { looks, reply: answer, .. } => {
                            let _ = answer.send(looks);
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
                }
                match handle.join() {
                    Ok(Ok(())) if err_note.is_none() && !reply.trim().is_empty() => {
                        let _ = tx.send(AppMsg::RemaTurnDone { reply: Ok(reply), provider: label.into() });
                        wake();
                        return;
                    }
                    Ok(Ok(())) => last_err = err_note.unwrap_or_else(|| "empty reply".into()),
                    Ok(Err(e)) => last_err = e.to_string(),
                    Err(_) => last_err = "turn panicked".into(),
                }
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
            }
            let _ = tx.send(AppMsg::RemaTurnDone { reply: Err(last_err), provider: "none".into() });
            wake();
        });
    }

    pub fn start_room_run(&mut self, room_query: &str, goal: &str) {
        let q = room_query.trim().to_ascii_lowercase();
        let found = self
            .desk
            .rooms
            .iter()
            .find(|r| r.name.to_ascii_lowercase() == q)
            .or_else(|| self.desk.rooms.iter().find(|r| r.name.to_ascii_lowercase().contains(&q)))
            .cloned();
        let Some(room) = found else {
            self.push_chat(MsgRole::System, "Desk", &format!("Room not found: {room_query}"));
            return;
        };
        let room_path = PathBuf::from(&room.path);
        if !room_path.is_dir() {
            self.push_chat(MsgRole::System, "Desk", &format!("Room folder missing: {}", room_path.display()));
            return;
        }
        if self.room_jobs.iter().any(|j| j.room_name.eq_ignore_ascii_case(&room.name)) {
            self.push_chat(MsgRole::System, "Desk", &format!("{} is already running a job", room.name));
            return;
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
            let mut cfg = RoomJobConfig::from_rema(id, room.name.clone(), room_path, self.data_dir.clone(), goal.to_string(), stop.clone(), cancel.clone(), ztx);
            cfg.checks = self.workspace.join("checks");
            room_run::spawn(cfg);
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
        });
        self.push_chat(MsgRole::System, &room.name, &format!("Started in background: {goal}"));
        self.status_line = format!("Running {}", room.name);
    }

    pub fn drain_messages(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                AppMsg::RemaTurnChunk(c) => {
                    if let Some(t) = self.rema_turn.as_mut() {
                        t.draft.push_str(&c);
                    }
                }
                AppMsg::RemaTurnTool(tool) => {
                    if let Some(t) = self.rema_turn.as_mut() {
                        t.activity = tool;
                    }
                }
                AppMsg::RemaTurnDone { reply, provider } => {
                    self.rema_turn = None;
                    match reply {
                        Ok(raw) => {
                            let outcome = rema::apply_reply(&raw, &mut self.desk, &self.workspace);
                            if outcome.changed {
                                self.save_desk();
                            }
                            let plain = hq::plain(&raw);
                            self.push_chat(MsgRole::Rema, "Rema", &plain);
                            for note in outcome.notes {
                                self.push_chat(MsgRole::System, "Desk", &note);
                            }
                            if let Some(room) = outcome.open_room {
                                if let Some(idx) = self.desk.rooms.iter().position(|r| r.name.eq_ignore_ascii_case(&room)) {
                                    self.open_room_in_terminal(idx);
                                }
                            }
                            for (room, goal) in outcome.run_jobs {
                                self.start_room_run(&room, &goal);
                            }
                            rema::write_status(&self.main_dir, "done", &provider, "Rema replied");
                            self.rema_anim.on_reply_ok();
                            self.rema_look = WardrobeLook::load(&self.main_dir);
                            self.status_line = format!("Ready ({provider})");
                        }
                        Err(err) => {
                            rema::write_status(&self.main_dir, "failed", &provider, &err);
                            self.rema_anim.on_reply_err();
                            self.push_chat(MsgRole::System, "Rema", &format!("Could not finish: {err}"));
                            self.status_line = "Rema error".into();
                        }
                    }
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
                            self.status_line = format!("Synced {count} calendar events");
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

    fn handle_room_event(&mut self, id: u64, event: RoomEvent) {
        let Some(pos) = self.room_jobs.iter().position(|j| j.id == id) else { return };
        let room_name = self.room_jobs[pos].room_name.clone();
        match event {
            RoomEvent::Stage(stage) => {
                self.room_jobs[pos].stage = stage.clone();
                self.status_line = format!("{room_name}: {stage}");
            }
            RoomEvent::AskApproval { who, name, details, reply } => {
                let preview = details.first().cloned().unwrap_or_default();
                self.push_chat(MsgRole::System, &room_name, &format!("{who} asks permission for {name}: {preview}"));
                self.gate = Some(PendingGate::Approval { room: room_name.clone(), who, name, details, reply });
                self.status_line = format!("{room_name} needs approval");
            }
            RoomEvent::AskProduct { who, question, reply } => {
                self.push_chat(MsgRole::System, &room_name, &format!("{who} asks: {question}"));
                self.gate = Some(PendingGate::Product { room: room_name.clone(), who, question, reply });
                self.status_line = format!("{room_name} needs your pick");
            }
            RoomEvent::Finished { confirmed, summary, stopped } => {
                let job = self.room_jobs.remove(pos);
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
                if stopped {
                    self.push_chat(MsgRole::System, &job.room_name, "Background run stopped.");
                    self.status_line = format!("{} stopped", job.room_name);
                } else {
                    let msg = rema::wake_prompt(&job.room_name, &job.goal, confirmed, &summary);
                    if self.rema_turn.is_none() && !self.offline {
                        self.launch_rema_prompt(msg, true);
                    } else {
                        self.push_chat(MsgRole::System, &job.room_name, &summary);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch() -> PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("azaro-zwake-main-{n}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn crud_plans_week_tasks_reminders_study_and_persistence() {
        let root = scratch();
        let data = root.join("data");
        let ws = data.join("main").join("workspace");
        let mut s = MainState::with_paths(data.clone(), ws.clone(), None, None, None, true, Arc::new(|| {}));

        s.draft = Some(InlineDraft { kind: InlineKind::DayPlan, text: "18:00 | Submit Adalo Lab".into() });
        s.submit_draft();
        s.draft = Some(InlineDraft { kind: InlineKind::WeekGoal, text: "Finish Kastana".into() });
        s.submit_draft();
        s.draft = Some(InlineDraft { kind: InlineKind::Task, text: "Review notes | ch 2".into() });
        s.submit_draft();
        s.draft = Some(InlineDraft { kind: InlineKind::Reminder, text: "2026-12-09 09:00 | Meeting".into() });
        s.submit_draft();
        s.draft = Some(InlineDraft { kind: InlineKind::Study, text: "OS | uni | scheduling".into() });
        s.submit_draft();

        s.toggle_plan(0);
        s.toggle_week(0);
        s.cycle_task(0);
        s.toggle_reminder(0);
        s.toggle_study(0);
        s.push_chat(MsgRole::You, "You", "plan my day");

        let reloaded = MainState::with_paths(data, ws, None, None, None, true, Arc::new(|| {}));
        assert_eq!(reloaded.desk.plans.len(), 1);
        assert!(reloaded.desk.plans[0].done);
        assert_eq!(reloaded.desk.plans[0].slot, "18:00");
        assert_eq!(reloaded.desk.week_goals[0].text, "Finish Kastana");
        assert!(reloaded.desk.week_goals[0].done);
        assert_eq!(reloaded.desk.tasks[0].state, TaskState::Half);
        assert!(reloaded.desk.reminders[0].done);
        assert!(reloaded.desk.study_items[0].done);
        assert!(reloaded.chat.iter().any(|m| m.text == "plan my day"));
    }

    #[test]
    fn handles_drop_room_delegation_and_approval_gate() {
        let root = scratch();
        let data = root.join("data");
        let ws = data.join("main").join("workspace");
        let kastana = root.join("kastana");
        fs::create_dir_all(&kastana).unwrap();
        let src_file = root.join("brief.txt");
        fs::write(&src_file, "specs").unwrap();

        let mut s = MainState::with_paths(data, ws, None, None, None, true, Arc::new(|| {}));
        s.drop_file(&src_file);
        assert_eq!(s.droppoint_files(), vec!["brief.txt"]);

        s.draft = Some(InlineDraft { kind: InlineKind::Room, text: format!("kastana => {}", kastana.display()) });
        s.submit_draft();
        assert_eq!(s.desk.rooms.len(), 1);

        s.start_room_run("kastana", "finish task 1");
        assert_eq!(s.room_jobs.len(), 1);
        let job_id = s.room_jobs[0].id;

        let (reply_tx, reply_rx) = channel();
        s.tx.send(AppMsg::Zwake(Msg::From(
            "kastana".into(),
            Event::Room {
                id: job_id,
                event: RoomEvent::AskApproval {
                    who: "zaid".into(),
                    name: "Bash".into(),
                    details: vec!["rm old.txt".into()],
                    reply: reply_tx,
                },
            },
        )))
        .unwrap();
        assert!(s.drain_messages());
        assert!(s.gate.is_some());
        s.answer_gate_bool(true);
        assert!(reply_rx.recv().unwrap());
    }

    #[test]
    fn intro_greeting_and_today_plan_counts() {
        assert_eq!(time_of_day_greeting(5), "Good morning");
        assert_eq!(time_of_day_greeting(11), "Good morning");
        assert_eq!(time_of_day_greeting(12), "Good afternoon");
        assert_eq!(time_of_day_greeting(17), "Good afternoon");
        assert_eq!(time_of_day_greeting(21), "Good evening");
        assert_eq!(time_of_day_greeting(2), "Good evening");

        let root = scratch();
        let data = root.join("data");
        let ws = data.join("main").join("workspace");
        let mut s = MainState::with_paths(data, ws, None, None, None, true, Arc::new(|| {}));
        assert_eq!(s.today_plan_counts(), (0, 0));

        s.draft = Some(InlineDraft { kind: InlineKind::DayPlan, text: "09:00 | Morning review".into() });
        s.submit_draft();
        s.draft = Some(InlineDraft { kind: InlineKind::DayPlan, text: "14:00 | Ship build".into() });
        s.submit_draft();
        assert_eq!(s.today_plan_counts(), (2, 2));
        s.toggle_plan(0);
        assert_eq!(s.today_plan_counts(), (1, 2));
    }

    #[test]
    fn rema_panel_gating_and_mood_transitions() {
        use crate::rema_view::{BodyKind, HairColor, HairStyle, OutfitKind, RemaMood};

        let root = scratch();
        let data = root.join("data");
        let main_dir = data.join("main");
        let ws = main_dir.join("workspace");
        let maeve_dir = main_dir.join("maeve");
        fs::create_dir_all(&maeve_dir).unwrap();

        // Create tiny valid 1x1 PNGs for head.png and body_clothed.png in main_dir/maeve
        let mut pm = tiny_skia::Pixmap::new(1, 1).unwrap();
        pm.data_mut().copy_from_slice(&[200, 120, 80, 255]);
        let png = pm.encode_png().unwrap();
        fs::write(maeve_dir.join("head.png"), &png).unwrap();
        fs::write(maeve_dir.join("body_clothed.png"), &png).unwrap();
        fs::write(
            main_dir.join("desk.json"),
            r#"{"outfit":{"body":"clothed","hair_style":"ponytail","hair_color":"raven","outfit":"turtleneck","coat":"trench"}}"#,
        )
        .unwrap();

        // Even with maeve PNGs on disk, rema_exe = None must keep the Rema panel hidden
        let without_exe = MainState::with_paths(data.clone(), ws.clone(), None, None, None, true, Arc::new(|| {}));
        assert!(!without_exe.show_rema_panel());

        // With rema_exe = Some and no layers anywhere, panel stays hidden
        let empty_root = scratch();
        let empty_data = empty_root.join("data");
        let empty_ws = empty_data.join("main").join("workspace");
        let fake_exe = empty_root.join("Azaro Rema").join("dist").join("Azaro Rema.exe");
        let missing_art = MainState::with_paths(empty_data, empty_ws, None, Some(fake_exe), None, true, Arc::new(|| {}));
        assert!(!missing_art.show_rema_panel());

        // With rema_exe = Some and valid layers, panel is shown and loads saved wardrobe look
        let installed_exe = root.join("Azaro Rema").join("dist").join("Azaro Rema.exe");
        let mut with_exe = MainState::with_paths(data, ws, None, Some(installed_exe), None, true, Arc::new(|| {}));
        assert!(with_exe.show_rema_panel());
        assert_eq!(with_exe.rema_look.body, BodyKind::Clothed);
        assert_eq!(with_exe.rema_look.hair_style, HairStyle::Ponytail);
        assert_eq!(with_exe.rema_look.hair_color, HairColor::Raven);
        assert_eq!(with_exe.rema_look.outfit, OutfitKind::Turtleneck);
        assert!(with_exe.rema_look.hat);

        // Mood state machine transitions
        assert_eq!(with_exe.rema_anim.mood, RemaMood::Calm);
        with_exe.rema_turn = Some(RemaTurn {
            stop: Stopper::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            draft: String::new(),
            activity: "thinking".into(),
        });
        assert!(with_exe.tick_rema_anim(0.1));
        assert_eq!(with_exe.rema_anim.mood, RemaMood::Thinking);
        with_exe.rema_turn.as_mut().unwrap().draft = "Hello".into();
        with_exe.tick_rema_anim(0.1);
        assert_eq!(with_exe.rema_anim.mood, RemaMood::Talking);

        with_exe.tx.send(AppMsg::RemaTurnDone { reply: Ok("All good.".into()), provider: "test".into() }).unwrap();
        with_exe.drain_messages();
        assert_eq!(with_exe.rema_anim.mood, RemaMood::Happy);

        with_exe.tx.send(AppMsg::RemaTurnDone { reply: Err("timeout".into()), provider: "test".into() }).unwrap();
        with_exe.drain_messages();
        assert_eq!(with_exe.rema_anim.mood, RemaMood::Worried);
    }
}
