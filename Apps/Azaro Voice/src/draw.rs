//! Software renderer for the settings window and the recording bar, in the Azaro palette.

use crate::font::Fonts;
use crate::platform::shape_text;

// Azaro palette, from brand/palette.md
pub const BG: u32 = 0x000000;
pub const CHROME: u32 = 0x0B0B0B;
pub const SURFACE: u32 = 0x121212;
pub const BORDER: u32 = 0x262626;
pub const SELECTION: u32 = 0x2B2B2B;
pub const HOVER: u32 = 0x1D1D1D;
pub const FG: u32 = 0xEDEDED;
pub const MUTED: u32 = 0x9A9A9A;
pub const YELLOW: u32 = 0xFFF601;
pub const AQUA: u32 = 0x00F1E7;
pub const RED: u32 = 0xFF4D5E;

#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

impl Canvas<'_> {
    pub fn rect(&mut self, r: Rect, c: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let x0 = r.x.clamp(0, self.w as i32) as usize;
        let x1 = (r.x + r.w).clamp(0, self.w as i32) as usize;
        if x0 >= x1 {
            return;
        }
        for y in r.y.max(0)..(r.y + r.h).min(self.h as i32) {
            self.buf[y as usize * self.w + x0..y as usize * self.w + x1].fill(c);
        }
    }

    /// Filled rectangle with antialiased round corners
    pub fn round(&mut self, r: Rect, radius: i32, c: u32) {
        let radius = radius.min(r.w / 2).min(r.h / 2).max(0);
        for y in r.y.max(0)..(r.y + r.h).min(self.h as i32) {
            for x in r.x.max(0)..(r.x + r.w).min(self.w as i32) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let cx = fx.clamp((r.x + radius) as f32, (r.x + r.w - radius) as f32);
                let cy = fy.clamp((r.y + radius) as f32, (r.y + r.h - radius) as f32);
                let cover = (radius as f32 + 0.5 - (fx - cx).hypot(fy - cy)).clamp(0.0, 1.0);
                let i = y as usize * self.w + x as usize;
                self.buf[i] = blend(self.buf[i], c, (cover * 255.0) as u8);
            }
        }
    }

    fn mask(&mut self, alpha: &[u8], mw: usize, mh: usize, x: i32, y: i32, fg: u32, clip: Rect) {
        for gy in 0..mh as i32 {
            let py = y + gy;
            if py < clip.y.max(0) || py >= (clip.y + clip.h).min(self.h as i32) {
                continue;
            }
            for gx in 0..mw as i32 {
                let px = x + gx;
                if px < clip.x.max(0) || px >= (clip.x + clip.w).min(self.w as i32) {
                    continue;
                }
                let a = alpha[gy as usize * mw + gx as usize];
                if a != 0 {
                    let i = py as usize * self.w + px as usize;
                    self.buf[i] = blend(self.buf[i], fg, a);
                }
            }
        }
    }

    /// One line of text, cut with an ellipsis at `max_w`. Right to left text is right aligned.
    pub fn text(&mut self, fonts: &mut Fonts, s: &str, x: i32, y: i32, fg: u32, bold: bool, max_w: i32) {
        if max_w <= 4 || s.is_empty() {
            return;
        }
        let line: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let clip = Rect { x, y: y - 4, w: max_w, h: fonts.line_h as i32 + 8 };
        if is_rtl(&line) {
            if let Some(m) = shape_text(&line, fonts.size.round() as i32, bold, max_w) {
                let dy = (fonts.line_h as i32 - m.h as i32) / 2;
                self.mask(&m.alpha, m.w, m.h, x, y + dy, fg, clip);
                return;
            }
        }
        let space = (fonts.size * 0.28).round().max(3.0) as i32;
        let full_w = fonts.measure(&line, bold);
        let limit = x + max_w - if full_w > max_w { fonts.measure("…", bold) } else { 0 };
        let mut cx = x;
        for c in line.chars() {
            let adv = fonts.measure(c.encode_utf8(&mut [0; 4]), bold);
            let cut = full_w > max_w && cx + adv > limit;
            let c = if cut { '…' } else { c };
            if c == ' ' {
                cx += space;
                continue;
            }
            if let Some(g) = fonts.glyph(c, bold) {
                self.mask(&g.alpha, g.w, g.h, cx, y, fg, clip);
            }
            if cut {
                break;
            }
            cx += adv;
        }
    }
}

fn is_rtl(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FEFF}'))
}

pub fn blend(bg: u32, fg: u32, a: u8) -> u32 {
    let a = a as u32;
    let ch = |s: u32| {
        let (b, f) = ((bg >> s) & 0xFF, (fg >> s) & 0xFF);
        ((b * (255 - a) + f * a) / 255) << s
    };
    ch(16) | ch(8) | ch(0)
}
