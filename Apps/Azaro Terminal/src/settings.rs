//! User settings, saved as `key = on/off` lines next to the exe.

use std::path::PathBuf;

use crate::colors::Theme;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub sound: bool,
    pub done_rings: bool,
    pub stats: bool,
    pub sidebar: bool,
    pub rtl: bool,
    pub theme: Theme,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { sound: true, done_rings: true, stats: true, sidebar: true, rtl: true, theme: Theme::Azaro }
    }
}

/// Every toggle the settings panel shows, in order: label, then the field it flips.
pub const TOGGLES: [(&str, fn(&mut Settings) -> &mut bool); 5] = [
    ("Sound when an agent needs you", |s| &mut s.sound),
    ("Ring when an agent finishes", |s| &mut s.done_rings),
    ("PC stats", |s| &mut s.stats),
    ("Sidebar", |s| &mut s.sidebar),
    ("Arabic right to left", |s| &mut s.rtl),
];

const KEYS: [&str; 5] = ["sound", "done_rings", "stats", "sidebar", "rtl"];

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let key = k.trim();
            if key == "theme" {
                if let Some(t) = Theme::from_key(v) {
                    s.theme = t;
                }
                continue;
            }
            let on = matches!(v.trim(), "on" | "true" | "yes");
            if let Some(i) = KEYS.iter().position(|known| *known == key) {
                *TOGGLES[i].1(&mut s) = on;
            }
        }
        s
    }

    pub fn to_text(mut self) -> String {
        let mut out: String = KEYS.iter().enumerate().map(|(i, k)| format!("{k} = {}\n", if *TOGGLES[i].1(&mut self) { "on" } else { "off" })).collect();
        out.push_str(&format!("theme = {}\n", self.theme.key()));
        out
    }

    pub fn load() -> Settings {
        file().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Settings::parse(&t)).unwrap_or_default()
    }

    pub fn save(self) {
        if let Some(p) = file() {
            let _ = std::fs::write(p, self.to_text());
        }
    }
}

/// `azaro-terminal-data/settings.txt` beside the exe. A folder we can't write to means
/// settings just aren't saved, rather than falling back to a profile folder on C.
fn file() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.join("azaro-terminal-data");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("settings.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = Settings { sound: false, done_rings: true, stats: false, sidebar: true, rtl: false, theme: Theme::Paper };
        assert_eq!(Settings::parse(&s.to_text()), s);
        // unknown keys and junk are ignored, missing keys keep their defaults
        assert_eq!(Settings::parse("sound = off\ntheme = bogus\nfoo = on\nnonsense"), Settings { sound: false, ..Settings::default() });
        assert_eq!(Settings::parse(""), Settings::default());
    }
}
