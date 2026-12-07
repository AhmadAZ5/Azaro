// Azaro Rema: personal office desk, room organizer, 4-state task list, calendar, timer and DropPoint helper
use crate::chat;
use crate::threats;
use crate::wardrobe::OutfitConfig;
use serde_json::{Value, json};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

const MAX_DROP_BYTES: u64 = 50 * 1024 * 1024;
const QUOTES: [&str; 6] = [
    "One room at a time, small steps finish big builds.",
    "Drop it here, sort it once, then lock into deep work.",
    "Clear desk, sharp mind, steady progress beats rush.",
    "Finish one small block before opening the next tab.",
    "Protect your focus: let the map hold what your head shouldn't.",
    "Start in two minutes, clean up later, ship today.",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Empty,
    Half,
    Done,
    Removed,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskState::Empty => "empty",
            TaskState::Half => "half",
            TaskState::Done => "done",
            TaskState::Removed => "removed",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            TaskState::Empty => "[ ]",
            TaskState::Half => "[/]",
            TaskState::Done => "[x]",
            TaskState::Removed => "[-]",
        }
    }

    pub fn next(self) -> Self {
        match self {
            TaskState::Empty => TaskState::Half,
            TaskState::Half => TaskState::Done,
            TaskState::Done => TaskState::Removed,
            TaskState::Removed => TaskState::Empty,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "empty" | "todo" | "open" => Some(TaskState::Empty),
            "half" | "halfcheck" | "half-check" | "wip" | "partial" => Some(TaskState::Half),
            "done" | "check" | "checked" | "complete" => Some(TaskState::Done),
            "removed" | "remove" | "drop" | "dropped" | "cancel" => Some(TaskState::Removed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskItem {
    pub text: String,
    pub note: String,
    pub state: TaskState,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReminderItem {
    pub when: String,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoomItem {
    pub name: String,
    pub path: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CalEvent {
    pub date: String,
    pub time: String,
    pub title: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct QuoteState {
    pub day: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Desk {
    pub rooms: Vec<RoomItem>,
    pub tasks: Vec<TaskItem>,
    pub reminders: Vec<ReminderItem>,
    pub reminders_open: bool,
    pub quote: QuoteState,
    pub cal_urls: Vec<String>,
    pub events: Vec<CalEvent>,
    pub outfit: OutfitConfig,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            rooms: Vec::new(),
            tasks: Vec::new(),
            reminders: Vec::new(),
            reminders_open: true,
            quote: QuoteState::default(),
            cal_urls: Vec::new(),
            events: Vec::new(),
            outfit: OutfitConfig::default(),
        }
    }
}

impl Desk {
    pub fn load(main_dir: &Path) -> Self {
        let mut desk = Self::default();
        if let Ok(raw) = fs::read_to_string(main_dir.join("desk.json"))
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
        {
            desk.reminders_open = v["reminders_open"].as_bool().unwrap_or(true);
            desk.quote = QuoteState {
                day: v["quote"]["day"].as_str().unwrap_or("").into(),
                text: v["quote"]["text"].as_str().unwrap_or("").into(),
            };
            desk.rooms = v["rooms"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| {
                    Some(RoomItem {
                        name: r["name"].as_str()?.into(),
                        path: r["path"].as_str()?.into(),
                        status: r["status"].as_str().unwrap_or("").into(),
                    })
                })
                .collect();
            desk.tasks = v["tasks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| {
                    Some(TaskItem {
                        text: t["text"].as_str()?.into(),
                        note: t["note"].as_str().unwrap_or("").into(),
                        state: TaskState::parse(t["state"].as_str().unwrap_or("empty")).unwrap_or(TaskState::Empty),
                    })
                })
                .collect();
            desk.reminders = v["reminders"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| {
                    Some(ReminderItem {
                        when: r["when"].as_str().unwrap_or("").into(),
                        text: r["text"].as_str()?.into(),
                        done: r["done"].as_bool().unwrap_or(false),
                    })
                })
                .collect();
            desk.events = v["events"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| {
                    Some(CalEvent {
                        date: e["date"].as_str()?.into(),
                        time: e["time"].as_str().unwrap_or("").into(),
                        title: e["title"].as_str()?.into(),
                        source: e["source"].as_str().unwrap_or("").into(),
                    })
                })
                .collect();
            desk.outfit = OutfitConfig::from_json(&v["outfit"]);
        }
        // Private ICS links live in their own file beside desk.json so nothing in repo git can ever expose them
        if let Ok(raw) = fs::read_to_string(main_dir.join("calendars.json"))
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
        {
            desk.cal_urls = v.as_array().into_iter().flatten().filter_map(|u| u.as_str().map(String::from)).collect();
        }
        desk
    }

    pub fn save(&self, main_dir: &Path) -> io::Result<()> {
        fs::create_dir_all(main_dir)?;
        let desk_json = json!({
            "reminders_open": self.reminders_open,
            "quote": {"day": self.quote.day, "text": self.quote.text},
            "rooms": self.rooms.iter().map(|r| json!({"name": r.name, "path": r.path, "status": r.status})).collect::<Vec<_>>(),
            "tasks": self.tasks.iter().map(|t| json!({"text": t.text, "note": t.note, "state": t.state.as_str()})).collect::<Vec<_>>(),
            "reminders": self.reminders.iter().map(|r| json!({"when": r.when, "text": r.text, "done": r.done})).collect::<Vec<_>>(),
            "events": self.events.iter().map(|e| json!({"date": e.date, "time": e.time, "title": e.title, "source": e.source})).collect::<Vec<_>>(),
            "outfit": self.outfit.to_json(),
        });
        fs::write(main_dir.join("desk.json"), serde_json::to_string_pretty(&desk_json)?)?;
        fs::write(main_dir.join("calendars.json"), serde_json::to_string_pretty(&self.cal_urls)?)
    }

    pub fn active_quote(&self, today: &str) -> &str {
        if self.quote.day == today && !self.quote.text.trim().is_empty() {
            return &self.quote.text;
        }
        let day_num: usize = today.rsplit('-').next().and_then(|d| d.parse().ok()).unwrap_or(0);
        QUOTES[day_num % QUOTES.len()]
    }

    pub fn has_day_activity(&self, ymd: &str) -> bool {
        self.events.iter().any(|e| e.date == ymd) || self.reminders.iter().any(|r| !r.done && r.when.starts_with(ymd))
    }
}

#[derive(Debug, Clone)]
pub struct Timer {
    pub total_secs: u64,
    pub remaining: u64,
    pub running: bool,
    last_tick: Option<Instant>,
}

impl Default for Timer {
    fn default() -> Self {
        Self { total_secs: 25 * 60, remaining: 25 * 60, running: false, last_tick: None }
    }
}

impl Timer {
    pub fn set_minutes(&mut self, minutes: u64) {
        let secs = minutes.clamp(1, 240) * 60;
        self.total_secs = secs;
        self.remaining = secs;
        self.running = true;
        self.last_tick = Some(Instant::now());
    }

    pub fn toggle(&mut self) {
        if self.running {
            self.tick();
            self.running = false;
            self.last_tick = None;
        } else {
            if self.remaining == 0 {
                self.remaining = self.total_secs;
            }
            self.running = true;
            self.last_tick = Some(Instant::now());
        }
    }

    pub fn reset(&mut self) {
        self.remaining = self.total_secs;
        self.running = false;
        self.last_tick = None;
    }

    /// Returns true once on the tick the timer hits zero
    pub fn tick(&mut self) -> bool {
        if !self.running {
            return false;
        }
        let now = Instant::now();
        let elapsed = self.last_tick.map_or(0, |last| now.duration_since(last).as_secs());
        if elapsed == 0 {
            return false;
        }
        self.last_tick = Some(now);
        self.remaining = self.remaining.saturating_sub(elapsed);
        if self.remaining == 0 {
            self.running = false;
            self.last_tick = None;
            return true;
        }
        false
    }

    pub fn display(&self) -> String {
        format!("{:02}:{:02}", self.remaining / 60, self.remaining % 60)
    }
}

pub fn today_ymd() -> String {
    let [y, m, d, ..] = chat::local();
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn today_parts() -> (i32, u32, u32) {
    let [y, m, d, ..] = chat::local();
    (y as i32, m as u32, d as u32)
}

/// Howard Hinnant weekday (0=Sun..6=Sat) and month length
pub fn month_meta(year: i32, month: u32) -> (u32, u32) {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        _ => 28,
    };
    let m = month as i32;
    let y = if m <= 2 { year - 1 } else { year };
    let z = 365 * y + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + 1 - 719468;
    // 1970-01-01 was Thursday (4)
    let first_wd = (z + 4).rem_euclid(7) as u32;
    (first_wd, days)
}

pub fn month_name(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "",
    }
}

/// Resolves `Apps/Azaro Rema` beside the repo/exe when present, otherwise `data/main/workspace`
pub fn rema_workspace(cwd: &Path, data: &Path) -> PathBuf {
    let mut probe = Some(cwd.to_path_buf());
    while let Some(dir) = probe {
        let candidate = dir.join("Apps").join("Azaro Rema");
        if candidate.is_dir() {
            return candidate;
        }
        probe = dir.parent().map(Path::to_path_buf);
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut p = exe.parent().map(Path::to_path_buf);
        while let Some(dir) = p {
            let candidate = dir.join("Apps").join("Azaro Rema");
            if candidate.is_dir() {
                return candidate;
            }
            p = dir.parent().map(Path::to_path_buf);
        }
    }
    let fallback = data.join("main").join("workspace");
    let _ = fs::create_dir_all(&fallback);
    fallback
}

pub fn valid_ics_url(url: &str) -> bool {
    let u = url.trim();
    (u.starts_with("https://") || u.starts_with("http://")) && !u.contains(['\n', '\r', '"', ' '])
}

/// Parses read-only Outlook/Google ICS VEVENT blocks into sorted CalEvent entries
pub fn parse_ics(raw: &str, source: &str) -> Vec<CalEvent> {
    let mut unfolded = String::with_capacity(raw.len());
    for line in raw.replace("\r\n", "\n").lines() {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            unfolded.push_str(rest);
        } else {
            if !unfolded.is_empty() {
                unfolded.push('\n');
            }
            unfolded.push_str(line);
        }
    }
    let mut events = Vec::new();
    let mut in_event = false;
    let (mut date, mut time, mut title) = (String::new(), String::new(), String::new());
    for line in unfolded.lines() {
        match line.trim() {
            "BEGIN:VEVENT" => {
                in_event = true;
                (date, time, title) = (String::new(), String::new(), String::new());
            }
            "END:VEVENT" => {
                if in_event && !date.is_empty() && !title.is_empty() {
                    events.push(CalEvent { date: date.clone(), time: time.clone(), title: title.clone(), source: source.into() });
                }
                in_event = false;
            }
            _ if !in_event => {}
            other => {
                if let Some((key, val)) = other.split_once(':') {
                    let k = key.split(';').next().unwrap_or("");
                    if k.eq_ignore_ascii_case("DTSTART") {
                        let digits: String = val.chars().filter(|c| c.is_ascii_digit()).collect();
                        if digits.len() >= 8 {
                            date = format!("{}-{}-{}", &digits[0..4], &digits[4..6], &digits[6..8]);
                            time = if digits.len() >= 12 { format!("{}:{}", &digits[8..10], &digits[10..12]) } else { "all-day".into() };
                        }
                    } else if k.eq_ignore_ascii_case("SUMMARY") {
                        title = val.replace("\\,", ",").replace("\\;", ";").replace("\\n", " ").trim().into();
                    }
                }
            }
        }
    }
    events.sort_by(|a, b| a.date.cmp(&b.date).then(a.time.cmp(&b.time)));
    events
}

pub fn sync_feeds(urls: &[String]) -> Result<Vec<CalEvent>, String> {
    let mut all = Vec::new();
    for (idx, url) in urls.iter().enumerate() {
        if !valid_ics_url(url) {
            continue;
        }
        let source = if url.contains("google") {
            "Google"
        } else if url.contains("outlook") || url.contains("office365") || url.contains("live.com") {
            "Outlook"
        } else {
            "ICS"
        };
        let out = Command::new("curl")
            .args(["-sL", "-m", "15", url])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .map_err(|e| format!("calendar sync #{}: {e}", idx + 1))?;
        if out.status.success() {
            let body = String::from_utf8_lossy(&out.stdout);
            all.extend(parse_ics(&body, source));
        }
    }
    all.sort_by(|a, b| a.date.cmp(&b.date).then(a.time.cmp(&b.time)));
    Ok(all)
}

/// Detects existing files in pasted/drag-and-dropped text (handles quoted Windows paths)
pub fn detect_dropped_files(text: &str) -> Vec<PathBuf> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut paths = Vec::new();
    let mut rest = trimmed;
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let token = if let Some(after) = rest.strip_prefix('"') {
            let Some(end) = after.find('"') else { return Vec::new() };
            let part = &after[..end];
            rest = &after[end + 1..];
            part
        } else {
            // Try newline or full remaining string first when path has spaces without quotes
            let candidate = Path::new(rest);
            if candidate.is_file() {
                paths.push(candidate.to_path_buf());
                break;
            }
            let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
            let part = rest[..end].trim();
            rest = &rest[end..];
            part
        };
        let p = Path::new(token);
        if !p.is_file() {
            return Vec::new();
        }
        paths.push(p.to_path_buf());
    }
    paths
}

/// Copies a file safely into `<workspace>/DropPoint/` without moving or deleting the original
pub fn copy_to_droppoint(workspace: &Path, src: &Path) -> Result<PathBuf, String> {
    if !src.is_file() {
        return Err(format!("not a file: {}", src.display()));
    }
    let meta = fs::metadata(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
    if meta.len() > MAX_DROP_BYTES {
        return Err(format!("file over 50 MB limit: {}", src.display()));
    }
    let drop_dir = workspace.join("DropPoint");
    fs::create_dir_all(&drop_dir).map_err(|e| format!("cannot create DropPoint: {e}"))?;
    let canonical_drop = fs::canonicalize(&drop_dir).unwrap_or_else(|_| drop_dir.clone());
    if let Ok(canonical_src) = fs::canonicalize(src)
        && canonical_src.starts_with(&canonical_drop)
    {
        return Ok(src.to_path_buf());
    }
    let file_name = src.file_name().ok_or_else(|| "invalid file name".to_string())?;
    let mut dest = drop_dir.join(file_name);
    if dest.exists() {
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
        let ext = src.extension().and_then(|s| s.to_str());
        let mut n = 1usize;
        loop {
            let candidate = match ext {
                Some(e) if !e.is_empty() => format!("{stem} ({n}).{e}"),
                _ => format!("{stem} ({n})"),
            };
            let p = drop_dir.join(candidate);
            if !p.exists() {
                dest = p;
                break;
            }
            n += 1;
        }
    }
    fs::copy(src, &dest).map_err(|e| format!("copy failed: {e}"))?;
    Ok(dest)
}

pub fn find_task_index(tasks: &[TaskItem], target: &str) -> Option<usize> {
    let t = target.trim();
    if let Ok(n) = t.parse::<usize>()
        && n >= 1
        && n <= tasks.len()
    {
        return Some(n - 1);
    }
    let low = t.to_ascii_lowercase();
    (!low.is_empty()).then(|| tasks.iter().position(|item| item.text.to_ascii_lowercase().contains(&low))).flatten()
}

pub fn find_reminder_index(items: &[ReminderItem], target: &str) -> Option<usize> {
    let t = target.trim();
    if let Ok(n) = t.parse::<usize>()
        && n >= 1
        && n <= items.len()
    {
        return Some(n - 1);
    }
    let low = t.to_ascii_lowercase();
    (!low.is_empty()).then(|| items.iter().position(|item| item.text.to_ascii_lowercase().contains(&low))).flatten()
}

fn find_room_index(rooms: &[RoomItem], query: &str) -> Option<usize> {
    let low = query.trim().to_ascii_lowercase();
    if low.is_empty() {
        return None;
    }
    rooms.iter().position(|r| r.name.to_ascii_lowercase() == low).or_else(|| rooms.iter().position(|r| r.name.to_ascii_lowercase().contains(&low)))
}

fn safe_path_str(raw: &str) -> bool {
    let s = raw.trim();
    !s.is_empty() && !s.contains("..") && threats::scan(s).is_none()
}

pub struct ApplyOutcome {
    pub changed: bool,
    pub notes: Vec<String>,
    pub open_room: Option<String>,
}

/// Strictly validates Rema's directive lines; ignores malformed or unsafe lines without failing
pub fn apply_reply(reply: &str, desk: &mut Desk, workspace: &Path, today: &str) -> ApplyOutcome {
    let mut out = ApplyOutcome { changed: false, notes: Vec::new(), open_room: None };
    for raw in reply.lines() {
        let line = raw.trim();
        if line.is_empty() || threats::scan(line).is_some() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("ROOM add:") {
            let Some((name, rhs)) = rest.split_once("=>") else { continue };
            let (path, status) = rhs.split_once('|').map_or((rhs, ""), |(p, s)| (p, s));
            let (name, path, status) = (name.trim(), path.trim(), status.trim());
            if name.is_empty() || !safe_path_str(path) {
                continue;
            }
            if let Some(idx) = find_room_index(&desk.rooms, name) {
                desk.rooms[idx].path = path.into();
                if !status.is_empty() {
                    desk.rooms[idx].status = status.into();
                }
            } else {
                desk.rooms.push(RoomItem { name: name.into(), path: path.into(), status: status.into() });
            }
            out.changed = true;
            out.notes.push(format!("room mapped: {name}"));
        } else if let Some(rest) = line.strip_prefix("ROOM note:") {
            let Some((name, status)) = rest.split_once("=>") else { continue };
            if let Some(idx) = find_room_index(&desk.rooms, name) {
                desk.rooms[idx].status = status.trim().into();
                out.changed = true;
            }
        } else if let Some(rest) = line.strip_prefix("ROOM remove:") {
            if let Some(idx) = find_room_index(&desk.rooms, rest) {
                let removed = desk.rooms.remove(idx);
                out.changed = true;
                out.notes.push(format!("room removed: {}", removed.name));
            }
        } else if let Some(rest) = line.strip_prefix("TASK add:") {
            let (text, note) = rest.split_once('|').map_or((rest, ""), |(t, n)| (t, n));
            let (text, note) = (text.trim(), note.trim());
            if !text.is_empty() {
                desk.tasks.push(TaskItem { text: text.into(), note: note.into(), state: TaskState::Empty });
                out.changed = true;
                out.notes.push(format!("task added: {text}"));
            }
        } else if let Some(rest) = line.strip_prefix("TASK state:") {
            let Some((target, state_str)) = rest.split_once("=>") else { continue };
            let (Some(idx), Some(state)) = (find_task_index(&desk.tasks, target), TaskState::parse(state_str)) else {
                continue;
            };
            desk.tasks[idx].state = state;
            out.changed = true;
        } else if let Some(rest) = line.strip_prefix("TASK note:") {
            let Some((target, note)) = rest.split_once("=>") else { continue };
            if let Some(idx) = find_task_index(&desk.tasks, target) {
                desk.tasks[idx].note = note.trim().into();
                out.changed = true;
            }
        } else if let Some(rest) = line.strip_prefix("REMIND add:") {
            let (when, text) = rest.split_once('|').map_or(("", rest), |(w, t)| (w.trim(), t.trim()));
            if !text.is_empty() {
                desk.reminders.push(ReminderItem { when: when.into(), text: text.into(), done: false });
                out.changed = true;
                out.notes.push(format!("reminder added: {text}"));
            }
        } else if let Some(rest) = line.strip_prefix("REMIND done:") {
            if let Some(idx) = find_reminder_index(&desk.reminders, rest) {
                desk.reminders[idx].done = true;
                out.changed = true;
            }
        } else if let Some(rest) = line.strip_prefix("QUOTE:") {
            let q = rest.trim().replace('—', "-");
            if !q.is_empty() {
                desk.quote = QuoteState { day: today.into(), text: q.chars().take(120).collect() };
                out.changed = true;
            }
        } else if let Some(rest) = line.strip_prefix("DROP:") {
            let Some((file, room)) = rest.split_once("=>") else { continue };
            let file = file.trim();
            if file.contains(['/', '\\', '.']) && file.contains("..") {
                continue;
            }
            let Some(file_name) = Path::new(file).file_name() else { continue };
            let Some(idx) = find_room_index(&desk.rooms, room) else { continue };
            let src = workspace.join("DropPoint").join(file_name);
            let target_ws = Path::new(&desk.rooms[idx].path);
            if src.is_file() && target_ws.is_dir() && copy_to_droppoint(target_ws, &src).is_ok() {
                out.notes.push(format!("filed {} into {}", file_name.to_string_lossy(), desk.rooms[idx].name));
            }
        } else if let Some(rest) = line.strip_prefix("OPEN:") {
            let room = rest.trim();
            if !room.is_empty() {
                out.open_room = Some(room.into());
            }
        }
    }
    out
}

pub fn launch_room_command(exe: &Path, room_path: &Path, room_name: &str) -> Result<Command, String> {
    if !room_path.is_dir() {
        return Err(format!("room folder missing: {}", room_path.display()));
    }
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        let title = format!("Azaro Zwake - {}", room_name.replace('"', ""));
        c.args(["/C", "start", &title]).arg(exe).arg("--folder").arg(room_path);
        c
    } else {
        let mut c = Command::new(exe);
        c.arg("--folder").arg(room_path);
        c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(cmd)
}

pub fn launch_room(room_path: &Path, room_name: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate zwake exe: {e}"))?;
    let mut cmd = launch_room_command(&exe, room_path, room_name)?;
    cmd.spawn().map_err(|e| format!("could not open room: {e}"))?;
    Ok(())
}

/// Lean desk briefing for Rema: holds only the map, task/reminder titles, DropPoint files and rule to stay light
pub fn briefing(desk: &Desk, workspace: &Path, today: &str) -> String {
    let rooms = if desk.rooms.is_empty() {
        "none yet".into()
    } else {
        desk.rooms.iter().map(|r| format!("- {} => {} ({})", r.name, r.path, r.status)).collect::<Vec<_>>().join("\n")
    };
    let tasks = if desk.tasks.is_empty() {
        "none".into()
    } else {
        desk.tasks
            .iter()
            .enumerate()
            .map(|(i, t)| format!("{}- {} {} ({})", i + 1, t.state.badge(), t.text, t.note))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let reminders = if desk.reminders.is_empty() {
        "none".into()
    } else {
        desk.reminders
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.done)
            .map(|(i, r)| format!("{}- [{}] {}", i + 1, r.when, r.text))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let drops: Vec<String> = fs::read_dir(workspace.join("DropPoint"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let quote_line = if desk.quote.day == today { "already set for today" } else { "needed today: add one QUOTE: line" };
    format!(
        "You are Rema, Eng.Awni's warm, sharp, organized personal office assistant inside Azaro Rema.\n\
         Rules:\n\
         1- Answer Eng.Awni in plain English, a few short sentences (no markdown, no em dashes, no tildes).\n\
         2- Never do coding or deep project work in this main chat so your context stays tiny. Organize drops into rooms, update tasks/reminders/rooms, and open the right room when work starts.\n\
         3- Put valid updates alone on a line when needed:\n\
            ROOM add: name => path | status\n\
            ROOM note: name => status\n\
            TASK add: text | note\n\
            TASK state: number_or_match => empty|half|done|removed\n\
            TASK note: number_or_match => note\n\
            REMIND add: YYYY-MM-DD HH:MM | text\n\
            REMIND done: number_or_match\n\
            QUOTE: short motivational line\n\
            DROP: filename => room_name\n\
            OPEN: room_name\n\
         Today: {today}. Quote: {quote_line}.\n\
         DropPoint files: {}\n\
         Rooms:\n{rooms}\n\
         Tasks:\n{tasks}\n\
         Reminders:\n{reminders}",
        if drops.is_empty() { "none".into() } else { drops.join(", ") }
    )
}

pub fn write_status(main_dir: &Path, event: &str, source: &str, message: &str) {
    let _ = fs::create_dir_all(main_dir);
    let updated_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let body = json!({"event": event, "source": source, "message": message, "updated_at": updated_at});
    let _ = fs::write(main_dir.join("rema-status.json"), body.to_string());
}

pub fn find_rema_exe(current_exe: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = current_exe.parent() {
        candidates.push(dir.join("Azaro Rema.exe"));
        candidates.push(dir.join("..").join("Azaro Rema").join("dist").join("Azaro Rema.exe"));
        candidates.push(dir.join("..").join("..").join("Azaro Rema").join("dist").join("Azaro Rema.exe"));
    }
    candidates.push(PathBuf::from(r"D:\AZ\Azaro\Apps\Azaro Rema\dist\Azaro Rema.exe"));
    candidates.into_iter().find(|p| p.is_file())
}

pub fn launch_or_wake_rema() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate zwake exe: {e}"))?;
    let Some(rema_exe) = find_rema_exe(&exe) else {
        return Err("Azaro Rema.exe not found yet, build Apps/Azaro Rema first".into());
    };
    // a second launch only wakes the running window (single instance event)
    Command::new(&rema_exe).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("could not launch Rema: {e}"))?;
    Ok("Rema opened or woken on the right edge".into())
}

fn run_provider_turn(kind: crate::team::Kind, model: Option<String>, prompt: &str, store: &crate::store::Store) -> Result<String, String> {
    use crate::link::{Event, Job, Link, Msg, Stopper};
    let (tx, rx) = std::sync::mpsc::channel();
    let link = Link { who: "rema".into(), tx };
    let job = Job { prompt: prompt.into(), model, session: None, effort: (kind == crate::team::Kind::Claude).then_some("low"), mcp: false, no_tools: false, one_file: false, guarded: false, cwd: None, stop: Stopper::default() };
    let handle = std::thread::spawn(move || match kind {
        crate::team::Kind::Claude => crate::claude::turn(job, &link),
        crate::team::Kind::Gemini => crate::gemini::turn(job, &link),
        crate::team::Kind::Codex => Err(io::Error::other("codex not wired")),
    });
    let mut reply = String::new();
    let mut err_note = None;
    while let Ok(Msg::From(_, ev)) = rx.recv() {
        match ev {
            Event::Say(s) => {
                if !reply.is_empty() && !reply.ends_with('\n') {
                    reply.push('\n');
                }
                reply.push_str(&s);
            }
            Event::Chunk(c) => reply.push_str(&c),
            Event::Ask { looks, reply: answer, .. } => {
                let _ = answer.send(looks);
            }
            Event::Limits(ls) if kind == crate::team::Kind::Claude => {
                if let Some(week) = ls.iter().find(|l| l.label == "week") {
                    let mut limiter = store.limiter();
                    let _ = limiter.read(100 - week.left.min(100), week.resets, &chat::stamp());
                    let _ = store.save_limiter(&limiter);
                }
            }
            Event::Note(n) if n.starts_with("turn ended with an error") => err_note = Some(n),
            _ => {}
        }
    }
    match handle.join() {
        Ok(Ok(())) if err_note.is_none() && !reply.trim().is_empty() => Ok(reply),
        Ok(Ok(())) => Err(err_note.unwrap_or_else(|| "empty reply".into())),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("turn panicked".into()),
    }
}

pub fn run_ask_cli(prompt: &str) -> (bool, String, String) {
    let clean = prompt.trim();
    if clean.is_empty() {
        return (false, "Ask something first.".into(), "none".into());
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Ok(data) = crate::store::data_folder() else {
        return (false, "Cannot find azaro-zwake-data.".into(), "none".into());
    };
    let folder = rema_workspace(&cwd, &data);
    let _ = std::env::set_current_dir(&folder);
    let Ok(store) = crate::store::Store::open(&folder, &data) else {
        return (false, "Cannot open Zwake store.".into(), "none".into());
    };
    let main_dir = data.join("main");
    let mut desk = Desk::load(&main_dir);
    let today = today_ymd();
    let full_prompt = format!("<zwake>\n{}\n</zwake>\n\nYou are speaking from a small speech bubble on the desktop: answer in at most 5 short plain sentences of about 12 words, no markdown, no lists.

{clean}", briefing(&desk, &folder, &today));

    let claude_low = store.limiter().reached().is_some()
        || crate::limits::fetch(crate::team::Kind::Claude).ok().is_some_and(|ls| ls.iter().any(|l| l.left <= 5));
    let mut route = Vec::new();
    if !claude_low {
        route.push((crate::team::Kind::Claude, Some("sonnet".to_string()), "claude"));
    }
    route.push((crate::team::Kind::Gemini, None, "gemini"));
    route.push((crate::team::Kind::Claude, Some("omni:openrouter/nvidia/nemotron-3-ultra-550b-a55b:free".to_string()), "free"));

    let mut last_err = String::from("No provider succeeded");
    for (kind, model, label) in route {
        match run_provider_turn(kind, model, &full_prompt, &store) {
            Ok(raw) => {
                let outcome = apply_reply(&raw, &mut desk, &folder, &today);
                if outcome.changed {
                    let _ = desk.save(&main_dir);
                }
                let plain = crate::hq::plain(&raw);
                write_status(&main_dir, "done", label, &format!("Rema replied via {label}"));
                return (true, plain, label.into());
            }
            Err(e) => last_err = e,
        }
    }
    write_status(&main_dir, "failed", "rema", &last_err);
    (false, last_err, "none".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::scratch;

    #[test]
    fn tasks_cycle_four_states_and_ics_parses_events() {
        assert_eq!(TaskState::Empty.next(), TaskState::Half);
        assert_eq!(TaskState::Half.next(), TaskState::Done);
        assert_eq!(TaskState::Done.next(), TaskState::Removed);
        assert_eq!(TaskState::Removed.next(), TaskState::Empty);

        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART;TZID=Asia/Amman:20261208T093000\r\nSUMMARY:ML Lecture\\, Room 2\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20261207\r\nSUMMARY:Submit lab\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let events = parse_ics(ics, "Outlook");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0], CalEvent { date: "2026-12-07".into(), time: "all-day".into(), title: "Submit lab".into(), source: "Outlook".into() });
        assert_eq!(events[1], CalEvent { date: "2026-12-08".into(), time: "09:30".into(), title: "ML Lecture, Room 2".into(), source: "Outlook".into() });
    }

    #[test]
    fn copy_to_droppoint_keeps_original_and_handles_clashes() {
        let root = scratch();
        let ws = root.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let src = root.join("notes.txt");
        fs::write(&src, "hello").unwrap();

        let first = copy_to_droppoint(&ws, &src).unwrap();
        let second = copy_to_droppoint(&ws, &src).unwrap();
        assert!(src.is_file());
        assert_eq!(first, ws.join("DropPoint").join("notes.txt"));
        assert_eq!(second, ws.join("DropPoint").join("notes (1).txt"));
        assert_eq!(copy_to_droppoint(&ws, &first).unwrap(), first);
    }

    #[test]
    fn apply_reply_updates_desk_strictly_and_ignores_bad_lines() {
        let root = scratch();
        let ws = root.join("main");
        let uni = root.join("uni");
        fs::create_dir_all(ws.join("DropPoint")).unwrap();
        fs::create_dir_all(&uni).unwrap();
        fs::write(ws.join("DropPoint/slides.pdf"), "pdf").unwrap();

        let mut desk = Desk::default();
        let reply = format!(
            "ROOM add: uni => {} | week 8\n\
             ROOM add: bad => ../escape\n\
             TASK add: Review slides | chapter 4\n\
             TASK state: 1 => half\n\
             TASK note: 1 => chapter 4 and 5\n\
             REMIND add: 2026-12-09 10:00 | Quiz\n\
             QUOTE: Stay focused today\n\
             DROP: slides.pdf => uni\n\
             OPEN: uni",
            uni.display()
        );
        let outcome = apply_reply(&reply, &mut desk, &ws, "2026-12-06");
        assert!(outcome.changed);
        assert_eq!(desk.rooms.len(), 1);
        assert_eq!(desk.rooms[0].name, "uni");
        assert_eq!(desk.tasks[0].state, TaskState::Half);
        assert_eq!(desk.tasks[0].note, "chapter 4 and 5");
        assert_eq!(desk.reminders[0].text, "Quiz");
        assert_eq!(desk.quote.text, "Stay focused today");
        assert!(uni.join("DropPoint/slides.pdf").is_file());
        assert_eq!(outcome.open_room.as_deref(), Some("uni"));
    }

    #[test]
    fn desk_saves_and_loads_with_hidden_calendar_urls() {
        let root = scratch();
        let mut desk = Desk::default();
        desk.reminders_open = false;
        desk.cal_urls.push("https://calendar.example.com/private.ics".into());
        desk.tasks.push(TaskItem { text: "Study".into(), note: "p10".into(), state: TaskState::Done });
        desk.save(&root).unwrap();

        let loaded = Desk::load(&root);
        assert!(!loaded.reminders_open);
        assert_eq!(loaded.cal_urls, vec!["https://calendar.example.com/private.ics"]);
        assert_eq!(loaded.tasks[0].state, TaskState::Done);
    }

    #[test]
    fn writes_status_json_and_locates_rema_exe() {
        let root = scratch();
        write_status(&root, "done", "claude", "claude finished");
        let saved: Value = serde_json::from_str(&fs::read_to_string(root.join("rema-status.json")).unwrap()).unwrap();
        assert_eq!(saved["event"], "done");
        assert_eq!(saved["source"], "claude");
        assert_eq!(saved["message"], "claude finished");
        assert!(saved["updated_at"].as_u64().is_some());

        let zwake_dir = root.join("Apps").join("Azaro Zwake").join("dist");
        let rema_dir = root.join("Apps").join("Azaro Rema").join("dist");
        fs::create_dir_all(&zwake_dir).unwrap();
        fs::create_dir_all(&rema_dir).unwrap();
        let fake_zwake = zwake_dir.join("Azaro Zwake.exe");
        let fake_rema = rema_dir.join("Azaro Rema.exe");
        fs::write(&fake_zwake, "").unwrap();
        fs::write(&fake_rema, "").unwrap();
        let found = find_rema_exe(&fake_zwake).unwrap();
        assert_eq!(found.canonicalize().unwrap(), fake_rema.canonicalize().unwrap());
    }
}
