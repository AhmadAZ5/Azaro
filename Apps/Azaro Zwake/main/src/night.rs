// The night shift: jobs he queued run one at a time while the limits allow, and end in one brief
use crate::state::{MainState, MsgRole, ZWAKE};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const FILE: &str = "main/night.json";
/// A job stuck on his yes this long is parked, so the ones behind it still run
const PARK_AFTER: Duration = Duration::from_secs(15 * 60);
const LIMITS_EVERY: Duration = Duration::from_secs(15 * 60);
/// Percent left under which a new job would only die half way
const FIVE_HOUR_FLOOR: u64 = 10;
const WEEK_FLOOR: u64 = 5;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Item {
    pub room: String,
    pub goal: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Night {
    pub paused: bool,
    pub queue: Vec<Item>,
    /// lines of the brief being built
    pub done: Vec<String>,
    pub brief: String,
    /// the job id of the queue's first item while it runs
    #[serde(skip)]
    pub running: Option<u64>,
    #[serde(skip)]
    waiting_since: Option<Instant>,
    #[serde(skip)]
    parked: Option<String>,
    #[serde(skip)]
    asked_limits: Option<Instant>,
}

/// A room with work to do must not go to sleep, on battery the laptop may
fn stay_awake(on: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, GetSystemPowerStatus, SYSTEM_POWER_STATUS, SetThreadExecutionState};
        let mut power: SYSTEM_POWER_STATUS = std::mem::zeroed();
        let plugged = GetSystemPowerStatus(&mut power) != 0 && power.ACLineStatus == 1;
        SetThreadExecutionState(if on && plugged { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS });
    }
}

impl MainState {
    fn night_file(&self) -> PathBuf {
        self.data_dir.join(FILE)
    }

    pub fn load_night(&mut self) {
        self.night = std::fs::read_to_string(self.night_file()).ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    }

    fn save_night(&mut self) {
        let done = std::fs::create_dir_all(self.data_dir.join("main")).and_then(|()| std::fs::write(self.night_file(), serde_json::to_string_pretty(&self.night).unwrap_or_default()));
        if let Err(e) = done {
            self.status_line = format!("Could not save the night queue: {e}");
        }
    }

    /// `/night`, `/night <room> <what to do>`, `/night pause|go|clear`
    pub fn night_command(&mut self, arg: &str) -> Result<String, String> {
        let arg = arg.trim();
        match arg {
            "" => return Ok(self.night_report()),
            "pause" => self.night.paused = true,
            "go" => self.night.paused = false,
            // the job already running is left to finish
            "clear" => self.night.queue.truncate(usize::from(self.night.running.is_some())),
            _ => {
                let (room, goal) = arg.split_once(' ').ok_or("/night <room> <what to do>")?;
                let room = self.desk.rooms.iter().find(|r| r.name.eq_ignore_ascii_case(room)).map(|r| r.name.clone()).ok_or_else(|| format!("I do not know a room called {room}. /room adds one"))?;
                self.night.queue.push(Item { room, goal: goal.trim().into() });
            }
        }
        self.save_night();
        Ok(self.night_report())
    }

    fn night_report(&self) -> String {
        let mut lines = vec![match (self.night.queue.len(), self.night.paused) {
            (0, _) => "The night queue is empty. /night <room> <what to do> adds a job".to_string(),
            (n, true) => format!("Paused, {n} in the queue. /night go carries on"),
            (n, false) => format!("{n} in the queue, one at a time. Leave the laptop plugged in with the lid open"),
        }];
        lines.extend(self.night.queue.iter().enumerate().map(|(i, q)| format!("{}. {}: {}", i + 1, q.room, q.goal)));
        if !self.night.brief.is_empty() {
            lines.push(format!("Last brief:\n{}", self.night.brief));
        }
        lines.join("\n")
    }

    fn limits_allow(&self) -> bool {
        // shortcut: only the Claude windows are watched, rooms led by Gemini or Codex wait with them
        let left = |window: &str| self.limits.as_array().and_then(|rows| rows.iter().find(|r| r[0] == "claude" && r[1] == window)).and_then(|r| r[2].as_u64());
        !left("5h").is_some_and(|n| n < FIVE_HOUR_FLOOR) && !left("week").is_some_and(|n| n < WEEK_FLOOR)
    }

    /// Queued work keeps a closed window's process alive, or the night would end with it
    pub fn night_pending(&self) -> bool {
        !self.night.paused && !self.night.queue.is_empty()
    }

    /// Once a second: park a stuck job, or start the next one
    pub fn night_tick(&mut self) {
        stay_awake(!self.night.paused && !self.night.queue.is_empty());
        if let Some(id) = self.night.running {
            let asking = self.gates.iter().any(|(_, job, _)| *job == id);
            match (asking, self.night.waiting_since) {
                (false, _) => self.night.waiting_since = None,
                (true, None) => self.night.waiting_since = Some(Instant::now()),
                (true, Some(since)) if since.elapsed() > PARK_AFTER => {
                    self.night.parked = Some("needed your yes, so I stopped it".into());
                    self.night.waiting_since = None;
                    self.stop_job(id);
                }
                _ => {}
            }
            return;
        }
        if self.stopping_for_update || self.night.paused || self.night.queue.is_empty() || !self.room_jobs.is_empty() || self.desk_turn.is_some() {
            return;
        }
        if self.night.asked_limits.is_none_or(|at| at.elapsed() > LIMITS_EVERY) {
            self.night.asked_limits = Some(Instant::now());
            self.read_limits();
            // the answer is here by a later tick
            if !self.offline {
                return;
            }
        }
        if !self.limits_allow() {
            return;
        }
        let Some(item) = self.night.queue.first().cloned() else { return };
        let id = self.next_job_id;
        if self.start_room_run(&item.room, &item.goal) {
            self.night.running = Some(id);
        } else {
            self.night_close("NOT STARTED, the room or its folder is gone".into());
        }
    }

    /// The first item is over: note how, and write the brief after the last one
    fn night_close(&mut self, how: String) {
        if self.night.queue.is_empty() {
            return;
        }
        let item = self.night.queue.remove(0);
        self.night.done.push(format!("{}: {how} ({})", item.room, item.goal.chars().take(80).collect::<String>()));
        if self.night.queue.is_empty() {
            self.night.brief = std::mem::take(&mut self.night.done).join("\n");
            let brief = format!("Night brief\n{}\nOpen Operations for the proof of each", self.night.brief);
            self.push_chat(MsgRole::System, ZWAKE, &brief);
        }
        self.save_night();
    }

    /// Called for every ended room job; true if it was the night's
    pub fn night_done(&mut self, id: u64, verdict: &str, files: u64) -> bool {
        if self.night.running != Some(id) {
            return false;
        }
        self.night.running = None;
        let how = self.night.parked.take().unwrap_or_else(|| format!("{verdict}, {files} files changed"));
        self.night_close(how);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn queued_jobs_run_one_at_a_time_and_end_in_a_brief() {
        let root = std::env::temp_dir().join(format!("zwake-night-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("lab")).unwrap();
        let open = || MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        let mut s = open();
        s.command("room", &format!("lab {}", root.join("lab").display())).unwrap().unwrap();
        assert!(s.night_command("nowhere build it").is_err());
        s.night_command("lab first").unwrap();
        s.night_command("lab second").unwrap();
        assert_eq!(open().night.queue.len(), 2, "kept over a restart");

        s.limits = serde_json::json!([["claude", "week", 2, "1d"]]);
        s.night_tick();
        assert!(s.room_jobs.is_empty(), "waits for the limit");
        s.limits = serde_json::Value::Null;
        s.night_tick();
        s.night_tick();
        assert_eq!(s.room_jobs.len(), 1);
        let first = s.night.running.unwrap();
        s.room_jobs.clear();
        assert!(!s.night_done(first + 99, "PASS", 0));
        assert!(s.night_done(first, "PASS", 3));
        s.night_tick();
        let second = s.night.running.unwrap();
        s.room_jobs.clear();
        s.night_done(second, "NOT DONE", 0);
        assert!(s.night.queue.is_empty());
        assert!(s.night.brief.contains("lab: PASS, 3 files changed (first)") && s.night.brief.contains("NOT DONE"));
        assert!(s.chat.iter().any(|m| m.text.starts_with("Night brief")));
        let _ = std::fs::remove_dir_all(root);
    }
}
