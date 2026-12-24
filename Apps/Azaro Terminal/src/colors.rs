//! Colour themes and the editable `colors.txt` file for Azaro Terminal.

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Azaro,
    Midnight,
    Paper,
    Amber,
}

impl Theme {
    pub const ALL: [Theme; 4] = [Theme::Azaro, Theme::Midnight, Theme::Paper, Theme::Amber];

    pub fn key(self) -> &'static str {
        match self {
            Theme::Azaro => "azaro",
            Theme::Midnight => "midnight",
            Theme::Paper => "paper",
            Theme::Amber => "amber",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::Azaro => "Azaro",
            Theme::Midnight => "Midnight",
            Theme::Paper => "Paper",
            Theme::Amber => "Amber",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "azaro" => Some(Theme::Azaro),
            "midnight" => Some(Theme::Midnight),
            "paper" | "light" => Some(Theme::Paper),
            "amber" | "retro" => Some(Theme::Amber),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Palette {
    pub bg: u32,
    pub chrome: u32,
    pub surface: u32,
    pub border: u32,
    pub selection: u32,
    pub fg: u32,
    pub muted: u32,
    pub dim: u32,
    pub cursor: u32,
    pub accent: u32,
    pub green: u32,
    pub ram_free: u32,
    pub ansi: [u32; 16],
}

impl Default for Palette {
    fn default() -> Self {
        Self::from_theme(Theme::Azaro)
    }
}

impl Palette {
    pub fn from_theme(theme: Theme) -> Self {
        match theme {
            Theme::Azaro => Self {
                bg: 0x000000,
                chrome: 0x0B0B0B,
                surface: 0x121212,
                border: 0x262626,
                selection: 0x2B2B2B,
                fg: 0xEDEDED,
                muted: 0x9A9A9A,
                dim: 0x565656,
                cursor: 0xFFF601,
                accent: 0x00F1E7,
                green: 0x3DFF7A,
                ram_free: 0x2E2E2E,
                ansi: [
                    0x2E2E2E, 0xFF4D5E, 0x3DFF7A, 0xFFF601, 0x4D9DFF, 0xFF5CF0, 0x00F1E7, 0xD0D0D0,
                    0x767676, 0xFF7A86, 0x7DFFA6, 0xFFFA73, 0x85BCFF, 0xFF8FF5, 0x6BFFF7, 0xFFFFFF,
                ],
            },
            Theme::Midnight => Self {
                bg: 0x0B0F17,
                chrome: 0x101622,
                surface: 0x161F30,
                border: 0x26344D,
                selection: 0x2A3B59,
                fg: 0xE6EDF7,
                muted: 0x8FA1B8,
                dim: 0x56677D,
                cursor: 0xFFCC66,
                accent: 0x5CCFE6,
                green: 0x6AD48F,
                ram_free: 0x26344D,
                ansi: [
                    0x1E293B, 0xF27983, 0x6AD48F, 0xFFCC66, 0x73B8FF, 0xD4BFFF, 0x5CCFE6, 0xCBD5E1,
                    0x475569, 0xFF949E, 0x8CE6AA, 0xFFE099, 0x99CCFF, 0xE2D4FF, 0x80E5FF, 0xF8FAFC,
                ],
            },
            Theme::Paper => Self {
                bg: 0xF7F5F0,
                chrome: 0xECE8DF,
                surface: 0xE3DED3,
                border: 0xC9C2B4,
                selection: 0xD6D0C2,
                fg: 0x1A1A1A,
                muted: 0x5C584E,
                dim: 0x8A8478,
                cursor: 0xC44D00,
                accent: 0x006B76,
                green: 0x1E7A44,
                ram_free: 0xD8D2C5,
                ansi: [
                    0x1A1A1A, 0xB82E2E, 0x1E7A44, 0x9E6B00, 0x1F5CA8, 0x8C3299, 0x006B76, 0xCFC9BC,
                    0x5C584E, 0xD63E3E, 0x279957, 0xBD8100, 0x2B74CC, 0xAB42B8, 0x008A99, 0xFFFFFF,
                ],
            },
            Theme::Amber => Self {
                bg: 0x0E0A05,
                chrome: 0x161008,
                surface: 0x20170B,
                border: 0x3A2A15,
                selection: 0x422F16,
                fg: 0xFFB84D,
                muted: 0xB87D2E,
                dim: 0x734D1C,
                cursor: 0xFFD27D,
                accent: 0xFF9E2C,
                green: 0x8AD96B,
                ram_free: 0x332411,
                ansi: [
                    0x2A1E0F, 0xFF6B4A, 0x8AD96B, 0xFFD27D, 0xE6A15C, 0xE67E66, 0xFFB84D, 0xF0C98D,
                    0x6B4B24, 0xFF8C73, 0xA8E88E, 0xFFE3A8, 0xF2BC85, 0xF29B88, 0xFFCE7A, 0xFFF2DB,
                ],
            },
        }
    }

    /// Parses editable `key = #RRGGBB` overrides on top of `base`.
    /// Any malformed line, unknown key, or bad hex value rejects the file so callers fall back cleanly.
    pub fn parse(text: &str, base: Theme) -> Result<Self, String> {
        let mut pal = Self::from_theme(base);
        for (idx, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("");
            // Keep `#RRGGBB` hex literals after `=` intact by only stripping whole-line comments first.
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
                continue;
            }
            let _ = line;
            let Some((k, v)) = trimmed.split_once('=') else {
                return Err(format!("colors.txt line {}: expected key = #RRGGBB", idx + 1));
            };
            let key = k.trim().to_ascii_lowercase();
            let val = parse_hex(v).ok_or_else(|| format!("colors.txt line {}: invalid colour for {key}", idx + 1))?;
            if !pal.set_key(&key, val) {
                return Err(format!("colors.txt line {}: unknown colour key {key}", idx + 1));
            }
        }
        Ok(pal)
    }

    pub fn parse_or_default(text: &str, base: Theme) -> (Self, Option<String>) {
        match Self::parse(text, base) {
            Ok(p) => (p, None),
            Err(e) => (Self::from_theme(base), Some(format!("bad colors.txt ({e}), using defaults"))),
        }
    }

    pub fn set_key(&mut self, key: &str, val: u32) -> bool {
        match key {
            "bg" => self.bg = val,
            "chrome" => self.chrome = val,
            "surface" => self.surface = val,
            "border" => self.border = val,
            "selection" => self.selection = val,
            "fg" => self.fg = val,
            "muted" => self.muted = val,
            "dim" => self.dim = val,
            "cursor" | "yellow" => self.cursor = val,
            "accent" | "aqua" => self.accent = val,
            "green" => self.green = val,
            "ram_free" => self.ram_free = val,
            _ if key.starts_with("ansi") => {
                let Ok(i) = key[4..].parse::<usize>() else { return false };
                if i >= 16 {
                    return false;
                }
                self.ansi[i] = val;
            }
            _ => return false,
        }
        true
    }

    pub fn to_text(self) -> String {
        let mut out = String::from("# Azaro Terminal colours (#RRGGBB)\n");
        let named = [
            ("bg", self.bg),
            ("chrome", self.chrome),
            ("surface", self.surface),
            ("border", self.border),
            ("selection", self.selection),
            ("fg", self.fg),
            ("muted", self.muted),
            ("dim", self.dim),
            ("cursor", self.cursor),
            ("accent", self.accent),
            ("green", self.green),
            ("ram_free", self.ram_free),
        ];
        for (k, v) in named {
            out.push_str(&format!("{k} = #{v:06X}\n"));
        }
        for (i, v) in self.ansi.iter().enumerate() {
            out.push_str(&format!("ansi{i} = #{v:06X}\n"));
        }
        out
    }

    pub fn load(base: Theme) -> (Self, Option<String>) {
        let Some(p) = file() else {
            return (Self::from_theme(base), None);
        };
        match std::fs::read_to_string(&p) {
            Ok(text) => Self::parse_or_default(&text, base),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let pal = Self::from_theme(base);
                let _ = std::fs::write(&p, pal.to_text());
                (pal, None)
            }
            Err(_) => (Self::from_theme(base), Some("could not read colors.txt, using defaults".into())),
        }
    }

    pub fn save(self) {
        if let Some(p) = file() {
            let _ = std::fs::write(p, self.to_text());
        }
    }

    pub fn ensure_file(self) -> Option<PathBuf> {
        let p = file()?;
        if !p.exists() {
            let _ = std::fs::write(&p, self.to_text());
        }
        Some(p)
    }

    pub fn swatches(self) -> [u32; 25] {
        [
            self.bg, self.chrome, self.surface, self.border, self.fg, self.muted, self.cursor, self.accent, self.green,
            self.ansi[0], self.ansi[1], self.ansi[2], self.ansi[3], self.ansi[4], self.ansi[5], self.ansi[6], self.ansi[7],
            self.ansi[8], self.ansi[9], self.ansi[10], self.ansi[11], self.ansi[12], self.ansi[13], self.ansi[14], self.ansi[15],
        ]
    }
}

fn parse_hex(s: &str) -> Option<u32> {
    let hex = s.trim().strip_prefix('#').or_else(|| s.trim().strip_prefix("0x")).or_else(|| s.trim().strip_prefix("0X"))?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

pub fn file() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.join("azaro-terminal-data");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("colors.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_round_trips_and_partial_overrides_work() {
        let p = Palette::from_theme(Theme::Midnight);
        assert_eq!(Palette::parse(&p.to_text(), Theme::Azaro).unwrap(), p);

        let partial = "# comment\nbg = #102030\nansi3 = 0xAABBCC\n";
        let (loaded, err) = Palette::parse_or_default(partial, Theme::Paper);
        assert!(err.is_none());
        assert_eq!(loaded.bg, 0x102030);
        assert_eq!(loaded.ansi[3], 0xAABBCC);
        assert_eq!(loaded.fg, Palette::from_theme(Theme::Paper).fg);
    }

    #[test]
    fn bad_color_file_falls_back_to_theme_defaults() {
        let expected = Palette::from_theme(Theme::Azaro);
        for bad in ["not a color file", "bg = #12345", "bg = banana\nfg = #FFFFFF", "unknown_key = #112233", "ansi16 = #112233"] {
            let (pal, err) = Palette::parse_or_default(bad, Theme::Azaro);
            assert_eq!(pal, expected, "input {bad:?} should fall back cleanly");
            assert!(err.is_some());
        }
    }
}
