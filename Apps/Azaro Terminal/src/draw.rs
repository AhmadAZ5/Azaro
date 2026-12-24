//! Everything that puts pixels in the window: panes, the sidebar and the notification panel.

use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

use crate::bidi;
use crate::colors::{Palette, Theme};
use crate::font::Fonts;
use crate::layout::Rect;
use crate::pane::Pane;
use crate::stats::Stats;
use crate::status::Status;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

impl Canvas<'_> {
    pub fn rect(&mut self, r: Rect, c: u32) {
        let (x0, x1) = (r.x.clamp(0, self.w as i32) as usize, (r.x + r.w).clamp(0, self.w as i32) as usize);
        for y in r.y.max(0)..(r.y + r.h).min(self.h as i32) {
            self.buf[y as usize * self.w + x0..y as usize * self.w + x1].fill(c);
        }
    }

    /// A border of thickness `t` just inside `r`.
    pub fn frame(&mut self, r: Rect, t: i32, c: u32) {
        self.rect(Rect { h: t, ..r }, c);
        self.rect(Rect { y: r.y + r.h - t, h: t, ..r }, c);
        self.rect(Rect { w: t, ..r }, c);
        self.rect(Rect { x: r.x + r.w - t, w: t, ..r }, c);
    }

    fn glyph(&mut self, fonts: &mut Fonts, c: char, bold: bool, wide: bool, x: i32, y: i32, fg: u32, clip: Rect) {
        let Some(g) = fonts.glyph(c, bold, wide) else { return };
        let (cx1, cy1) = ((clip.x + clip.w).min(self.w as i32), (clip.y + clip.h).min(self.h as i32));
        for gy in 0..g.h as i32 {
            let py = y + gy;
            if py < clip.y.max(0) || py >= cy1 {
                continue;
            }
            for gx in 0..g.w as i32 {
                let px = x + gx;
                let a = g.alpha[gy as usize * g.w + gx as usize];
                if a != 0 && px >= clip.x.max(0) && px < cx1 {
                    let i = py as usize * self.w + px as usize;
                    self.buf[i] = blend(self.buf[i], fg, a);
                }
            }
        }
    }

    /// A 45 degree line from (x, y), `n` pixels long, going down and right or down and left.
    fn diagonal(&mut self, x: i32, y: i32, n: i32, left: bool, c: u32) {
        for i in 0..n {
            let px = if left { x - i } else { x + i };
            self.rect(Rect { x: px, y: y + i, w: 2, h: 1 }, c);
        }
    }

    /// One line of UI text, cut to `max_w` pixels with a trailing dot when it doesn't fit.
    pub fn text(&mut self, fonts: &mut Fonts, s: &str, x: i32, y: i32, fg: u32, bold: bool, max_w: i32) {
        let cw = fonts.cell_w as i32;
        let fit = (max_w / cw).max(0) as usize;
        let n = s.chars().count();
        let clip = Rect { x, y, w: max_w, h: fonts.cell_h as i32 };
        for (i, c) in s.chars().take(fit).enumerate() {
            let c = if n > fit && i + 1 == fit { '…' } else { c };
            if !c.is_control() && c != ' ' {
                self.glyph(fonts, c, bold, false, x + i as i32 * cw, y, fg, clip);
            }
        }
    }
}

pub fn blend(bg: u32, fg: u32, a: u8) -> u32 {
    let a = a as u32;
    let ch = |s: u32| {
        let (b, f) = ((bg >> s) & 0xFF, (fg >> s) & 0xFF);
        ((b * (255 - a) + f * a) / 255) << s
    };
    ch(16) | ch(8) | ch(0)
}

fn pack(c: Rgb) -> u32 {
    (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
}

fn dim(c: u32) -> u32 {
    (c >> 1) & 0x7F7F7F
}

fn indexed(i: u8, pal: &Palette) -> u32 {
    match i {
        0..16 => pal.ansi[i as usize],
        16..232 => {
            let i = i as u32 - 16;
            let v = |x: u32| if x == 0 { 0 } else { 55 + 40 * x };
            v(i / 36) << 16 | v(i / 6 % 6) << 8 | v(i % 6)
        }
        _ => {
            let g = 8 + 10 * (i as u32 - 232);
            g << 16 | g << 8 | g
        }
    }
}

fn named(n: NamedColor, pal: &Palette) -> u32 {
    let i = n as usize;
    match n {
        _ if i < 16 => pal.ansi[i],
        NamedColor::Background => pal.bg,
        NamedColor::Cursor => pal.cursor,
        NamedColor::DimForeground => dim(pal.fg),
        NamedColor::Foreground | NamedColor::BrightForeground => pal.fg,
        _ => dim(pal.ansi[i - NamedColor::DimBlack as usize]),
    }
}

/// Colour by palette index (0..=258), the way OSC 4/10/11 queries number them.
pub fn by_index(colors: &Colors, i: usize, pal: &Palette) -> u32 {
    match colors[i] {
        Some(c) => pack(c),
        None if i < 256 => indexed(i as u8, pal),
        None => named(
            match i {
                256 => NamedColor::Foreground,
                257 => NamedColor::Background,
                _ => NamedColor::Cursor,
            },
            pal,
        ),
    }
}

fn resolve(c: Color, colors: &Colors, pal: &Palette) -> u32 {
    match c {
        Color::Spec(rgb) => pack(rgb),
        Color::Indexed(i) => by_index(colors, i as usize, pal),
        Color::Named(n) => colors[n].map(pack).unwrap_or_else(|| named(n, pal)),
    }
}

/// One terminal inside `r`, its text starting `pad` pixels in.
/// One grid row as letters, the second column of a wide one marked.
pub fn row_chars(grid: &Grid<Cell>, line: Line) -> Vec<char> {
    (0..grid.columns())
        .map(|c| {
            let cell = &grid[line][Column(c)];
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) { bidi::SPACER } else { cell.c }
        })
        .collect()
}

pub fn pane(cv: &mut Canvas, fonts: &mut Fonts, p: &Pane, r: Rect, pad: i32, focused: bool, rtl: bool, pal: &Palette) {
    cv.rect(r, pal.bg);
    let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
    let t = p.term.lock();
    let content = t.renderable_content();
    let colors = content.colors;
    let offset = content.display_offset as i32;
    let cursor = content.cursor;
    let show_cursor = content.mode.contains(TermMode::SHOW_CURSOR) && cursor.shape != CursorShape::Hidden;
    let line = (ch / 14).max(1);
    // the right to left layout of the row being drawn
    let mut shaped: Option<(Line, Option<Vec<bidi::Cell>>)> = None;
    for cell in content.display_iter {
        let flags = cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let row = cell.point.line.0 + offset;
        if rtl && shaped.as_ref().is_none_or(|(line, _)| *line != cell.point.line) {
            shaped = Some((cell.point.line, bidi::layout(&row_chars(t.grid(), cell.point.line))));
        }
        let moved = shaped.as_ref().and_then(|(_, cells)| cells.as_ref()).map(|cells| cells[cell.point.column.0]);
        let (col, letter) = moved.map_or((cell.point.column.0, cell.c), |m| (m.col, m.c));
        let (x, y) = (r.x + pad + col as i32 * cw, r.y + pad + row * ch);
        let wide = flags.contains(Flags::WIDE_CHAR);
        let w = if wide { 2 * cw } else { cw };
        let cell_r = Rect { x, y, w, h: ch };
        let (mut fg, mut bg) = (resolve(cell.fg, colors, pal), resolve(cell.bg, colors, pal));
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if flags.contains(Flags::DIM) {
            fg = dim(fg);
        }
        if content.selection.is_some_and(|s| s.contains(cell.point)) {
            bg = pal.selection;
        }
        let at_cursor = show_cursor && cell.point == cursor.point;
        if at_cursor && focused && cursor.shape == CursorShape::Block {
            (fg, bg) = (pal.bg, pal.cursor);
        }
        if bg != pal.bg {
            cv.rect(cell_r, bg);
        }
        if !flags.contains(Flags::HIDDEN) {
            if letter != ' ' {
                cv.glyph(fonts, letter, flags.contains(Flags::BOLD), wide || bidi::is_lam_alef(letter), x, y, fg, r);
            }
            // harakat and other marks that sit on the letter
            for &mark in cell.zerowidth().into_iter().flatten() {
                cv.glyph(fonts, mark, flags.contains(Flags::BOLD), wide, x, y, fg, r);
            }
        }
        if flags.intersects(Flags::ALL_UNDERLINES) {
            cv.rect(Rect { y: y + ch - 2 * line, h: line, ..cell_r }, fg);
        }
        if flags.contains(Flags::STRIKEOUT) {
            cv.rect(Rect { y: y + ch / 2, h: line, ..cell_r }, fg);
        }
        if at_cursor {
            let bar = (cw / 6).max(2);
            match (cursor.shape, focused) {
                (CursorShape::Beam, true) => cv.rect(Rect { w: bar, ..cell_r }, pal.cursor),
                (CursorShape::Underline, true) => cv.rect(Rect { y: y + ch - bar, h: bar, ..cell_r }, pal.cursor),
                (CursorShape::Block, true) => {}
                _ => cv.frame(cell_r, 1, pal.cursor),
            }
        }
    }
}

/// Agent status colours from the active palette.
pub fn status_color(s: Status, pal: &Palette) -> u32 {
    match s {
        Status::Idle => pal.dim,
        Status::Working => pal.accent,
        Status::Done => pal.green,
        Status::NeedsYou => pal.cursor,
    }
}

fn status_dot(cv: &mut Canvas, x: i32, cy: i32, size: i32, s: Status, pal: &Palette) {
    cv.rect(Rect { x, y: cy - size / 2, w: size, h: size }, status_color(s, pal));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    SplitRight,
    SplitDown,
    Close,
    Sidebar,
}

/// A button icon drawn from lines, so no icon font is needed.
pub fn icon(cv: &mut Canvas, r: Rect, which: Icon, c: u32) {
    let m = r.w / 5;
    let b = Rect { x: r.x + m, y: r.y + m, w: r.w - 2 * m, h: r.h - 2 * m };
    match which {
        Icon::SplitRight => {
            cv.frame(b, 1, c);
            cv.rect(Rect { x: b.x + b.w / 2, w: 1, ..b }, c);
        }
        Icon::SplitDown => {
            cv.frame(b, 1, c);
            cv.rect(Rect { y: b.y + b.h / 2, h: 1, ..b }, c);
        }
        Icon::Close => {
            cv.diagonal(b.x, b.y, b.w, false, c);
            cv.diagonal(b.x + b.w - 1, b.y, b.w, true, c);
        }
        Icon::Sidebar => {
            cv.frame(b, 1, c);
            cv.rect(Rect { w: b.w / 3, ..b }, c);
        }
    }
}

/// The ring colour for a pane's status, if it gets one. Done gets a ring because Claude
/// doesn't send a notification by default: its spinner stopping is the only sign it needs you.
pub fn ring_color(s: Status, done_rings: bool, pal: &Palette) -> Option<u32> {
    match s {
        Status::NeedsYou => Some(pal.cursor),
        Status::Done if done_rings => Some(pal.green),
        _ => None,
    }
}

/// The show sidebar button, in the top left pane's header while the sidebar is hidden.
pub fn header_side_button(r: Rect, ch: i32, pad: i32) -> Rect {
    Rect { x: r.x + pad / 2, y: r.y + (header_h(ch, pad) - ch) / 2, w: ch, h: ch }
}

pub fn header_h(ch: i32, pad: i32) -> i32 {
    ch + pad
}

/// The pane header's buttons from left to right: split right, split down, close.
pub fn header_buttons(r: Rect, ch: i32, pad: i32) -> [(Rect, Icon); 3] {
    let s = ch;
    let y = r.y + (header_h(ch, pad) - s) / 2;
    let x = |i: i32| r.x + r.w - pad / 2 - (3 - i) * (s + pad / 2);
    [(Rect { x: x(0), y, w: s, h: s }, Icon::SplitRight), (Rect { x: x(1), y, w: s, h: s }, Icon::SplitDown), (Rect { x: x(2), y, w: s, h: s }, Icon::Close)]
}

/// One row on top of a pane: status, title, RAM of its programs, and buttons.
pub fn header(cv: &mut Canvas, fonts: &mut Fonts, r: Rect, pad: i32, status: Status, title: &str, mem: Option<&str>, focused: bool, side_btn: bool, pal: &Palette) {
    let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
    let h = Rect { h: header_h(ch, pad), ..r };
    cv.rect(h, if focused { pal.surface } else { pal.chrome });
    cv.rect(Rect { y: h.y + h.h - 1, h: 1, ..h }, pal.border);
    let cy = h.y + h.h / 2;
    let left = if side_btn {
        icon(cv, header_side_button(r, ch, pad), Icon::Sidebar, pal.muted);
        h.x + pad / 2 + ch
    } else {
        h.x
    };
    status_dot(cv, left + pad, cy, ch / 2, status, pal);
    let buttons = header_buttons(r, ch, pad);
    let mut right = buttons[0].0.x - pad;
    let x = left + pad + ch / 2 + pad;
    // a narrow pane drops the RAM number before it would cover the title
    if let Some(m) = mem.filter(|m| right - (m.chars().count() as i32 + 6) * cw > x) {
        let w = m.chars().count() as i32 * cw;
        cv.text(fonts, m, right - w, cy - ch / 2, pal.dim, false, w);
        right -= w + pad;
    }
    cv.text(fonts, title, x, cy - ch / 2, if focused { pal.fg } else { pal.muted }, false, right - x);
    for (b, which) in buttons {
        icon(cv, b, which, pal.muted);
    }
}

pub struct SideItem {
    pub name: String,
    pub detail: String,
    pub note: Option<String>,
    pub active: bool,
    pub status: Status,
}

pub struct SideLayout {
    pub hide: Rect,
    pub new: Rect,
    pub items: Vec<Rect>,
    /// The close button on the active workspace.
    pub close: Option<Rect>,
    pub stats_btn: Rect,
    pub stats: Option<Rect>,
    pub notes: Rect,
    pub settings: Rect,
}

/// Where everything in the sidebar sits, shared by drawing and clicking.
pub fn side_layout(n: usize, active: usize, side: Rect, ch: i32, pad: i32, stats_open: bool) -> SideLayout {
    let (x, w, btn_h) = (side.x + pad, side.w - 2 * pad, ch + pad);
    let hide = Rect { x, y: side.y + pad, w: btn_h, h: btn_h };
    let new = Rect { x: x + btn_h + pad / 2, w: w - btn_h - pad / 2, ..hide };
    let item_h = 3 * ch + 2 * pad;
    let top = new.y + btn_h + pad;
    let items: Vec<Rect> = (0..n as i32).map(|i| Rect { x, y: top + i * (item_h + pad / 2), w, h: item_h }).collect();
    let close = items.get(active).map(|r| Rect { x: r.x + r.w - pad - ch, y: r.y + pad, w: ch, h: ch });
    let settings = Rect { x, y: side.y + side.h - pad - btn_h, w, h: btn_h };
    let notes = Rect { y: settings.y - pad / 2 - btn_h, ..settings };
    let stats_btn = Rect { y: notes.y - pad / 2 - btn_h, ..notes };
    let stats = stats_open.then(|| {
        let h = stats_height(w, ch, pad);
        Rect { x, y: stats_btn.y - pad / 2 - h, w, h }
    });
    SideLayout { hide, new, items, close, stats_btn, stats, notes, settings }
}

pub fn sidebar(cv: &mut Canvas, fonts: &mut Fonts, side: Rect, pad: i32, items: &[SideItem], renaming: Option<&str>, unread: usize, stats: Option<&Stats>, stats_open: bool, pal: &Palette) {
    cv.rect(side, pal.chrome);
    cv.rect(Rect { x: side.x + side.w - 1, w: 1, ..side }, pal.border);
    let ch = fonts.cell_h as i32;
    let active = items.iter().position(|i| i.active).unwrap_or(0);
    let l = side_layout(items.len(), active, side, ch, pad, stats_open);
    cv.frame(l.hide, 1, pal.border);
    icon(cv, Rect { x: l.hide.x + pad / 2, y: l.hide.y + pad / 2, w: ch, h: ch }, Icon::Sidebar, pal.muted);
    cv.frame(l.new, 1, pal.border);
    cv.text(fonts, "+ New workspace", l.new.x + pad, l.new.y + pad / 2, pal.muted, false, l.new.w - 2 * pad);
    for (it, r) in items.iter().zip(&l.items) {
        let r = *r;
        if it.active {
            cv.rect(r, pal.surface);
        }
        if it.status == Status::NeedsYou {
            cv.rect(Rect { w: (pad / 2).max(2), ..r }, pal.cursor);
        }
        let (x, w) = (r.x + pad, r.w - 2 * pad);
        let name_x = x + ch / 2 + pad;
        let name_w = if it.active { w - ch - 2 * pad } else { w } - (name_x - x);
        status_dot(cv, x, r.y + pad + ch / 2, ch / 2, it.status, pal);
        match (it.active, renaming) {
            (true, Some(edit)) => cv.text(fonts, &format!("{edit}_"), name_x, r.y + pad, pal.cursor, true, name_w),
            _ => cv.text(fonts, &it.name, name_x, r.y + pad, if it.active { pal.fg } else { pal.muted }, it.active, name_w),
        }
        cv.text(fonts, &it.detail, x, r.y + pad + ch, pal.dim, false, w);
        if let Some(n) = &it.note {
            cv.text(fonts, n, x, r.y + pad + 2 * ch, if it.status == Status::NeedsYou { pal.cursor } else { pal.dim }, false, w);
        }
    }
    if let Some(c) = l.close {
        icon(cv, c, Icon::Close, pal.muted);
    }
    if let Some(r) = l.stats {
        cv.rect(r, pal.chrome);
        stats_box(cv, fonts, r, pad, stats, pal);
    }
    cv.frame(l.stats_btn, 1, pal.border);
    let label = if stats_open { "Hide stats" } else { "Show stats" };
    cv.text(fonts, label, l.stats_btn.x + pad, l.stats_btn.y + pad / 2, pal.muted, false, l.stats_btn.w - 2 * pad);
    cv.frame(l.notes, 1, pal.border);
    let label = if unread > 0 { format!("Notifications ({unread})") } else { "Notifications".to_string() };
    cv.text(fonts, &label, l.notes.x + pad, l.notes.y + pad / 2, if unread > 0 { pal.cursor } else { pal.muted }, unread > 0, l.notes.w - 2 * pad);
    cv.frame(l.settings, 1, pal.border);
    cv.text(fonts, "Settings", l.settings.x + pad, l.settings.y + pad / 2, pal.muted, false, l.settings.w - 2 * pad);
}

pub struct NoteRow {
    pub text: String,
    pub place: String,
    pub read: bool,
}

/// The notification panel's box and its rows, shared by drawing and clicking.
pub fn panel_rects(n: usize, area: Rect, cw: i32, ch: i32, pad: i32) -> (Rect, Vec<Rect>) {
    let w = (48 * cw).min(area.w - 2 * pad);
    let row_h = 2 * ch + pad;
    let shown = (n as i32).clamp(1, ((area.h - 4 * pad - ch) / row_h).max(1));
    let panel = Rect { x: area.x + area.w - w - pad, y: area.y + pad, w, h: 3 * pad + ch + shown * row_h };
    let rows = (0..shown.min(n as i32)).map(|i| Rect { x: panel.x, y: panel.y + 2 * pad + ch + i * row_h, w, h: row_h }).collect();
    (panel, rows)
}

pub fn panel(cv: &mut Canvas, fonts: &mut Fonts, area: Rect, pad: i32, notes: &[NoteRow], pal: &Palette) {
    let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
    let (p, rows) = panel_rects(notes.len(), area, cw, ch, pad);
    cv.rect(p, pal.surface);
    cv.frame(p, 1, pal.border);
    cv.text(fonts, "Notifications", p.x + pad, p.y + pad, pal.fg, true, p.w - 2 * pad);
    if notes.is_empty() {
        cv.text(fonts, "Nothing yet", p.x + pad, p.y + 2 * pad + ch, pal.dim, false, p.w - 2 * pad);
    }
    for (n, r) in notes.iter().zip(rows) {
        let c = if n.read { pal.muted } else { pal.cursor };
        cv.text(fonts, &n.text, r.x + pad, r.y, c, !n.read, r.w - 2 * pad);
        cv.text(fonts, &n.place, r.x + pad, r.y + ch, pal.dim, false, r.w - 2 * pad);
    }
}

/// Fills the ring between radii `r_in` and `r_out` (a pie slice when `r_in` is 0) from angle a0 to a1,
/// in turns: 0 is the top and 1 a full circle, going clockwise.
fn arc(cv: &mut Canvas, cx: f32, cy: f32, r_out: f32, r_in: f32, a0: f32, a1: f32, c: u32) {
    if a1 - a0 < 0.002 {
        return;
    }
    let tau = std::f32::consts::TAU;
    let steps = ((a1 - a0) * 96.0).ceil().max(2.0) as usize;
    let at = |r: f32, i: usize| {
        let a = (a0 + (a1 - a0) * i as f32 / steps as f32) * tau;
        (cx + r * a.sin(), cy - r * a.cos())
    };
    let mut pb = PathBuilder::new();
    let (x, y) = at(r_out, 0);
    pb.move_to(x, y);
    for i in 1..=steps {
        let (x, y) = at(r_out, i);
        pb.line_to(x, y);
    }
    if r_in > 0.0 {
        for i in (0..=steps).rev() {
            let (x, y) = at(r_in, i);
            pb.line_to(x, y);
        }
    } else {
        pb.line_to(cx, cy);
    }
    pb.close();
    let Some(path) = pb.finish() else { return };
    let (ox, oy) = ((cx - r_out).floor() as i32 - 1, (cy - r_out).floor() as i32 - 1);
    let size = (2.0 * r_out).ceil() as u32 + 3;
    let Some(mut pm) = Pixmap::new(size, size) else { return };
    let mut paint = Paint::default();
    paint.set_color(tiny_skia::Color::WHITE);
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::from_translate(-ox as f32, -oy as f32), None);
    for (i, px) in pm.data().chunks_exact(4).enumerate() {
        let (x, y) = (ox + (i as u32 % size) as i32, oy + (i as u32 / size) as i32);
        if px[3] != 0 && x >= 0 && y >= 0 && (x as usize) < cv.w && (y as usize) < cv.h {
            let k = y as usize * cv.w + x as usize;
            cv.buf[k] = blend(cv.buf[k], c, px[3]);
        }
    }
}

fn ring_d(w: i32, ch: i32, pad: i32) -> i32 {
    ((w - 2 * pad) / 3 - pad).min(5 * ch)
}

/// Height of the stats section for a sidebar `w` pixels wide.
pub fn stats_height(w: i32, ch: i32, pad: i32) -> i32 {
    pad + ring_d(w, ch, pad) + ch + pad + 4 * ch + pad + ch + pad
}

fn centered(cv: &mut Canvas, fonts: &mut Fonts, s: &str, cx: i32, y: i32, c: u32, bold: bool) {
    let w = s.chars().count() as i32 * fonts.cell_w as i32;
    cv.text(fonts, s, cx - w / 2, y, c, bold, w);
}

/// CPU, GPU and RAM rings, then a pie of where the RAM goes.
fn stats_box(cv: &mut Canvas, fonts: &mut Fonts, r: Rect, pad: i32, s: Option<&Stats>, pal: &Palette) {
    let ch = fonts.cell_h as i32;
    cv.frame(r, 1, pal.border);
    let s = s.copied().unwrap_or_default();
    let ram = (s.ram_total > 0).then(|| s.ram_used as f32 / s.ram_total as f32 * 100.0);
    let d = ring_d(r.w, ch, pad);
    let (rad, thick) = (d as f32 / 2.0, (d as f32 / 7.0).max(3.0));
    for (i, (label, v)) in [("CPU", s.cpu), ("GPU", s.gpu), ("RAM", ram)].into_iter().enumerate() {
        let cx = r.x + r.w * (2 * i as i32 + 1) / 6;
        let cy = r.y + pad + d / 2;
        arc(cv, cx as f32, cy as f32, rad, rad - thick, 0.0, 1.0, pal.border);
        if let Some(v) = v {
            arc(cv, cx as f32, cy as f32, rad, rad - thick, 0.0, v / 100.0, if v >= 70.0 { pal.cursor } else { pal.accent });
        }
        let text = v.map_or("-".to_string(), |v| format!("{v:.0}%"));
        centered(cv, fonts, &text, cx, cy - ch / 2, pal.fg, true);
        centered(cv, fonts, label, cx, r.y + pad + d, pal.muted, false);
    }
    let top = r.y + pad + d + ch + pad;
    let pr = 2.0 * ch as f32;
    let (pcx, pcy) = ((r.x + pad) as f32 + pr, top as f32 + pr);
    let other = s.ram_used.saturating_sub(s.own_bytes + s.agents_bytes);
    let free = s.ram_total.saturating_sub(s.ram_used);
    let slices = [("Azaro", s.own_bytes, pal.cursor), ("agents", s.agents_bytes, pal.accent), ("other", other, pal.muted), ("free", free, pal.ram_free)];
    let total = s.ram_total.max(1) as f32;
    let mut a = 0.0;
    for (_, v, c) in slices {
        let b = a + v as f32 / total;
        arc(cv, pcx, pcy, pr, 0.0, a, b, c);
        a = b;
    }
    let lx = r.x + 2 * pad + 4 * ch;
    for (i, (name, v, c)) in slices.into_iter().enumerate() {
        let y = top + i as i32 * ch;
        cv.rect(Rect { x: lx, y: y + ch / 4, w: ch / 2, h: ch / 2 }, c);
        cv.text(fonts, &format!("{name:<7}{}", crate::procmem::human(v)), lx + ch / 2 + pad, y, pal.muted, false, r.x + r.w - pad - lx - ch / 2 - pad);
    }
    let cpu = s.own_cpu.map_or("-".to_string(), |c| format!("{c:.1}%"));
    cv.text(fonts, &format!("Azaro CPU {cpu}"), r.x + pad, top + 4 * ch + pad, pal.dim, false, r.w - 2 * pad);
}

pub struct SettingsLayout {
    pub panel: Rect,
    pub rows: Vec<Rect>,
    pub themes: [(Rect, Theme); 4],
    pub edit_colors: Rect,
    pub reload_colors: Rect,
}

/// The settings panel's box, toggle rows, theme pills, and colour-file buttons.
pub fn settings_rects(n: usize, area: Rect, cw: i32, ch: i32, pad: i32) -> SettingsLayout {
    let w = (46 * cw).min(area.w - 2 * pad);
    let row_h = ch + pad;
    let toggles_h = 2 * pad + ch + n as i32 * row_h;
    let theme_label_y = area.y + pad + toggles_h + pad;
    let theme_y = theme_label_y + ch + pad / 2;
    let pill_w = (w - 2 * pad - 3 * (pad / 2)) / 4;
    let themes = [
        (Rect { x: area.x + area.w - w - pad + pad, y: theme_y, w: pill_w, h: row_h }, Theme::ALL[0]),
        (Rect { x: area.x + area.w - w - pad + pad + (pill_w + pad / 2), y: theme_y, w: pill_w, h: row_h }, Theme::ALL[1]),
        (Rect { x: area.x + area.w - w - pad + pad + 2 * (pill_w + pad / 2), y: theme_y, w: pill_w, h: row_h }, Theme::ALL[2]),
        (Rect { x: area.x + area.w - w - pad + pad + 3 * (pill_w + pad / 2), y: theme_y, w: pill_w, h: row_h }, Theme::ALL[3]),
    ];
    let swatch_top = theme_y + row_h + pad;
    let btn_y = swatch_top + ch + pad / 2 + 2 * (ch + pad / 2) + pad / 2;
    let btn_w = (w - 2 * pad - pad / 2) / 2;
    let px = area.x + area.w - w - pad;
    let edit_colors = Rect { x: px + pad, y: btn_y, w: btn_w, h: row_h };
    let reload_colors = Rect { x: px + pad + btn_w + pad / 2, y: btn_y, w: btn_w, h: row_h };
    let total_h = (btn_y - (area.y + pad)) + row_h + pad + ch + pad;
    let panel = Rect { x: px, y: area.y + pad, w, h: total_h };
    let rows = (0..n as i32).map(|i| Rect { x: panel.x, y: panel.y + 2 * pad + ch + i * row_h, w, h: row_h }).collect();
    SettingsLayout { panel, rows, themes, edit_colors, reload_colors }
}

/// Toggles, theme selector, live colour swatches, and buttons for `colors.txt`.
pub fn settings_panel(cv: &mut Canvas, fonts: &mut Fonts, area: Rect, pad: i32, toggles: &[(&str, bool)], active_theme: Theme, pal: &Palette, color_note: Option<&str>) {
    let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
    let l = settings_rects(toggles.len(), area, cw, ch, pad);
    let p = l.panel;
    cv.rect(p, pal.surface);
    cv.frame(p, 1, pal.border);
    cv.text(fonts, "Settings", p.x + pad, p.y + pad, pal.fg, true, p.w - 2 * pad);
    for ((label, on), r) in toggles.iter().zip(&l.rows) {
        let track = Rect { x: r.x + r.w - pad - 2 * ch, y: r.y + pad / 2 + ch / 6, w: 2 * ch, h: ch * 2 / 3 };
        cv.text(fonts, label, r.x + pad, r.y + pad / 2, if *on { pal.fg } else { pal.muted }, false, track.x - r.x - 2 * pad);
        cv.rect(track, if *on { pal.accent } else { pal.border });
        let knob = Rect { x: if *on { track.x + track.w - track.h } else { track.x }, w: track.h, ..track };
        cv.rect(Rect { x: knob.x + 2, y: knob.y + 2, w: knob.w - 4, h: knob.h - 4 }, if *on { pal.bg } else { pal.muted });
    }
    let theme_label_y = l.themes[0].0.y - ch - pad / 2;
    cv.text(fonts, "Theme", p.x + pad, theme_label_y, pal.fg, true, p.w - 2 * pad);
    for (r, theme) in l.themes {
        let on = theme == active_theme;
        cv.rect(r, if on { pal.selection } else { pal.chrome });
        cv.frame(r, 1, if on { pal.accent } else { pal.border });
        centered(cv, fonts, theme.label(), r.x + r.w / 2, r.y + pad / 2, if on { pal.fg } else { pal.muted }, on);
    }
    let swatch_title_y = l.themes[0].0.y + l.themes[0].0.h + pad;
    cv.text(fonts, "Colours", p.x + pad, swatch_title_y, pal.fg, true, p.w - 2 * pad);
    let sw = ch;
    for (i, c) in pal.swatches().into_iter().enumerate() {
        let (col, row) = (i as i32 % 13, i as i32 / 13);
        let r = Rect { x: p.x + pad + col * (sw + pad / 2), y: swatch_title_y + ch + pad / 2 + row * (sw + pad / 2), w: sw, h: sw };
        cv.rect(r, c);
        cv.frame(r, 1, pal.border);
    }
    for (btn, label) in [(l.edit_colors, "Edit colors.txt"), (l.reload_colors, "Reload colors")] {
        cv.rect(btn, pal.chrome);
        cv.frame(btn, 1, pal.border);
        centered(cv, fonts, label, btn.x + btn.w / 2, btn.y + pad / 2, pal.fg, false);
    }
    let note = color_note.unwrap_or("azaro-terminal-data/colors.txt");
    cv.text(fonts, note, p.x + pad, l.edit_colors.y + l.edit_colors.h + pad, if color_note.is_some() { pal.cursor } else { pal.dim }, false, p.w - 2 * pad);
}
