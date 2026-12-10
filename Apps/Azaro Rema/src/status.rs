// Reads rema-status.json from azaro-zwake-data/main/ and locates Zwake shared paths.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEvent {
    pub event: String,
    pub source: String,
    pub message: String,
    pub updated_at: u64,
}

pub fn parse_status(raw: &str) -> Option<StatusEvent> {
    let v: Value = serde_json::from_str(raw.trim()).ok()?;
    let event = v["event"].as_str()?.trim().to_ascii_lowercase();
    if event.is_empty() {
        return None;
    }
    Some(StatusEvent {
        event,
        source: v["source"].as_str().unwrap_or("").trim().to_string(),
        message: v["message"].as_str().unwrap_or("").trim().to_string(),
        updated_at: v["updated_at"].as_u64().unwrap_or(0),
    })
}

pub fn read_status(main_dir: &Path) -> Option<StatusEvent> {
    parse_status(&fs::read_to_string(main_dir.join("rema-status.json")).ok()?)
}

pub fn find_main_data_dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ZWAKE_DATA_DIR") {
        let dir = PathBuf::from(p).join("main");
        if dir.is_dir() {
            return Some(dir);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("azaro-zwake-data").join("main"));
        candidates.push(dir.join("..").join("Azaro Zwake").join("dist").join("azaro-zwake-data").join("main"));
        candidates.push(dir.join("..").join("..").join("Azaro Zwake").join("dist").join("azaro-zwake-data").join("main"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("azaro-zwake-data").join("main"));
        candidates.push(cwd.join("..").join("Azaro Zwake").join("dist").join("azaro-zwake-data").join("main"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("Azaro Zwake").join("dist").join("azaro-zwake-data").join("main"));
    candidates.into_iter().find(|p| p.is_dir())
}

pub fn find_zwake_exe() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ZWAKE_EXE") {
        let exe = PathBuf::from(p);
        if exe.is_file() {
            return Some(exe);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("Azaro Zwake.exe"));
        candidates.push(dir.join("..").join("Azaro Zwake").join("dist").join("Azaro Zwake.exe"));
        candidates.push(dir.join("..").join("..").join("Azaro Zwake").join("dist").join("Azaro Zwake.exe"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("Azaro Zwake.exe"));
        candidates.push(cwd.join("..").join("Azaro Zwake").join("dist").join("Azaro Zwake.exe"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("Azaro Zwake").join("dist").join("Azaro Zwake.exe"));
    candidates.into_iter().find(|p| p.is_file())
}

pub struct StatusWatcher {
    main_dir: PathBuf,
    last_seen: Option<StatusEvent>,
    last_poll: Instant,
}

impl StatusWatcher {
    pub fn new(main_dir: PathBuf) -> Self {
        let initial = read_status(&main_dir);
        Self { main_dir, last_seen: initial, last_poll: Instant::now() }
    }

    pub fn poll(&mut self) -> Option<StatusEvent> {
        if self.last_poll.elapsed() < Duration::from_millis(400) {
            return None;
        }
        self.last_poll = Instant::now();
        let current = read_status(&self.main_dir)?;
        if self.last_seen.as_ref() == Some(&current) {
            return None;
        }
        self.last_seen = Some(current.clone());
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_ignores_invalid_status() {
        let done = parse_status(r#"{"event":"done","source":"claude","message":"finished","updated_at":42}"#).unwrap();
        assert_eq!(done.event, "done");
        assert_eq!(done.source, "claude");
        assert_eq!(done.updated_at, 42);
        assert!(parse_status("not json").is_none());
        assert!(parse_status(r#"{"event":""}"#).is_none());
    }

    #[test]
    fn watcher_emits_only_new_status_changes() {
        let dir = std::env::temp_dir().join(format!("azaro_rema_status_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("rema-status.json"), r#"{"event":"done","source":"z","message":"old","updated_at":1}"#).unwrap();

        let mut watcher = StatusWatcher::new(dir.clone());
        watcher.last_poll = Instant::now() - Duration::from_secs(1);
        assert!(watcher.poll().is_none());

        fs::write(dir.join("rema-status.json"), r#"{"event":"failed","source":"claude","message":"oops","updated_at":2}"#).unwrap();
        watcher.last_poll = Instant::now() - Duration::from_secs(1);
        let next = watcher.poll().unwrap();
        assert_eq!(next.event, "failed");
        assert_eq!(next.source, "claude");

        watcher.last_poll = Instant::now() - Duration::from_secs(1);
        assert!(watcher.poll().is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
