//! What the talk key means in hold mode: hold to talk, or tap twice to stay on hands free.

use std::time::{Duration, Instant};

/// A press shorter than this is a tap, not a sentence
const TAP: Duration = Duration::from_millis(350);
/// How long the second tap may take to arrive
const GAP: Duration = Duration::from_millis(450);

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Cmd {
    Nothing,
    Start,
    Finish,
    /// Keep recording until the key is pressed again
    Lock,
    /// A single tap, drop it without a message
    Discard,
}

#[derive(Default)]
pub struct TalkKey {
    pressed_at: Option<Instant>,
    waiting_until: Option<Instant>,
    active: bool,
    pub locked: bool,
    down: bool,
}

impl TalkKey {
    pub fn press(&mut self, now: Instant) -> Cmd {
        // Key repeat must not count as a second tap
        if std::mem::replace(&mut self.down, true) {
            return Cmd::Nothing;
        }
        if !self.active {
            self.active = true;
            self.pressed_at = Some(now);
            Cmd::Start
        } else if self.locked {
            self.reset();
            Cmd::Finish
        } else if self.waiting_until.take().is_some() {
            self.locked = true;
            Cmd::Lock
        } else {
            Cmd::Nothing
        }
    }

    pub fn release(&mut self, now: Instant) -> Cmd {
        self.down = false;
        if !self.active || self.locked {
            return Cmd::Nothing;
        }
        if self.pressed_at.is_some_and(|t| now.duration_since(t) < TAP) {
            self.waiting_until = Some(now + GAP);
            Cmd::Nothing
        } else {
            self.reset();
            Cmd::Finish
        }
    }

    /// Call while recording
    pub fn tick(&mut self, now: Instant) -> Cmd {
        if self.waiting_until.is_some_and(|t| now >= t) {
            self.reset();
            Cmd::Discard
        } else {
            Cmd::Nothing
        }
    }

    /// Forgets the recording, but not whether the key is still held
    pub fn reset(&mut self) {
        *self = TalkKey { down: self.down, ..TalkKey::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn holding_talks_until_release() {
        let (mut k, t) = (TalkKey::default(), Instant::now());
        assert_eq!(k.press(t), Cmd::Start);
        assert_eq!(k.press(at(t, 500)), Cmd::Nothing); // repeat
        assert_eq!(k.tick(at(t, 900)), Cmd::Nothing);
        assert_eq!(k.release(at(t, 2000)), Cmd::Finish);
    }

    #[test]
    fn two_taps_lock_until_the_next_press() {
        let (mut k, t) = (TalkKey::default(), Instant::now());
        assert_eq!(k.press(t), Cmd::Start);
        assert_eq!(k.release(at(t, 80)), Cmd::Nothing);
        assert_eq!(k.press(at(t, 200)), Cmd::Lock);
        assert_eq!(k.release(at(t, 280)), Cmd::Nothing);
        assert_eq!(k.tick(at(t, 60_000)), Cmd::Nothing);
        assert!(k.locked);
        assert_eq!(k.press(at(t, 61_000)), Cmd::Finish);
        assert_eq!(k.release(at(t, 61_100)), Cmd::Nothing);
        assert!(!k.locked);
    }

    #[test]
    fn one_tap_is_dropped() {
        let (mut k, t) = (TalkKey::default(), Instant::now());
        k.press(t);
        k.release(at(t, 80));
        assert_eq!(k.tick(at(t, 200)), Cmd::Nothing);
        assert_eq!(k.tick(at(t, 600)), Cmd::Discard);
        assert_eq!(k.press(at(t, 700)), Cmd::Start);
    }
}
