// Updating without losing work: a dropoff entry per busy room, then the jobs are offered back. And /doctor
use crate::state::{AppMsg, MainState, MsgRole, ZWAKE};
use azaro_zwake::{chat, doctor, link};
use std::fs;
use std::path::Path;
use std::process::Stdio;

const RESUME: &str = "main/resume.json";
const RESUMED: &str = "Continue from the newest entry in this folder's dropoff.md, then finish: ";
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The newest entry goes on top, under the file's title if it has one
fn prepend(room: &Path, entry: &str) -> std::io::Result<()> {
    let file = room.join("dropoff.md");
    let old = match fs::read_to_string(&file) {
        Ok(old) => old,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        // never write over a file that could not be read
        Err(e) => return Err(e),
    };
    let at = if old.starts_with("## ") { 0 } else { old.find("\n## ").map_or(old.len(), |i| i + 1) };
    let gap = if at > 0 && !old[..at].ends_with("\n\n") { "\n" } else { "" };
    fs::write(file, format!("{}{gap}{entry}\n{}", &old[..at], &old[at..]))
}

impl MainState {
    /// Writes where every job stands, then stops them all. Err means nothing was stopped
    pub fn drop_off_and_stop(&mut self) -> Result<(), String> {
        let [year, month, day, hour, minute, _] = chat::local();
        let mut resume: Vec<(String, String)> = self.pending_runs.clone();
        let night = self.night.running.take();
        for job in &self.room_jobs {
            // the night's own job stays first in its queue and runs again from there
            if Some(job.id) != night {
                let goal = job.goal.strip_prefix(RESUMED).unwrap_or(&job.goal);
                resume.push((job.room_name.clone(), goal.to_string()));
            }
        }
        let saved = fs::create_dir_all(self.data_dir.join("main")).and_then(|()| fs::write(self.data_dir.join(RESUME), serde_json::to_string(&resume).unwrap_or_default()));
        if let Err(e) = saved {
            self.night.running = night;
            return Err(format!("Not updated: the list of jobs to bring back could not be saved ({e})"));
        }
        let mut failed = Vec::new();
        for job in &self.room_jobs {
            let Some(room) = self.desk.rooms.iter().find(|r| r.name == job.room_name) else { continue };
            let changed: Vec<String> = self.befores.get(&job.id).map(crate::proof::changed).unwrap_or_default().into_iter().take(20).map(|(how, file)| format!("{how} {file}")).collect();
            let done = if changed.is_empty() { "1- no files changed yet".to_string() } else { changed.iter().enumerate().map(|(i, c)| format!("{}- {c}", i + 1)).collect::<Vec<_>>().join("\n") };
            let steps: Vec<String> = job.log.iter().rev().take(5).rev().map(|(_, what)| format!("a- {what}")).collect();
            let entry = format!(
                "## {day} {} {year}\n\nDone\n{done}\n\nState\n1- stopped at {hour:02}:{minute:02} for a Zwake update, during: {}\n{}\n\nNext\n1- finish: {}\n",
                MONTHS[(month as usize).clamp(1, 12) - 1],
                job.stage.to_lowercase(),
                steps.join("\n"),
                job.goal.strip_prefix(RESUMED).unwrap_or(&job.goal),
            );
            if let Err(e) = prepend(Path::new(&room.path), &entry) {
                failed.push(format!("{}: {e}", job.room_name));
            }
        }
        if !failed.is_empty() {
            self.push_chat(MsgRole::System, ZWAKE, &format!("No dropoff written for {}. The jobs still come back after the update", failed.join(", ")));
        }
        self.stopping_for_update = true;
        self.stop_everything();
        Ok(())
    }

    /// After a restart: what was stopped waits behind a Go button, nothing starts by itself
    pub fn load_resume(&mut self) {
        let file = self.data_dir.join(RESUME);
        let Some(jobs) = fs::read_to_string(&file).ok().and_then(|raw| serde_json::from_str::<Vec<(String, String)>>(&raw).ok()) else { return };
        let _ = fs::remove_file(file);
        if jobs.is_empty() {
            return;
        }
        self.pending_runs = jobs.into_iter().map(|(room, goal)| (room, format!("{RESUMED}{goal}"))).collect();
        self.push_chat(MsgRole::System, ZWAKE, "Updated. The jobs I stopped are waiting for your Go");
    }

    /// `/doctor`, and `/doctor <what is wrong>` to have it looked at. The checks ask no model
    pub fn run_doctor(&mut self, problem: &str) -> Result<String, String> {
        if self.offline {
            return Ok("The doctor does not run offline".into());
        }
        let (zwake, data) = match &self.store {
            Some(store) => (store.zwake.clone(), store.data.clone()),
            None => return Err("Zwake's own folder can't be opened, that is the first thing wrong".into()),
        };
        let jobs: Vec<String> = self.room_jobs.iter().map(|j| format!("job   {}: {}, {}", j.room_name, j.stage.to_lowercase(), j.log.last().map_or("nothing yet", |(_, w)| w.as_str()))).collect();
        let waiting = self.gates.len();
        let (tx, wake, problem) = (self.tx.clone(), self.wake_cb.clone(), problem.trim().to_string());
        std::thread::spawn(move || {
            let mut report = doctor::checks(&[], &zwake, &data);
            for (tool, args) in [("python", "--version"), ("git", "--version"), ("docker", "info"), ("ollama", "list")] {
                let ran = link::new_hidden(tool).arg(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
                let line = match ran {
                    Ok(status) if status.success() => format!("ok    {tool} answers"),
                    Ok(_) => format!("BAD   {tool} is installed but not running"),
                    Err(_) => format!("BAD   {tool} was not found"),
                };
                report.push('\n');
                report.push_str(&line);
            }
            if waiting > 0 {
                report.push_str(&format!("\nBAD   {waiting} thing(s) wait for your yes"));
            }
            for job in jobs {
                report.push('\n');
                report.push_str(&job);
            }
            let _ = tx.send(AppMsg::Doctor { report, problem });
            wake();
        });
        Ok("Checking, a few seconds".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn an_update_drops_off_stops_and_brings_the_job_back() {
        let root = std::env::temp_dir().join(format!("zwake-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let room = root.join("lab");
        fs::create_dir_all(&room).unwrap();
        fs::write(room.join("dropoff.md"), "# Log\n\n## 1 Jan 2026\nold\n").unwrap();
        let open = || MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        let mut s = open();
        s.command("room", &format!("lab {}", room.display())).unwrap().unwrap();
        assert!(s.start_room_run("lab", "build it"));
        s.drop_off_and_stop().unwrap();
        let text = fs::read_to_string(room.join("dropoff.md")).unwrap();
        assert!(text.starts_with("# Log\n\n## ") && text.find("finish: build it").unwrap() < text.find("## 1 Jan").unwrap(), "{text}");
        let again = open();
        assert_eq!(again.pending_runs, [("lab".to_string(), format!("{RESUMED}build it"))]);
        assert!(open().pending_runs.is_empty(), "offered once");
        let _ = fs::remove_dir_all(root);
    }
}
