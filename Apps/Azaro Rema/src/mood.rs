// Emotion, idle/away timing, and paper-doll motion state machine for Azaro Rema.

use std::f32::consts::PI;

pub const IDLE_SECS: f64 = 45.0;
pub const AWAY_SECS: f64 = 180.0;
pub const CLAP_SECS: f64 = 3.2;
pub const WORRIED_SECS: f64 = 4.0;
pub const GIGGLE_SECS: f64 = 3.0;
pub const TALK_SECS: f64 = 6.0;
pub const WALK_SECS: f64 = 1.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceMood {
    Calm,
    Happy,
    Talking,
    Sleepy,
    Giggle,
    Worried,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlinkState {
    Open,
    Half,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayKind {
    None,
    Sparkles,
    Hearts,
    Zzz,
    Sweat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionKind {
    ClapBounce,
    TalkingBob,
    GiggleBounce,
    WorriedShiver,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FramePose {
    pub mood: FaceMood,
    pub blink: BlinkState,
    pub mouth_open: bool,
    pub overlay: OverlayKind,
    pub dx: f32,
    pub dy: f32,
    pub tilt_rad: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Calm,
    Reacting {
        mood: FaceMood,
        overlay: OverlayKind,
        motion: MotionKind,
        remaining: f64,
    },
    Sleepy,
    WalkOut {
        progress: f32,
    },
    Away,
    WalkIn {
        progress: f32,
    },
}

pub struct MoodMachine {
    state: State,
    elapsed: f64,
    force_idle: bool,
}

impl Default for MoodMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl MoodMachine {
    pub fn new() -> Self {
        Self { state: State::Calm, elapsed: 0.0, force_idle: false }
    }

    pub fn apply_event(&mut self, event: &str) {
        self.force_idle = false;
        match event.trim().to_ascii_lowercase().as_str() {
            "done" | "clap" | "happy" => {
                self.state = State::Reacting {
                    mood: FaceMood::Happy,
                    overlay: OverlayKind::Sparkles,
                    motion: MotionKind::ClapBounce,
                    remaining: CLAP_SECS,
                };
            }
            "failed" | "fail" | "error" | "worried" => {
                self.state = State::Reacting {
                    mood: FaceMood::Worried,
                    overlay: OverlayKind::Sweat,
                    motion: MotionKind::WorriedShiver,
                    remaining: WORRIED_SECS,
                };
            }
            "giggle" | "hearts" => {
                self.state = State::Reacting {
                    mood: FaceMood::Giggle,
                    overlay: OverlayKind::Hearts,
                    motion: MotionKind::GiggleBounce,
                    remaining: GIGGLE_SECS,
                };
            }
            "talking" | "talk" => {
                self.state = State::Reacting {
                    mood: FaceMood::Talking,
                    overlay: OverlayKind::None,
                    motion: MotionKind::TalkingBob,
                    remaining: TALK_SECS,
                };
            }
            "idle" | "sleepy" => {
                self.force_idle = true;
                self.state = State::Sleepy;
            }
            "away" | "leave" => {
                if !matches!(self.state, State::Away | State::WalkOut { .. }) {
                    self.state = State::WalkOut { progress: 0.0 };
                }
            }
            "back" | "wake" | "calm" => {
                self.state = if matches!(self.state, State::Away | State::WalkOut { .. }) {
                    State::WalkIn { progress: 0.0 }
                } else {
                    State::Calm
                };
            }
            _ => {}
        }
    }

    /// Mouth moves for this long, used for each bubble page while she talks
    pub fn speak(&mut self, secs: f64) {
        self.force_idle = false;
        if matches!(self.state, State::Away | State::WalkOut { .. }) {
            self.state = State::WalkIn { progress: 0.0 };
            return;
        }
        self.state = State::Reacting { mood: FaceMood::Talking, overlay: OverlayKind::None, motion: MotionKind::TalkingBob, remaining: secs.max(0.8) };
    }

    pub fn update(&mut self, dt: f64, system_idle_secs: f64, chat_active: bool) {
        let dt = dt.clamp(0.0, 0.25);
        self.elapsed += dt;

        if !self.force_idle && (chat_active || system_idle_secs < 1.5) {
            match self.state {
                State::Away => self.state = State::WalkIn { progress: 0.0 },
                State::WalkOut { progress } => self.state = State::WalkIn { progress: 1.0 - progress },
                State::Sleepy => self.state = State::Calm,
                _ => {}
            }
        }

        match &mut self.state {
            State::Reacting { remaining, .. } => {
                *remaining -= dt;
                if *remaining <= 0.0 {
                    self.state = if system_idle_secs >= AWAY_SECS {
                        State::WalkOut { progress: 0.0 }
                    } else if system_idle_secs >= IDLE_SECS {
                        State::Sleepy
                    } else {
                        State::Calm
                    };
                }
            }
            State::Calm => {
                if !chat_active && system_idle_secs >= AWAY_SECS {
                    self.state = State::WalkOut { progress: 0.0 };
                } else if !chat_active && system_idle_secs >= IDLE_SECS {
                    self.state = State::Sleepy;
                }
            }
            State::Sleepy => {
                if !chat_active && system_idle_secs >= AWAY_SECS {
                    self.state = State::WalkOut { progress: 0.0 };
                }
            }
            State::WalkOut { progress } => {
                *progress += (dt / WALK_SECS) as f32;
                if *progress >= 1.0 {
                    self.state = State::Away;
                }
            }
            State::WalkIn { progress } => {
                *progress += (dt / WALK_SECS) as f32;
                if *progress >= 1.0 {
                    self.state = State::Calm;
                }
            }
            State::Away => {}
        }
    }

    pub fn is_away(&self) -> bool {
        matches!(self.state, State::Away)
    }

    pub fn is_animating(&self) -> bool {
        matches!(self.state, State::Reacting { .. } | State::WalkOut { .. } | State::WalkIn { .. })
    }

    pub fn time(&self) -> f32 {
        self.elapsed as f32
    }

    pub fn pose(&self, slide_distance: f32, thinking: bool) -> FramePose {
        let t = self.elapsed as f32;
        let blink_cycle = t % 4.2;
        let auto_blink = if blink_cycle < 4.02 {
            BlinkState::Open
        } else if blink_cycle < 4.07 {
            BlinkState::Half
        } else if blink_cycle < 4.15 {
            BlinkState::Closed
        } else {
            BlinkState::Half
        };

        if thinking && matches!(self.state, State::Calm | State::Sleepy) {
            return FramePose {
                mood: FaceMood::Talking,
                blink: auto_blink,
                mouth_open: ((t * 5.0) as u32).is_multiple_of(2),
                overlay: OverlayKind::None,
                dx: 0.0,
                dy: -(t * 4.5).sin().abs() * 3.0,
                tilt_rad: (t * 2.4).sin() * 0.025,
                scale_x: 1.0,
                scale_y: 1.0,
                visible: true,
            };
        }

        match self.state {
            State::Calm => FramePose {
                mood: FaceMood::Calm,
                blink: auto_blink,
                mouth_open: false,
                overlay: OverlayKind::None,
                dx: 0.0,
                dy: (t * 1.8).sin() * 2.2,
                tilt_rad: (t * 0.9).sin() * 0.012,
                scale_x: 1.0,
                scale_y: 1.0,
                visible: true,
            },
            State::Reacting { mood, overlay, motion, .. } => {
                let (dy, tilt, sx, sy, mouth_open) = match motion {
                    MotionKind::ClapBounce => {
                        let phase = (t * 3.4 * PI).sin();
                        let squash = 1.0 + (1.0 - phase.abs()) * 0.035;
                        (-phase.abs() * 14.0, (t * 5.0).sin() * 0.03, squash, 2.0 - squash, false)
                    }
                    MotionKind::GiggleBounce => {
                        let phase = (t * 3.0 * PI).sin();
                        (-phase.abs() * 10.0, (t * 6.0).sin() * 0.04, 1.02, 0.98, false)
                    }
                    MotionKind::TalkingBob => {
                        (-(t * 6.0).sin().abs() * 3.5, (t * 2.5).sin() * 0.02, 1.0, 1.0, ((t * 7.0) as u32).is_multiple_of(2))
                    }
                    MotionKind::WorriedShiver => (1.5, (t * 28.0).sin() * 0.016 - 0.02, 0.99, 1.01, false),
                };
                let blink = match mood {
                    FaceMood::Giggle => BlinkState::Closed,
                    FaceMood::Worried => BlinkState::Half,
                    _ => auto_blink,
                };
                FramePose { mood, blink, mouth_open, overlay, dx: 0.0, dy, tilt_rad: tilt, scale_x: sx, scale_y: sy, visible: true }
            }
            State::Sleepy => FramePose {
                mood: FaceMood::Sleepy,
                blink: if (t % 3.5) < 0.7 { BlinkState::Closed } else { BlinkState::Half },
                mouth_open: false,
                overlay: OverlayKind::Zzz,
                dx: 0.0,
                dy: (t * 1.1).cos() * 2.0 + 3.0,
                tilt_rad: (t * 1.1).sin() * 0.035,
                scale_x: 1.0,
                scale_y: 1.0,
                visible: true,
            },
            State::WalkOut { progress } => {
                let p = progress.clamp(0.0, 1.0);
                let step = (p * PI * 4.0).sin();
                FramePose {
                    mood: FaceMood::Calm,
                    blink: auto_blink,
                    mouth_open: false,
                    overlay: OverlayKind::None,
                    dx: p * slide_distance,
                    dy: -step.abs() * 11.0,
                    tilt_rad: step * 0.065,
                    scale_x: 1.0,
                    scale_y: 1.0,
                    visible: true,
                }
            }
            State::WalkIn { progress } => {
                let p = progress.clamp(0.0, 1.0);
                let step = (p * PI * 4.0).sin();
                FramePose {
                    mood: FaceMood::Happy,
                    blink: auto_blink,
                    mouth_open: false,
                    overlay: OverlayKind::None,
                    dx: (1.0 - p) * slide_distance,
                    dy: -step.abs() * 11.0,
                    tilt_rad: step * 0.065,
                    scale_x: 1.0,
                    scale_y: 1.0,
                    visible: true,
                }
            }
            State::Away => FramePose {
                mood: FaceMood::Calm,
                blink: BlinkState::Open,
                mouth_open: false,
                overlay: OverlayKind::None,
                dx: slide_distance,
                dy: 0.0,
                tilt_rad: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                visible: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_maps_to_clap_fake_with_sparkles() {
        let mut m = MoodMachine::new();
        m.apply_event("done");
        m.update(0.15, 0.0, false);
        let p = m.pose(300.0, false);
        assert_eq!(p.mood, FaceMood::Happy);
        assert_eq!(p.overlay, OverlayKind::Sparkles);
        assert!(p.dy < 0.0);
    }

    #[test]
    fn failed_maps_to_worried_with_sweat() {
        let mut m = MoodMachine::new();
        m.apply_event("failed");
        let p = m.pose(300.0, false);
        assert_eq!(p.mood, FaceMood::Worried);
        assert_eq!(p.overlay, OverlayKind::Sweat);
    }

    #[test]
    fn idle_maps_to_sleepy_with_zzz() {
        let mut m = MoodMachine::new();
        m.update(0.1, IDLE_SECS + 1.0, false);
        let p = m.pose(300.0, false);
        assert_eq!(p.mood, FaceMood::Sleepy);
        assert_eq!(p.overlay, OverlayKind::Zzz);
    }

    #[test]
    fn away_walks_off_screen_and_returns_on_input() {
        let mut m = MoodMachine::new();
        m.update(0.1, AWAY_SECS + 1.0, false);
        m.update(0.2, AWAY_SECS + 1.0, false);
        let mid_out = m.pose(300.0, false);
        assert!(mid_out.visible && mid_out.dx > 0.0 && mid_out.dy <= 0.0);
        for _ in 0..10 {
            m.update(0.2, AWAY_SECS + 5.0, false);
        }
        assert!(m.is_away());
        assert!(!m.pose(300.0, false).visible);

        m.update(0.2, 0.2, false);
        let mid_in = m.pose(300.0, false);
        assert!(mid_in.visible && mid_in.dx < 300.0);
        for _ in 0..10 {
            m.update(0.2, 0.2, false);
        }
        assert!(!m.is_away());
        assert_eq!(m.pose(300.0, false).dx, 0.0);
    }
}
