// The proof card of a room job: what changed since the save point, whether it was checked, what it cost, and a way back
use azaro_zwake::{chat, metrics, save};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LABEL: &str = "before job";
/// Job save points kept per room, his own /save copies are never counted or removed
const KEPT: usize = 5;

/// What is noted as a job starts
pub struct Before {
    pub room: PathBuf,
    /// the save point, or why there is none
    pub save: Result<String, String>,
    pub facts: usize,
    pub at: SystemTime,
}

/// Run before the team starts, so the copy holds nothing of theirs
pub fn take(room: &Path) -> Before {
    let save = save::save(room, &chat::stamp(), LABEL, false);
    if save.is_ok() {
        for old in save::list(room).into_iter().filter(|n| n.ends_with(LABEL)).skip(KEPT) {
            let _ = fs::remove_dir_all(room.join(".zwake").join("saves").join(old));
        }
    }
    Before { room: room.into(), save, facts: metrics::read(&room.join(".zwake")).len(), at: SystemTime::now() }
}

/// Only the final check can say PASS
pub fn verdict(summary: &str, confirmed: bool, stopped: bool) -> &'static str {
    if stopped {
        "STOPPED"
    } else if summary.contains("Final check FAIL") {
        "FAIL"
    } else if confirmed && summary.contains("Final check PASS") {
        "PASS"
    } else if summary.starts_with("NOT CHECKED") || confirmed {
        "NOT CHECKED"
    } else {
        "NOT DONE"
    }
}

pub fn changed(before: &Before) -> Vec<(&'static str, String)> {
    let Ok(name) = &before.save else { return Vec::new() };
    let Ok(changes) = save::changes(&before.room, name) else { return Vec::new() };
    let shown = |p: &PathBuf| p.display().to_string().replace('\\', "/");
    let edited = changes.restore.iter().map(|f| (if before.room.join(f).exists() { "changed" } else { "removed" }, shown(f)));
    edited.chain(changes.delete.iter().map(|f| ("added", shown(f)))).collect()
}

/// The final check's newest picture folder of this job
fn shots(checks: &Path, room_name: &str, since: SystemTime) -> Option<PathBuf> {
    let start: String = room_name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect::<String>() + "-";
    let mut found: Vec<(SystemTime, PathBuf)> = fs::read_dir(checks)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&start))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(at, path)| *at >= since && fs::read_dir(path).is_ok_and(|d| d.flatten().any(|f| f.path().extension().is_some_and(|x| x == "png"))))
        .collect();
    found.sort();
    found.pop().map(|(_, path)| path)
}

pub fn card(before: &Before, room_name: &str, checks: &Path, asked: &str, summary: &str, confirmed: bool, stopped: bool) -> Value {
    let facts = metrics::read(&before.room.join(".zwake"));
    let turns: Vec<&Value> = facts.iter().skip(before.facts).filter(|f| f["t"] == "turn").collect();
    let costs: Vec<f64> = turns.iter().filter_map(|f| f["usage"]["cost"].as_f64()).collect();
    let tokens: u64 = turns.iter().map(|f| f["usage"]["input"].as_u64().unwrap_or(0) + f["usage"]["output"].as_u64().unwrap_or(0)).sum();
    let files = changed(before);
    json!({
        "asked": asked,
        "verdict": verdict(summary, confirmed, stopped),
        "turns": turns.len(),
        "tokens": tokens,
        "cost": (!costs.is_empty()).then(|| costs.iter().sum::<f64>()),
        "files": files.iter().take(40).collect::<Vec<_>>(),
        "count": files.len(),
        "shots": shots(checks, room_name, before.at),
        "undo": before.save.is_ok() && !files.is_empty(),
        "no_undo": before.save.as_ref().err(),
    })
}

/// Back to the save point. Today's files are saved first, so this too can be undone with /undo
pub fn undo(before: &Before) -> Result<usize, String> {
    let name = before.save.as_ref().map_err(Clone::clone)?;
    let changes = save::changes(&before.room, name)?;
    save::save(&before.room, &chat::stamp(), "before undo", false).map_err(|e| format!("today's files could not be saved first: {e}"))?;
    save::apply(&before.room, name, &changes)?;
    Ok(changes.restore.len() + changes.delete.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_shows_what_it_changed_and_can_be_undone() {
        let room = std::env::temp_dir().join(format!("zwake-proof-{}", std::process::id()));
        let _ = fs::remove_dir_all(&room);
        fs::create_dir_all(&room).unwrap();
        fs::write(room.join("a.txt"), "one").unwrap();
        fs::write(room.join("b.txt"), "keep").unwrap();
        let before = take(&room);
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(room.join("a.txt"), "two").unwrap();
        fs::write(room.join("new.txt"), "x").unwrap();
        metrics::record(&room.join(".zwake"), json!({"t": "turn", "usage": {"input": 5, "output": 7, "cost": 0.25}}));
        let card = card(&before, "p", &room.join("none"), "do it", "done\nFinal check PASS: ok", true, false);
        assert_eq!((card["verdict"].as_str(), card["count"].as_u64(), card["tokens"].as_u64(), card["cost"].as_f64()), (Some("PASS"), Some(2), Some(12), Some(0.25)));
        assert_eq!(undo(&before).unwrap(), 2);
        assert_eq!(fs::read_to_string(room.join("a.txt")).unwrap(), "one");
        assert!(!room.join("new.txt").exists() && room.join("b.txt").exists());
        assert_eq!(verdict("all good", true, false), "NOT CHECKED");
        assert_eq!(verdict("NOT CHECKED: no terminal", false, false), "NOT CHECKED");
        assert_eq!(verdict("tests missing", false, false), "NOT DONE");
        let _ = fs::remove_dir_all(room);
    }
}
