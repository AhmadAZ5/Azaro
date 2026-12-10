//! `--script <steps> <out folder> <program> [args]`: drive one program in a hidden window and save pictures of it.
//! The terminal paints the pictures from its own cells, so nothing else on the screen can end up in them
//! and no focus or screen grabbing is needed.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use winit::keyboard::NamedKey;

/// A script that is still going after this is stopped, nobody is watching it
const LONGEST: Duration = Duration::from_secs(900);
pub const WAIT: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq)]
pub enum Step {
    /// how long each later wait may take
    Timeout(Duration),
    Wait(String),
    Type(String),
    Key(NamedKey),
    /// a cell, columns and rows from 0
    Click(usize, usize),
    ClickText(String),
    Shot(String),
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || format!("line {}: cannot read '{}'", n + 1, line.trim_end());
        let (word, rest) = line.split_once(' ').unwrap_or((line.trim_end(), ""));
        steps.push(match word {
            "timeout" => Step::Timeout(Duration::from_secs(rest.trim().parse().map_err(|_| bad())?)),
            "wait" if !rest.trim().is_empty() => Step::Wait(rest.trim().into()),
            "type" if !rest.is_empty() => Step::Type(rest.into()),
            "key" => Step::Key(match rest.trim() {
                "enter" => NamedKey::Enter,
                "esc" => NamedKey::Escape,
                "tab" => NamedKey::Tab,
                "backspace" => NamedKey::Backspace,
                "up" => NamedKey::ArrowUp,
                "down" => NamedKey::ArrowDown,
                "left" => NamedKey::ArrowLeft,
                "right" => NamedKey::ArrowRight,
                "pageup" => NamedKey::PageUp,
                "pagedown" => NamedKey::PageDown,
                _ => return Err(bad()),
            }),
            "click" if !rest.trim().is_empty() => {
                let words: Vec<&str> = rest.split_whitespace().collect();
                match words.as_slice() {
                    [c, r] if c.parse::<usize>().is_ok() && r.parse::<usize>().is_ok() => Step::Click(c.parse().map_err(|_| bad())?, r.parse().map_err(|_| bad())?),
                    _ => Step::ClickText(rest.trim().into()),
                }
            }
            // the name becomes a file name, so it may not climb out of the out folder
            "shot" if !rest.trim().is_empty() && rest.trim().chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => Step::Shot(rest.trim().into()),
            _ => return Err(bad()),
        });
    }
    if !steps.iter().any(|s| matches!(s, Step::Shot(_))) {
        return Err("a script needs at least one shot".into());
    }
    Ok(steps)
}

pub struct Script {
    pub steps: VecDeque<Step>,
    pub out: PathBuf,
    pub timeout: Duration,
    /// when the step at the front first ran
    pub since: Option<Instant>,
    /// nothing runs before this, so a program never takes our keys for a paste
    pub not_before: Instant,
    pub last_output: Instant,
    pub started: Instant,
    pub code: Option<i32>,
}

impl Script {
    pub fn load(file: &str, out: &str) -> Result<Script, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?;
        let steps = parse(&text)?;
        std::fs::create_dir_all(out).map_err(|e| format!("cannot make {out}: {e}"))?;
        let now = Instant::now();
        Ok(Script { steps: steps.into(), out: out.into(), timeout: WAIT, since: None, not_before: now + Duration::from_millis(500), last_output: now, started: now, code: None })
    }

    pub fn too_long(&self, now: Instant) -> bool {
        now.duration_since(self.started) > LONGEST
    }

    /// Writes how it ended, the caller reads this and the exit code
    pub fn finish(&mut self, failure: Option<&str>) {
        let line = failure.map_or("pass".to_string(), |why| format!("fail: {why}"));
        let written = std::fs::write(self.out.join("result.txt"), line);
        self.code = Some(if failure.is_none() && written.is_ok() { 0 } else { 1 });
    }
}

/// A picture of 0x00RRGGBB pixels as a PNG file
pub fn save_png(path: &std::path::Path, pixels: &[u32], w: u32, h: u32) -> Result<(), String> {
    let mut map = tiny_skia::Pixmap::new(w, h).ok_or("the window has no size")?;
    for (out, p) in map.data_mut().chunks_exact_mut(4).zip(pixels) {
        out.copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
    }
    map.save_png(path).map_err(|e| format!("cannot save {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_steps_and_refuses_bad_ones() {
        let steps = parse("# go\ntimeout 120\nwait Trust this folder?\ntype /setup \nkey enter\nclick 3 4\nclick Save it\nshot 1-menu\n").unwrap();
        assert_eq!(
            steps,
            vec![
                Step::Timeout(Duration::from_secs(120)),
                Step::Wait("Trust this folder?".into()),
                Step::Type("/setup ".into()),
                Step::Key(NamedKey::Enter),
                Step::Click(3, 4),
                Step::ClickText("Save it".into()),
                Step::Shot("1-menu".into()),
            ]
        );
        for bad in ["jump\nshot a", "key hyper\nshot a", "shot ../a", "timeout soon\nshot a", "wait x"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn saves_a_png() {
        let path = std::env::temp_dir().join(format!("azaro-terminal-shot-{}.png", std::process::id()));
        save_png(&path, &[0xFF0000, 0x00FF00], 2, 1).unwrap();
        assert!(std::fs::read(&path).unwrap().starts_with(b"\x89PNG"));
        std::fs::remove_file(path).unwrap();
    }
}
