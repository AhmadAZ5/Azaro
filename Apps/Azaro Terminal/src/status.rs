//! Agent status of a pane, worked out from its output so it works for any agent, not only Claude.

use std::time::{Duration, Instant};

/// Output this recent counts as working: agents like Claude keep a spinner going while busy.
pub const WORKING: Duration = Duration::from_secs(2);
/// Shorter bursts (a prompt redrawn, a quick command) don't count as a finished job.
const MIN_JOB: Duration = Duration::from_secs(3);
/// After a resize ConPTY repaints the whole screen, which is not the program working.
const RESIZE_QUIET: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Status {
    Idle,
    Working,
    Done,
    NeedsYou,
}

#[derive(Default)]
pub struct Activity {
    last: Option<Instant>,
    since: Option<Instant>,
    quiet_until: Option<Instant>,
    done: bool,
}

impl Activity {
    /// Returns true when this output starts a working spell.
    pub fn output(&mut self, now: Instant) -> bool {
        if self.quiet_until.is_some_and(|q| now < q) {
            return false;
        }
        let started = !self.working(now);
        if started {
            self.since = Some(now);
        }
        self.last = Some(now);
        started
    }

    pub fn working(&self, now: Instant) -> bool {
        self.last.is_some_and(|t| now.duration_since(t) < WORKING)
    }

    pub fn resized(&mut self, now: Instant) {
        self.quiet_until = Some(now + RESIZE_QUIET);
    }

    /// Ends a working spell that went quiet. Returns true when the status changed.
    pub fn tick(&mut self, now: Instant, looking: bool) -> bool {
        let (Some(since), Some(last)) = (self.since, self.last) else { return false };
        if self.working(now) {
            return false;
        }
        self.since = None;
        self.done |= !looking && last.duration_since(since) >= MIN_JOB;
        true
    }

    pub fn seen(&mut self) {
        self.done = false;
    }

    /// When the next tick could change something, so the app sleeps until then and not a moment longer.
    pub fn next_check(&self) -> Option<Instant> {
        self.since.and(self.last).map(|t| t + WORKING)
    }

    pub fn status(&self, now: Instant, unread: bool) -> Status {
        match () {
            _ if unread => Status::NeedsYou,
            _ if self.since.is_some() && self.working(now) => Status::Working,
            _ if self.done => Status::Done,
            _ => Status::Idle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_millis(n);
        let mut a = Activity::default();
        assert_eq!(a.status(t0, false), Status::Idle);
        // a 5 second job while you look elsewhere ends as done
        assert!(a.output(s(0)));
        for ms in (100..5000).step_by(100) {
            assert!(!a.output(s(ms)));
        }
        assert_eq!(a.status(s(5000), false), Status::Working);
        assert!(!a.tick(s(5500), false));
        assert_eq!(a.next_check(), Some(s(4900) + WORKING));
        assert!(a.tick(s(7000), false));
        assert_eq!(a.status(s(7000), false), Status::Done);
        assert_eq!(a.status(s(7000), true), Status::NeedsYou);
        a.seen();
        assert_eq!(a.status(s(7000), false), Status::Idle);
        // a short burst is not a job
        a.output(s(8000));
        assert!(a.tick(s(10500), false));
        assert_eq!(a.status(s(10500), false), Status::Idle);
        // the repaint after a resize is ignored
        a.resized(s(11000));
        assert!(!a.output(s(11500)));
        assert_eq!(a.status(s(11500), false), Status::Idle);
        // a job you watched is not flagged done
        a.output(s(20000));
        a.output(s(24000));
        assert!(a.tick(s(27000), true));
        assert_eq!(a.status(s(27000), false), Status::Idle);
    }
}
