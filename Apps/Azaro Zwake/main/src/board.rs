//! Operations tab model: one status file per session, one card per file.
//!
//! File format (written by the Foreman registry, read here): a text file at
//! `<data>/status/<name>` with one `key: value` line per field. Keys are
//! folder, foreman, task, state, cost, last_ping, needs_you. state is one of
//! running, waiting, done, stopped, dead. last_ping is unix seconds, cost is
//! plain text such as "$0.12". Blank needs_you means nothing is needed.
//! A file that is missing a field or has an unknown state still shows a card,
//! marked dead, so a broken Foreman is visible instead of hidden.

use std::fs;
use std::path::{Path, PathBuf};

pub const STATES: [&str; 5] = ["running", "waiting", "done", "stopped", "dead"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub folder: String,
    pub foreman: String,
    pub task: String,
    pub state: String,
    pub cost: String,
    pub last_ping: u64,
    pub needs_you: String,
}

impl Card {
    pub fn parse(name: &str, text: &str) -> Card {
        let mut c = Card {
            name: name.to_string(),
            folder: String::new(),
            foreman: String::new(),
            task: String::new(),
            state: String::new(),
            cost: String::new(),
            last_ping: 0,
            needs_you: String::new(),
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once(':') else { continue };
            let v = v.trim().to_string();
            match k.trim() {
                "folder" => c.folder = v,
                "foreman" => c.foreman = v,
                "task" => c.task = v,
                "state" => c.state = v.to_ascii_lowercase(),
                "cost" => c.cost = v,
                "last_ping" => c.last_ping = v.parse().unwrap_or(0),
                "needs_you" => c.needs_you = v,
                _ => {}
            }
        }
        if !STATES.contains(&c.state.as_str()) {
            c.state = "dead".into();
        }
        c
    }

    /// Red cards are dead sessions; a needs-you line also pulls the eye.
    pub fn is_red(&self) -> bool {
        self.state == "dead"
    }

    pub fn wants_you(&self) -> bool {
        !self.needs_you.is_empty() && self.state != "done"
    }

    /// Seconds since the last ping, 0 when the clock is behind or never pinged.
    pub fn quiet_secs(&self, now: u64) -> u64 {
        if self.last_ping == 0 { 0 } else { now.saturating_sub(self.last_ping) }
    }
}

/// Every readable file in the folder becomes a card, sorted so cards that need
/// you come first, then by name. Unreadable files are skipped.
pub fn load_cards(dir: &Path) -> Vec<Card> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut cards: Vec<Card> = rd
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            fs::read_to_string(e.path()).ok().map(|t| Card::parse(&name, &t))
        })
        .collect();
    cards.sort_by(|a, b| b.wants_you().cmp(&a.wants_you()).then(a.name.cmp(&b.name)));
    cards
}

pub fn status_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("status")
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Shared fixture, same shape Chunk D writes.
    pub const FIXTURE_A: &str = "folder: D:/AZ/Azaro\nforeman: Z\ntask: build the plug\nstate: running\ncost: $0.12\nlast_ping: 1000\nneeds_you:\n";
    pub const FIXTURE_B: &str = "folder: D:/AZ/Uni\nforeman: Sara\ntask: essay\nstate: waiting\ncost: $0.03\nlast_ping: 990\nneeds_you: pick a or b\n";

    #[test]
    fn parses_every_field() {
        let c = Card::parse("azaro", FIXTURE_B);
        assert_eq!((c.folder.as_str(), c.foreman.as_str(), c.task.as_str()), ("D:/AZ/Uni", "Sara", "essay"));
        assert_eq!((c.state.as_str(), c.cost.as_str(), c.last_ping), ("waiting", "$0.03", 990));
        assert_eq!(c.needs_you, "pick a or b");
        assert!(c.wants_you() && !c.is_red());
    }

    #[test]
    fn broken_file_is_a_red_card() {
        let c = Card::parse("x", "garbage\nstate: sleeping\nlast_ping: abc");
        assert!(c.is_red());
        assert_eq!(c.last_ping, 0);
        assert_eq!(c.quiet_secs(500), 0);
    }

    #[test]
    fn two_status_files_make_two_cards_needs_you_first() {
        let dir = std::env::current_exe().unwrap().parent().unwrap().join(format!("azaro-board-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("azaro"), FIXTURE_A).unwrap();
        fs::write(dir.join("uni"), FIXTURE_B).unwrap();
        let cards = load_cards(&dir);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].name, "uni");
        assert_eq!(cards[1].quiet_secs(1030), 30);
        assert!(load_cards(&dir.join("missing")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
