//! Everything that puts pixels in the window: panes, the sidebar and the notification panel.

use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

use crate::font::Fonts;
use crate::layout::Rect;
use crate::pane::Pane;

// Azaro palette, from brand/palette.md
pub const BG: u32 = 0x000000;
pub const CHROME: u32 = 0x0B0B0B;
pub const SURFACE: u32 = 0x121212;
pub const BORDER: u32 = 0x262626;
pub const SELECTION: u32 = 0x2B2B2B;
pub const FG: u32 = 0xEDEDED;
pub const MUTED: u32 = 0x9A9A9A;
pub const DIM: u32 = 0x565656;
pub const YELLOW: u32 = 0xFFF601;
const ANSI: [u32; 16] = [
    0x2E2E2E, 0xFF4D5E, 0x3DFF7A, 0xFFF601, 0x4D9DFF, 0xFF5CF0, 0x00F1E7, 0xD0D0D0,
    0x767676, 0xFF7A86, 0x7DFFA6, 0xFFFA73, 0x85BCFF, 0xFF8FF5, 0x6BFFF7, 0xFFFFFF,
];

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

fn indexed(i: u8) -> u32 {
    match i {
        0..16 => ANSI[i as usize],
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

fn named(n: NamedColor) -> u32 {
    let i = n as usize;
    match n {
        _ if i < 16 => ANSI[i],
        NamedColor::Background => BG,
        NamedColor::Cursor => YELLOW,
        NamedColor::DimForeground => dim(FG),
        NamedColor::Foreground | NamedColor::BrightForeground => FG,
        _ => dim(ANSI[i - NamedColor::DimBlack as usize]),
    }
}

/// Colour by palette index (0..=258), the way OSC 4/10/11 queries number them.
pub fn by_index(colors: &Colors, i: usize) -> u32 {
    match colors[i] {
        Some(c) => pack(c),
        None if i < 256 => indexed(i as u8),
        None => named(match i {
            256 => NamedColor::Foreground,
            257 => NamedColor::Background,
            _ => NamedColor::Cursor,
        }),
    }
}

fn resolve(c: Color, colors: &Colors) -> u32 {
    match c {
        Color::Spec(rgb) => pack(rgb),
        Color::Indexed(i) => by_index(colors, i as usize),
        Color::Named(n) => colors[n].map(pack).unwrap_or_else(|| named(n)),
    }
}

/// One terminal inside `r`, its text starting `pad` pixels in.
pub fn pane(cv: &mut Canvas, fonts: &mut Fonts, p: &Pane, r: Rect, pad: i32, focused: bool) {
    cv.rect(r, BG);
    let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
    let t = p.term.lock();
    let content = t.renderable_content();
    let colors = content.colors;
    let offset = content.display_offset as i32;
    let cursor = content.cursor;
    let show_cursor = content.mode.contains(TermMode::SHOW_CURSOR) && cursor.shape != CursorShape::Hidden;
    let line = (ch / 14).max(1);
    for cell in content.display_iter {
        let flags = cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let row = cell.point.line.0 + offset;
        let (x, y) = (r.x + pad + cell.point.column.0 as i32 * cw, r.y + pad + row * ch);
        let wide = flags.contains(Flags::WIDE_CHAR);
        let w = if wide { 2 * cw } else { cw };
        let cell_r = Rect { x, y, w, h: ch };
        let (mut fg, mut bg) = (resolve(cell.fg, colors), resolve(cell.bg, colors));
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if flags.contains(Flags::DIM) {
            fg = dim(fg);
        }
        if content.selection.is_some_and(|s| s.contains(cell.point)) {
            bg = SELECTION;
        }
        let at_cursor = show_cursor && cell.point == cursor.point;
        if at_cursor && focused && cursor.shape == CursorShape::Block {
            (fg, bg) = (BG, YELLOW);
        }
        if bg != BG {
            cv.rect(cell_r, bg);
        }
        if cell.c != ' ' && !flags.contains(Flags::HIDDEN) {
            cv.glyph(fonts, cell.c, flags.contains(Flags::BOLD), wide, x, y, fg, r);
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
                (CursorShape::Beam, true) => cv.rect(Rect { w: bar, ..cell_r }, YELLOW),
                (CursorShape::Underline, true) => cv.rect(Rect { y: y + ch - bar, h: bar, ..cell_r }, YELLOW),
                (CursorShape::Block, true) => {}
                _ => cv.frame(cell_r, 1, YELLOW),
            }
        }
    }
}

pub struct SideItem {
    pub name: String,
    pub detail: String,
    pub note: Option<String>,
    pub active: bool,
    pub unread: bool,
}

/// Where each workspace sits in the sidebar, shared by drawing and clicking.
pub fn side_rects(n: usize, side: Rect, ch: i32, pad: i32) -> Vec<Rect> {
    let item_h = 3 * ch + 2 * pad;
    (0..n as i32).map(|i| Rect { x: side.x + pad, y: side.y + pad + i * (item_h + pad / 2), w: side.w - 2 * pad, h: item_h }).collect()
}

pub fn sidebar(cv: &mut Canvas, fonts: &mut Fonts, side: Rect, pad: i32, items: &[SideItem], renaming: Option<&str>) {
    cv.rect(side, CHROME);
    cv.rect(Rect { x: side.x + side.w - 1, w: 1, ..side }, BORDER);
    let ch = fonts.cell_h as i32;
    for (it, r) in items.iter().zip(side_rects(items.len(), side, ch, pad)) {
        if it.active {
            cv.rect(r, SURFACE);
        }
        if it.unread {
            cv.rect(Rect { w: (pad / 2).max(2), ..r }, YELLOW);
        }
        let (x, w) = (r.x + pad, r.w - 2 * pad);
        match (it.active, renaming) {
            (true, Some(edit)) => cv.text(fonts, &format!("{edit}_"), x, r.y + pad, YELLOW, true, w),
            _ => cv.text(fonts, &it.name, x, r.y + pad, if it.active { FG } else { MUTED }, it.active, w),
        }
        cv.text(fonts, &it.detail, x, r.y + pad + ch, DIM, false, w);
        if let Some(n) = &it.note {
            cv.text(fonts, n, x, r.y + pad + 2 * ch, if it.unread { YELLOW } else { DIM }, false, w);
        }
    }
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

pub fn panel(cv: &mut Canvas, fonts: &mut Fonts, area: Rect, pad: i32, notes: &[NoteRow]) {
    let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
    let (p, rows) = panel_rects(notes.len(), area, cw, ch, pad);
    cv.rect(p, SURFACE);
    cv.frame(p, 1, BORDER);
    cv.text(fonts, "Notifications", p.x + pad, p.y + pad, FG, true, p.w - 2 * pad);
    if notes.is_empty() {
        cv.text(fonts, "Nothing yet", p.x + pad, p.y + 2 * pad + ch, DIM, false, p.w - 2 * pad);
    }
    for (n, r) in notes.iter().zip(rows) {
        let c = if n.read { MUTED } else { YELLOW };
        cv.text(fonts, &n.text, r.x + pad, r.y, c, !n.read, r.w - 2 * pad);
        cv.text(fonts, &n.place, r.x + pad, r.y + ch, DIM, false, r.w - 2 * pad);
    }
}
