//! Settings and history, kept in `data/` next to the exe so nothing goes into the user profile.

use std::fs;
use std::path::{Path, PathBuf};

pub const HOTKEYS: [&str; 5] = ["Ctrl+Space", "Ctrl+Shift+Space", "Ctrl+Alt+Space", "F8", "F9"];
pub const LANGS: [(&str, &str); 3] = [("auto", "Auto detect"), ("en", "English"), ("ar", "Arabic")];
pub const UNLOAD_MINUTES: [u64; 4] = [5, 15, 60, 0];
pub const HISTORY_MAX: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub hotkey: String,
    /// Hold the key to talk, or press once to start and again to stop
    pub hold: bool,
    pub lang: String,
    pub mic: String,
    pub model: String,
    pub history: bool,
    pub keep_clipboard: bool,
    /// 0 keeps the model loaded
    pub unload_minutes: u64,
    /// Where Log Keeper writes, empty means `data/logs`
    pub notes_dir: String,
    /// Ollama model for summaries, empty means the first installed
    pub summary_model: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: HOTKEYS[0].into(),
            hold: true,
            lang: "auto".into(),
            mic: String::new(),
            model: String::new(),
            history: true,
            keep_clipboard: false,
            unload_minutes: 5,
            notes_dir: String::new(),
            summary_model: String::new(),
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let value = value.trim();
            match key.trim() {
                "hotkey" if HOTKEYS.contains(&value) => s.hotkey = value.into(),
                "hold" => s.hold = value == "true",
                "lang" if LANGS.iter().any(|(c, _)| *c == value) => s.lang = value.into(),
                "mic" => s.mic = value.into(),
                "model" => s.model = value.into(),
                "history" => s.history = value == "true",
                "keep_clipboard" => s.keep_clipboard = value == "true",
                "notes_dir" => s.notes_dir = value.into(),
                "summary_model" => s.summary_model = value.into(),
                "unload_minutes" => s.unload_minutes = value.parse().unwrap_or(s.unload_minutes),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        format!(
            "hotkey={}\nhold={}\nlang={}\nmic={}\nmodel={}\nhistory={}\nkeep_clipboard={}\nunload_minutes={}\nnotes_dir={}\nsummary_model={}\n",
            self.hotkey, self.hold, self.lang, self.mic, self.model, self.history, self.keep_clipboard, self.unload_minutes, self.notes_dir, self.summary_model
        )
    }
}

/// A calendar day, counted from 1 January 1970
pub type Day = i64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Unknown for messages saved before dates were kept
    pub day: Option<Day>,
    pub text: String,
}

impl Entry {
    fn parse(line: &str) -> Entry {
        let dated = line.split_once('\t').and_then(|(date, rest)| Some((parse_date(date)?, rest)));
        match dated {
            Some((day, rest)) => Entry { day: Some(day), text: unescape(rest) },
            None => Entry { day: None, text: unescape(line) },
        }
    }

    fn to_line(&self) -> String {
        match self.day {
            Some(day) => {
                let (y, m, d) = civil(day);
                format!("{y:04}-{m:02}-{d:02}\t{}", escape(&self.text))
            }
            None => escape(&self.text),
        }
    }
}

pub fn day_number(year: i64, month: i64, day: i64) -> Day {
    // Counting years from March puts the leap day last
    let y = if month <= 2 { year - 1 } else { year };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn civil(day: Day) -> (i64, i64, i64) {
    let z = day + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

fn parse_date(s: &str) -> Option<Day> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| day_number(y, m, d))
}

pub fn day_label(day: Option<Day>, today: Day) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match day {
        None => "Earlier".into(),
        Some(d) if d == today => "Today".into(),
        Some(d) if d == today - 1 => "Yesterday".into(),
        Some(d) => {
            let (y, m, d) = civil(d);
            format!("{d} {} {y}", MONTHS[(m - 1) as usize])
        }
    }
}

pub struct Store {
    pub root: PathBuf,
}

impl Store {
    /// `root` is the folder holding `models/` and `data/`
    pub fn new(root: PathBuf) -> Store {
        Store { root }
    }

    fn data(&self, name: &str) -> PathBuf {
        self.root.join("data").join(name)
    }

    pub fn load(&self) -> Settings {
        Settings::parse(&fs::read_to_string(self.data("settings.txt")).unwrap_or_default())
    }

    pub fn save(&self, s: &Settings) -> Result<(), String> {
        write(&self.data("settings.txt"), &s.to_text())
    }

    pub fn models_dir(&self) -> PathBuf {
        self.root.join("models")
    }

    /// File names of the ggml models in `models/`, sorted
    pub fn models(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(self.models_dir())
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".bin"))
            .collect();
        out.sort();
        out
    }

    /// Newest first
    pub fn history(&self) -> Vec<Entry> {
        fs::read_to_string(self.data("history.txt")).unwrap_or_default().lines().map(Entry::parse).collect()
    }

    pub fn save_history(&self, entries: &[Entry]) -> Result<(), String> {
        let text: String = entries.iter().take(HISTORY_MAX).map(|e| e.to_line() + "\n").collect();
        write(&self.data("history.txt"), &text)
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Cannot save {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(fail)?;
    }
    // Write then rename, so a crash cannot leave half a file
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text).map_err(fail)?;
    fs::rename(&tmp, path).map_err(fail)
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\r', "").replace('\n', "\\n")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            },
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_bad_values() {
        let s = Settings { hotkey: "F9".into(), hold: false, lang: "ar".into(), unload_minutes: 0, ..Settings::default() };
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(Settings::parse("hotkey=Nope\nlang=xx\nunload_minutes=-1\njunk"), Settings::default());
    }

    #[test]
    fn history_days() {
        let today = day_number(2026, 12, 4);
        assert_eq!(day_number(1970, 1, 1), 0);
        for day in [today, day_number(2028, 2, 29), day_number(2027, 1, 1) - 1] {
            let e = Entry { day: Some(day), text: "a\tb\nc".into() };
            assert_eq!(Entry::parse(&e.to_line()), e);
        }
        // Lines from before dates were kept
        assert_eq!(Entry::parse("old\ttext"), Entry { day: None, text: "old\ttext".into() });
        assert_eq!(day_label(Some(today), today), "Today");
        assert_eq!(day_label(Some(day_number(2026, 11, 30)), day_number(2026, 12, 1)), "Yesterday");
        assert_eq!(day_label(Some(day_number(2026, 12, 2)), today), "2 Dec 2026");
        assert_eq!(day_label(None, today), "Earlier");
    }

    #[test]
    fn history_keeps_newlines_and_backslashes() {
        let s = "line one\nC:\\new مرحبا";
        assert!(!escape(s).contains('\n'));
        assert_eq!(unescape(&escape(s)), s);
    }
}
