//! The note written beside a document, kept in its own file next to it
//! (`lecture.pdf.note`), so the PDF itself is never touched.
//! Positions are in sheet units: the sheet is `SHEET_W` wide and grows downwards.

use std::fmt::Write;
use std::path::PathBuf;

pub const SHEET_W: f32 = 600.0;
const HEADER: &str = "azaro-note 1";
const MAX_FILE: u64 = 20 * 1024 * 1024;

/// Two separate pages per document: a lined notebook and an empty page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Paper {
    Lined,
    Blank,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Stroke { paper: Paper, color: u32, points: Vec<(f32, f32)> },
    Text { paper: Paper, color: u32, x: f32, y: f32, text: String },
}

impl Item {
    pub fn paper(&self) -> Paper {
        match self {
            Item::Stroke { paper, .. } | Item::Text { paper, .. } => *paper,
        }
    }
}

#[derive(Debug)]
pub struct Note {
    pub path: PathBuf,
    pub items: Vec<Item>,
    pub dirty: bool,
}

impl Note {
    pub fn path_for(document: &str) -> PathBuf {
        PathBuf::from(format!("{document}.note"))
    }

    /// A file that cannot be understood is an error, never an empty note: saving over it would destroy it.
    pub fn load(path: PathBuf) -> Result<Note, String> {
        let text = match std::fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Note { path, items: Vec::new(), dirty: false }),
            Err(e) => return Err(e.to_string()),
            Ok(m) if m.len() > MAX_FILE => return Err("the note file is too big".into()),
            Ok(_) => std::fs::read_to_string(&path).map_err(|e| e.to_string())?,
        };
        let items = parse(&text).ok_or_else(|| format!("{} is not a note this version can read, it was left as it is", path.display()))?;
        Ok(Note { path, items, dirty: false })
    }

    pub fn save(&mut self) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        // opening the pane and writing nothing must not leave files lying around
        if !self.items.is_empty() || self.path.exists() {
            let tmp = PathBuf::from(format!("{}.azaro-tmp", self.path.display()));
            std::fs::write(&tmp, serialize(&self.items)).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &self.path).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                e.to_string()
            })?;
        }
        self.dirty = false;
        Ok(())
    }
}

fn serialize(items: &[Item]) -> String {
    let mut s = format!("{HEADER}\n");
    for item in items {
        let p = if item.paper() == Paper::Lined { 'l' } else { 'b' };
        match item {
            Item::Stroke { color, points, .. } => {
                let _ = write!(s, "S {p} {color:06x}");
                for (x, y) in points {
                    let _ = write!(s, " {x:.1},{y:.1}");
                }
            }
            Item::Text { color, x, y, text, .. } => {
                let t = text.replace('\\', "\\\\").replace('\r', "").replace('\n', "\\n");
                let _ = write!(s, "T {p} {color:06x} {x:.1} {y:.1} {t}");
            }
        }
        s.push('\n');
    }
    s
}

fn parse(file: &str) -> Option<Vec<Item>> {
    let mut lines = file.lines();
    if lines.next()? != HEADER {
        return None;
    }
    let num = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite() && v.abs() < 1e7);
    lines
        .filter(|l| !l.is_empty())
        .map(|line| {
            let mut head = line.splitn(4, ' ');
            let (kind, paper, color) = (head.next()?, head.next()?, head.next()?);
            let paper = match paper {
                "l" => Paper::Lined,
                "b" => Paper::Blank,
                _ => return None,
            };
            let color = u32::from_str_radix(color, 16).ok()? & 0xFF_FFFF;
            let rest = head.next()?;
            match kind {
                "S" => {
                    let points = rest.split(' ').map(|p| p.split_once(',').and_then(|(x, y)| Some((num(x)?, num(y)?)))).collect::<Option<Vec<_>>>()?;
                    Some(Item::Stroke { paper, color, points })
                }
                "T" => {
                    let mut t = rest.splitn(3, ' ');
                    let (x, y, raw) = (num(t.next()?)?, num(t.next()?)?, t.next()?);
                    let mut text = String::new();
                    let mut chars = raw.chars();
                    while let Some(c) = chars.next() {
                        if c == '\\' {
                            text.push(if chars.next()? == 'n' { '\n' } else { '\\' });
                        } else {
                            text.push(c);
                        }
                    }
                    Some(Item::Text { paper, color, x, y, text })
                }
                _ => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_survives_saving_and_a_strange_file_is_never_overwritten() {
        let doc = std::env::temp_dir().join(format!("azaro_note_{}.pdf", std::process::id()));
        let path = Note::path_for(doc.to_str().unwrap());
        let _ = std::fs::remove_file(&path);

        let mut note = Note::load(path.clone()).unwrap();
        note.dirty = true;
        note.save().unwrap();
        assert!(!path.exists(), "an empty note makes no file");

        note.items = vec![
            Item::Stroke { paper: Paper::Blank, color: 0xE61F33, points: vec![(1.0, 2.0), (3.5, 4.0)] },
            Item::Text { paper: Paper::Lined, color: 0x111111, x: 60.0, y: 28.0, text: "a \\ b\nS l 0 مرحبا".into() },
        ];
        note.dirty = true;
        note.save().unwrap();
        assert_eq!(Note::load(path.clone()).unwrap().items, note.items);

        std::fs::write(&path, "my own file").unwrap();
        assert!(Note::load(path.clone()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "my own file");
        let _ = std::fs::remove_file(&path);
    }
}
