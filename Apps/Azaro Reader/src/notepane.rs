//! The white page beside the document: typing, pen, eraser, undo.
//! Everything here is in pane pixels, `note.rs` keeps the content in sheet units.

use crate::note::{Item, Note, Paper, SHEET_W};
use crate::ui::{self, Rect, Ui};
use tiny_skia::{Color, LineCap, LineJoin, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};
use winit::keyboard::{Key, NamedKey};

const LINE: f32 = 28.0;
const FONT: f32 = 18.0;
const MARGIN: f32 = 56.0;
const ERASE: f32 = 9.0;
const COLORS: [u32; 5] = [0x111111, 0xE61F33, 0x3B82F6, 0x1E9E3A, 0xFF9A3C];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PaneTool {
    Type,
    Pen,
    Erase,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Button {
    Paper(Paper),
    Tool(PaneTool),
    Color(u32),
    Undo,
    Redo,
    Close,
}

enum Drag {
    Pen,
    Erase,
}

/// Where the sheet sits inside a pane of a given size.
struct Sheet {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    /// pixels per sheet unit
    s: f32,
}

#[derive(Default)]
pub struct NotePane {
    pub paper: Option<Paper>,
    note: Option<Note>,
    /// notes whose file could not be written, kept so switching documents never loses them
    unsaved: Vec<Note>,
    tool: Option<PaneTool>,
    color: usize,
    scroll: f32,
    /// the item being typed into
    typing: Option<usize>,
    drag: Option<Drag>,
    undo: Vec<Vec<Item>>,
    redo: Vec<Vec<Item>>,
    /// the keyboard belongs to the note
    pub focused: bool,
}

fn header_h(k: f32) -> f32 {
    68.0 * k
}

fn sheet(w: f32, h: f32, k: f32) -> Sheet {
    let (x, y) = (8.0 * k, header_h(k));
    let sw = (w - 16.0 * k).max(1.0);
    Sheet { x, y, w: sw, h: (h - y - 8.0 * k).max(1.0), s: sw / SHEET_W }
}

fn buttons(w: f32, k: f32) -> Vec<(Rect, Button)> {
    let b = 28.0 * k;
    let mut out = vec![
        (Rect::new(8.0 * k, 5.0 * k, 64.0 * k, b), Button::Paper(Paper::Lined)),
        (Rect::new(76.0 * k, 5.0 * k, 54.0 * k, b), Button::Paper(Paper::Blank)),
        (Rect::new(w - b - 6.0 * k, 5.0 * k, b, b), Button::Close),
    ];
    let y = 37.0 * k;
    let mut x = 8.0 * k;
    for t in [PaneTool::Type, PaneTool::Pen, PaneTool::Erase] {
        out.push((Rect::new(x, y, b, b), Button::Tool(t)));
        x += b + 2.0 * k;
    }
    x += 6.0 * k;
    for c in COLORS {
        out.push((Rect::new(x, y, 20.0 * k, b), Button::Color(c)));
        x += 20.0 * k;
    }
    x += 6.0 * k;
    for a in [Button::Undo, Button::Redo] {
        out.push((Rect::new(x, y, b, b), a));
        x += b + 2.0 * k;
    }
    out
}

/// Text broken to fit between `x` and the right edge of the sheet.
fn wrapped(ui: &Ui, text: &str, x: f32) -> Vec<String> {
    let max = (SHEET_W - x - 8.0).max(60.0);
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split_inclusive(' ') {
            if !cur.is_empty() && ui.width(&format!("{cur}{word}"), FONT) > max {
                lines.push(std::mem::take(&mut cur));
            }
            for ch in word.chars() {
                cur.push(ch);
                if cur.chars().count() > 1 && ui.width(&cur, FONT) > max {
                    cur.pop();
                    lines.push(std::mem::replace(&mut cur, ch.to_string()));
                }
            }
        }
        lines.push(cur);
    }
    lines
}

fn near_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy) <= ERASE
}

fn hits(ui: &Ui, item: &Item, p: (f32, f32)) -> bool {
    match item {
        Item::Stroke { points, .. } => points.iter().zip(points.iter().skip(1).chain(points.last())).any(|(a, b)| near_segment(p, *a, *b)),
        Item::Text { x, y, text, .. } => {
            let lines = wrapped(ui, text, *x);
            let w = lines.iter().map(|l| ui.width(l, FONT)).fold(24.0, f32::max);
            p.0 >= *x - 4.0 && p.0 <= *x + w + 4.0 && p.1 >= *y && p.1 <= *y + lines.len() as f32 * LINE
        }
    }
}

impl NotePane {
    pub fn width(&self, window: f64, k: f64) -> f64 {
        if self.paper.is_none() {
            return 0.0;
        }
        (window * 0.4).clamp(300.0 * k, 620.0 * k).min(window * 0.6).floor()
    }

    fn tool(&self) -> PaneTool {
        self.tool.unwrap_or(PaneTool::Type)
    }

    /// Opens `paper` for `document`, closes it when it is already showing.
    pub fn toggle(&mut self, paper: Paper, document: &str) -> Result<(), String> {
        if self.paper == Some(paper) {
            self.finish();
            self.paper = None;
            self.focused = false;
            return self.flush();
        }
        self.finish();
        self.load(document)?;
        self.paper = Some(paper);
        self.scroll = 0.0;
        self.focused = true;
        Ok(())
    }

    /// Switches to the note of `document`, writing the previous one first.
    pub fn load(&mut self, document: &str) -> Result<(), String> {
        let path = Note::path_for(document);
        if self.note.as_ref().is_some_and(|n| n.path == path) {
            return Ok(());
        }
        self.finish();
        if let Some(mut old) = self.note.take() {
            if old.save().is_err() {
                self.unsaved.push(old);
            }
        }
        self.undo.clear();
        self.redo.clear();
        self.scroll = 0.0;
        self.note = Some(match self.unsaved.iter().position(|n| n.path == path) {
            Some(i) => self.unsaved.remove(i),
            None => Note::load(path).inspect_err(|_| self.paper = None)?,
        });
        Ok(())
    }

    /// Writes everything not yet on disk.
    pub fn flush(&mut self) -> Result<(), String> {
        let mut result = match &mut self.note {
            Some(n) => n.save(),
            None => Ok(()),
        };
        self.unsaved.retain_mut(|n| match n.save() {
            Ok(()) => false,
            Err(e) => {
                result = Err(e);
                true
            }
        });
        result.map_err(|e| format!("Could not save your note: {e}"))
    }

    fn remember(&mut self) {
        let Some(n) = &self.note else { return };
        if self.undo.len() >= 100 {
            self.undo.remove(0);
        }
        self.undo.push(n.items.clone());
        self.redo.clear();
    }

    fn changed(&mut self) {
        if let Some(n) = &mut self.note {
            n.dirty = true;
        }
    }

    /// Ends typing; a box left empty disappears.
    pub fn finish(&mut self) {
        self.drag = None;
        let Some(i) = self.typing.take() else { return };
        let Some(n) = &mut self.note else { return };
        if matches!(n.items.get(i), Some(Item::Text { text, .. }) if text.trim().is_empty()) {
            n.items.remove(i);
        }
        // clicking into a box and out again is not a step to undo
        if self.undo.last() == Some(&n.items) {
            self.undo.pop();
        }
    }

    fn step(&mut self, back: bool) {
        self.finish();
        let Some(n) = &mut self.note else { return };
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(items) = from.pop() {
            to.push(std::mem::replace(&mut n.items, items));
            n.dirty = true;
        }
    }

    fn point(&self, sh: &Sheet, x: f32, y: f32) -> (f32, f32) {
        (((x - sh.x) / sh.s).clamp(0.0, SHEET_W), ((y - sh.y) / sh.s + self.scroll).max(0.0))
    }

    fn erase(&mut self, ui: &Ui, p: (f32, f32)) {
        let (Some(paper), Some(n)) = (self.paper, &self.note) else { return };
        let Some(i) = n.items.iter().rposition(|it| it.paper() == paper && hits(ui, it, p)) else { return };
        // one drag of the eraser is one undo step
        if !matches!(self.drag, Some(Drag::Erase)) {
            self.remember();
            self.drag = Some(Drag::Erase);
        }
        if let Some(n) = &mut self.note {
            n.items.remove(i);
        }
        self.changed();
    }

    pub fn press(&mut self, ui: &Ui, x: f32, y: f32, w: f32, h: f32, k: f32) -> Result<(), String> {
        self.focused = true;
        if let Some((_, button)) = buttons(w, k).into_iter().find(|(r, _)| r.contains(x, y)) {
            match button {
                Button::Paper(p) => {
                    self.finish();
                    self.paper = Some(p);
                    self.scroll = 0.0;
                }
                Button::Tool(t) => {
                    self.finish();
                    self.tool = Some(t);
                }
                Button::Color(c) => {
                    self.color = COLORS.iter().position(|&v| v == c).unwrap_or(0);
                    if let (Some(i), Some(n)) = (self.typing, &mut self.note) {
                        if let Some(Item::Text { color, .. }) = n.items.get_mut(i) {
                            *color = c;
                            n.dirty = true;
                        }
                    }
                }
                Button::Undo => self.step(true),
                Button::Redo => self.step(false),
                Button::Close => {
                    self.finish();
                    self.paper = None;
                    self.focused = false;
                }
            }
            return self.flush();
        }
        let sh = sheet(w, h, k);
        if y < sh.y || self.note.is_none() {
            return Ok(());
        }
        let p = self.point(&sh, x, y);
        let Some(paper) = self.paper else { return Ok(()) };
        let color = COLORS[self.color];
        self.finish();
        match self.tool() {
            PaneTool::Pen => {
                self.remember();
                if let Some(n) = &mut self.note {
                    n.items.push(Item::Stroke { paper, color, points: vec![p] });
                }
                self.drag = Some(Drag::Pen);
                self.changed();
            }
            PaneTool::Erase => self.erase(ui, p),
            PaneTool::Type => {
                self.remember();
                let Some(n) = &mut self.note else { return Ok(()) };
                let existing = n.items.iter().rposition(|it| it.paper() == paper && matches!(it, Item::Text { .. }) && hits(ui, it, p));
                self.typing = existing.or_else(|| {
                    // on lined paper the text sits on a line
                    let ty = if paper == Paper::Lined { (p.1 / LINE).floor() * LINE } else { (p.1 - LINE / 2.0).max(0.0) };
                    n.items.push(Item::Text { paper, color, x: p.0.min(SHEET_W - 60.0), y: ty, text: String::new() });
                    Some(n.items.len() - 1)
                });
            }
        }
        Ok(())
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn drag(&mut self, ui: &Ui, x: f32, y: f32, w: f32, h: f32, k: f32) {
        let p = self.point(&sheet(w, h, k), x, y.max(header_h(k)));
        match self.drag {
            Some(Drag::Pen) => {
                if let Some(Item::Stroke { points, .. }) = self.note.as_mut().and_then(|n| n.items.last_mut()) {
                    points.push(p);
                }
                self.changed();
            }
            Some(Drag::Erase) => self.erase(ui, p),
            None => {}
        }
    }

    pub fn release(&mut self) -> Result<(), String> {
        if self.drag.take().is_some() {
            return self.flush();
        }
        Ok(())
    }

    /// Lowest used point of the showing page, in sheet units.
    fn bottom(&self, ui: &Ui) -> f32 {
        let (Some(paper), Some(n)) = (self.paper, &self.note) else { return 0.0 };
        n.items
            .iter()
            .filter(|it| it.paper() == paper)
            .map(|it| match it {
                Item::Stroke { points, .. } => points.iter().map(|p| p.1).fold(0.0, f32::max),
                Item::Text { x, y, text, .. } => y + wrapped(ui, text, *x).len() as f32 * LINE,
            })
            .fold(0.0, f32::max)
    }

    /// `dy` in pixels, positive moves towards the top.
    pub fn wheel(&mut self, ui: &Ui, dy: f32, w: f32, h: f32, k: f32) {
        // scrolling stops once the last thing written reaches the top, so there is always fresh paper
        self.scroll = (self.scroll - dy / sheet(w, h, k).s).clamp(0.0, self.bottom(ui));
    }

    /// True when the key belonged to the note.
    pub fn key(&mut self, key: &Key, text: Option<&str>, ctrl: bool, shift: bool, pasted: impl Fn() -> Option<String>) -> bool {
        if !self.focused || self.paper.is_none() {
            return false;
        }
        if ctrl {
            let Key::Character(c) = key else { return false };
            match c.to_lowercase().as_str() {
                "z" => self.step(!shift),
                "y" => self.step(false),
                "v" if self.typing.is_some() => {
                    if let Some(t) = pasted() {
                        self.insert(&t.replace('\r', ""));
                    }
                }
                _ => return false,
            }
            return true;
        }
        if self.typing.is_none() {
            return false;
        }
        match key {
            Key::Named(NamedKey::Escape) => self.finish(),
            Key::Named(NamedKey::Enter) => self.insert("\n"),
            Key::Named(NamedKey::Backspace) => {
                if let Some((i, n)) = self.typing.zip(self.note.as_mut()) {
                    if let Some(Item::Text { text, .. }) = n.items.get_mut(i) {
                        text.pop();
                        n.dirty = true;
                    }
                }
            }
            _ => {
                if let Some(t) = text.filter(|t| t.chars().all(|c| !c.is_control())) {
                    self.insert(t);
                }
            }
        }
        true
    }

    fn insert(&mut self, s: &str) {
        let Some((i, n)) = self.typing.zip(self.note.as_mut()) else { return };
        if let Some(Item::Text { text, .. }) = n.items.get_mut(i) {
            let room = 4000usize.saturating_sub(text.chars().count());
            text.extend(s.chars().take(room));
            n.dirty = true;
        }
    }

    pub fn draw(&self, ui: &Ui, w: f32, h: f32, k: f32) -> Option<Pixmap> {
        let paper = self.paper?;
        let mut pm = Pixmap::new(w as u32, h as u32)?;
        ui::fill(&mut pm, Rect::new(0.0, 0.0, w, h), ui::CHROME);
        ui::fill(&mut pm, Rect::new(0.0, 0.0, k, h), ui::BORDER);
        for (r, button) in buttons(w, k) {
            let on = match button {
                Button::Paper(p) => p == paper,
                Button::Tool(t) => t == self.tool(),
                _ => false,
            };
            if on {
                ui::round_rect(&mut pm, r, 4.0 * k, ui::SELECTION);
            }
            let dim = (button == Button::Undo && self.undo.is_empty()) || (button == Button::Redo && self.redo.is_empty());
            let c = if on { ui::YELLOW } else if dim { ui::DIM } else { ui::TEXT };
            match button {
                Button::Paper(p) => {
                    let label = if p == Paper::Lined { "Notebook" } else { "Blank" };
                    let tw = ui.width(label, 12.5 * k);
                    ui.text(&mut pm, label, r.x + (r.w - tw) / 2.0, r.y + r.h / 2.0, 12.5 * k, c);
                }
                Button::Tool(t) => {
                    let ic = match t {
                        PaneTool::Type => ui::I_TEXT,
                        PaneTool::Pen => ui::I_INK,
                        PaneTool::Erase => ui::I_ERASE,
                    };
                    ui.icon(&mut pm, ic, r, 14.0 * k, c);
                }
                Button::Color(col) => {
                    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    let ring = if col == COLORS[self.color] { ui::YELLOW } else { ui::MUTED };
                    ui::circle(&mut pm, cx, cy, 8.0 * k, ring);
                    ui::circle(&mut pm, cx, cy, 6.0 * k, col);
                }
                Button::Undo => ui.icon(&mut pm, ui::I_UNDO, r, 14.0 * k, c),
                Button::Redo => ui.icon(&mut pm, ui::I_REDO, r, 14.0 * k, c),
                Button::Close => ui.icon(&mut pm, ui::I_CLOSE, r, 11.0 * k, ui::MUTED),
            }
        }

        let sh = sheet(w, h, k);
        let mut page = Pixmap::new(sh.w as u32, sh.h as u32)?;
        page.fill(Color::WHITE);
        let s = sh.s;
        let to_y = |y: f32| (y - self.scroll) * s;
        if paper == Paper::Lined {
            let mut y = (self.scroll / LINE).floor() * LINE + LINE;
            while to_y(y) < sh.h {
                ui::fill(&mut page, Rect::new(0.0, to_y(y).round(), sh.w, k), 0xBFE6E4);
                y += LINE;
            }
            ui::fill(&mut page, Rect::new((MARGIN * s).round(), 0.0, k, sh.h), 0xFFB3BA);
        }
        let items = self.note.as_ref().map(|n| n.items.as_slice()).unwrap_or_default();
        for (i, item) in items.iter().enumerate().filter(|(_, it)| it.paper() == paper) {
            match item {
                Item::Stroke { color, points, .. } => {
                    let mut pb = PathBuilder::new();
                    for (j, p) in points.iter().enumerate() {
                        let (x, y) = (p.0 * s, to_y(p.1));
                        if j == 0 {
                            pb.move_to(x, y);
                        }
                        // a dot is a very short line, so a single click leaves a mark
                        pb.line_to(if points.len() == 1 { x + 0.1 } else { x }, y);
                    }
                    if let Some(path) = pb.finish() {
                        let st = Stroke { width: (2.4 * s).max(1.0), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                        page.stroke_path(&path, &ui::paint(*color), &st, Transform::identity(), None);
                    }
                }
                Item::Text { color, x, y, text, .. } => {
                    let lines = wrapped(ui, text, *x);
                    for (j, line) in lines.iter().enumerate() {
                        let cy = to_y(y + (j as f32 + 0.55) * LINE);
                        if cy < -LINE * s || cy > sh.h + LINE * s {
                            continue;
                        }
                        let tw = ui.text(&mut page, line, x * s, cy, FONT * s, *color);
                        if self.typing == Some(i) && self.focused && j + 1 == lines.len() {
                            ui::fill(&mut page, Rect::new(x * s + tw + k, cy - FONT * s * 0.55, k.max(1.0), FONT * s * 1.1), *color);
                        }
                    }
                }
            }
        }
        pm.draw_pixmap(sh.x as i32, sh.y as i32, page.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        Some(pm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_type_erase_undo_and_find_it_again_after_reopening() {
        let ui = Ui::load();
        let doc = std::env::temp_dir().join(format!("azaro_pane_{}.pdf", std::process::id()));
        let doc = doc.to_str().unwrap();
        let _ = std::fs::remove_file(Note::path_for(doc));
        let (w, h, k) = (600.0, 800.0, 1.0);
        let sh = sheet(w, h, k);
        let at = |x: f32, y: f32| (sh.x + x * sh.s, sh.y + y * sh.s);
        let button = |want: Button| buttons(w, k).into_iter().find(|(_, b)| *b == want).map(|(r, _)| (r.x + 2.0, r.y + 2.0)).unwrap();
        let click = |pane: &mut NotePane, p: (f32, f32)| pane.press(&ui, p.0, p.1, w, h, k).unwrap();
        let none = || None;

        let mut pane = NotePane::default();
        pane.toggle(Paper::Lined, doc).unwrap();
        click(&mut pane, at(100.0, 40.0));
        assert!(pane.key(&Key::Character("h".into()), Some("h"), false, false, none));
        assert!(pane.key(&Key::Named(NamedKey::Space), Some(" "), false, false, none));
        click(&mut pane, button(Button::Tool(PaneTool::Pen)));
        click(&mut pane, at(100.0, 200.0));
        let p = at(200.0, 200.0);
        pane.drag(&ui, p.0, p.1, w, h, k);
        pane.release().unwrap();
        let both = pane.note.as_ref().unwrap().items.clone();
        assert!(matches!(&both[0], Item::Text { y, text, .. } if *y == LINE && text == "h "), "typed text sits on a line");
        assert!(matches!(&both[1], Item::Stroke { points, .. } if points.len() == 2));

        click(&mut pane, button(Button::Tool(PaneTool::Erase)));
        click(&mut pane, at(150.0, 201.0));
        pane.release().unwrap();
        assert_eq!(pane.note.as_ref().unwrap().items.len(), 1);
        pane.key(&Key::Character("z".into()), None, true, false, none);
        assert_eq!(pane.note.as_ref().unwrap().items, both);
        assert!(pane.draw(&ui, w, h, k).is_some());

        pane.toggle(Paper::Blank, doc).unwrap();
        assert!(pane.bottom(&ui) == 0.0, "the blank page is its own page");
        pane.toggle(Paper::Blank, doc).unwrap();
        assert!(pane.paper.is_none());
        let mut again = NotePane::default();
        again.toggle(Paper::Lined, doc).unwrap();
        assert_eq!(again.note.as_ref().unwrap().items.len(), 2);
        let _ = std::fs::remove_file(Note::path_for(doc));
    }
}
