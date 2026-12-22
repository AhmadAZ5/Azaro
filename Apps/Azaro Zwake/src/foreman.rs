// Foreman role: leads one session, owns its short-lived sub agents, publishes status files,
// and watches Zwake Main pings. Ten missed pings (30 to 60 s apart) write a dropoff and stop
// so a session never hangs or burns tokens waiting for a dead operations room.
use crate::doors::{self, Ping, PingWatch};
use crate::registry::{self, StatusRecord};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const MAX_SUB_TRIES: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubAgent {
    pub name: String,
    pub task: String,
    pub tries: u32,
    pub done: bool,
}

pub struct Foreman {
    pub session: String,
    pub name: String,
    pub folder: PathBuf,
    pub task: String,
    pub state: String,
    pub cost: String,
    pub last_ping: u64,
    pub needs_you: String,
    pub subs: Vec<SubAgent>,
    watch: PingWatch,
}

impl Foreman {
    pub fn new(session: &str, name: &str, folder: PathBuf, ping_every: Duration, now: Instant) -> Self {
        Self {
            session: session.to_string(),
            name: name.to_string(),
            folder,
            task: String::new(),
            state: "running".into(),
            cost: "$0.00".into(),
            last_ping: 0,
            needs_you: String::new(),
            subs: Vec::new(),
            watch: PingWatch::new(ping_every, now),
        }
    }

    pub fn spawn_sub(&mut self, name: &str, task: &str) {
        self.subs.retain(|s| s.name != name);
        self.subs.push(SubAgent { name: name.into(), task: task.into(), tries: 0, done: false });
    }

    pub fn finish_sub(&mut self, name: &str) {
        if let Some(sub) = self.subs.iter_mut().find(|s| s.name == name) {
            sub.done = true;
        }
        self.subs.retain(|s| !s.done);
    }

    /// Counts one failed try; returns true when the sub agent hit 3 tries and is stopped.
    pub fn fail_sub(&mut self, name: &str) -> bool {
        let Some(sub) = self.subs.iter_mut().find(|s| s.name == name) else {
            return false;
        };
        sub.tries += 1;
        if sub.tries >= MAX_SUB_TRIES {
            self.subs.retain(|s| s.name != name);
            true
        } else {
            false
        }
    }

    pub fn end_all_subs(&mut self) {
        self.subs.clear();
    }

    pub fn status_record(&self, unix_secs: u64) -> StatusRecord {
        StatusRecord {
            name: self.session.clone(),
            folder: self.folder.display().to_string(),
            foreman: self.name.clone(),
            task: self.task.clone(),
            state: self.state.clone(),
            cost: self.cost.clone(),
            last_ping: unix_secs,
            needs_you: self.needs_you.clone(),
        }
    }

    pub fn write_status(&mut self, data_dir: &Path, unix_secs: u64) -> io::Result<PathBuf> {
        self.last_ping = unix_secs;
        registry::write(data_dir, &self.status_record(unix_secs))
    }

    /// Misses are counted per interval, never per screen tick, or ten of them pass in under a minute
    pub fn ping_due(&self, now: Instant) -> bool {
        self.watch.due(now)
    }

    /// Records one Zwake Main heartbeat. At 10 misses in a row, writes dropoff.md and stops.
    pub fn tick_ping(&mut self, now: Instant, answered: bool, dropoff_path: &Path, date: &str) -> io::Result<Ping> {
        let ping = self.watch.record(now, answered);
        if ping == Ping::Stop {
            self.state = "stopped".into();
            self.needs_you = "The Zwake window stopped answering after 10 pings".into();
            self.end_all_subs();
            doors::write_dropoff(dropoff_path, date, &self.session, "10 missed pings from the Zwake window")?;
        }
        Ok(ping)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doors::{MAX_MISSED_PINGS, PING_MIN};

    #[test]
    fn two_foremen_publish_status_and_ten_missed_pings_write_dropoff_and_stop() {
        let root = crate::store::tests::scratch();
        let t0 = Instant::now();
        let mut f1 = Foreman::new("azaro", "Z", PathBuf::from("D:/AZ/Azaro"), PING_MIN, t0);
        f1.task = "wire agent plug".into();
        f1.cost = "$0.10".into();
        f1.spawn_sub("s1", "rules");
        let mut f2 = Foreman::new("uni", "Sara", PathBuf::from("D:/AZ/Uni"), PING_MIN, t0);
        f2.task = "essay".into();
        f2.state = "waiting".into();
        f2.needs_you = "pick a or b".into();

        f1.write_status(&root, 1000).unwrap();
        f2.write_status(&root, 1005).unwrap();
        let listed = registry::list(&root);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].foreman, "Z");
        assert_eq!(listed[1].foreman, "Sara");

        let dropoff = root.join("dropoff.md");
        let mut last = Ping::Alive;
        for n in 1..=MAX_MISSED_PINGS {
            last = f1.tick_ping(t0 + PING_MIN * n, false, &dropoff, "2026-12-22").unwrap();
        }
        assert_eq!(last, Ping::Stop);
        assert_eq!(f1.state, "stopped");
        assert!(f1.subs.is_empty(), "all sub agents end on stop");
        let body = std::fs::read_to_string(&dropoff).unwrap();
        assert!(body.contains("2026-12-22 azaro") && body.contains("10 missed pings"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sub_agents_end_on_completion_or_three_failed_tries() {
        let mut f = Foreman::new("s", "Z", PathBuf::from("D:/AZ/Azaro"), PING_MIN, Instant::now());
        f.spawn_sub("a", "task a");
        f.spawn_sub("b", "task b");
        f.finish_sub("a");
        assert_eq!(f.subs.len(), 1);
        assert!(!f.fail_sub("b"));
        assert!(!f.fail_sub("b"));
        assert!(f.fail_sub("b"));
        assert!(f.subs.is_empty());
    }
}
