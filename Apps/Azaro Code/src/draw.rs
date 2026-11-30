//! Pixels: filled boxes and letters into the window's buffer.

use crate::font::Fonts;

// Azaro palette, from brand/palette.md
pub const BG: u32 = 0x000000;
pub const CHROME: u32 = 0x0B0B0B;
pub const SURFACE: u32 = 0x121212;
pub const BORDER: u32 = 0x262626;
pub const FG: u32 = 0xEDEDED;
pub const MUTED: u32 = 0x9A9A9A;
pub const DIM: u32 = 0x565656;
pub const GREY: u32 = 0x767676;
pub const YELLOW: u32 = 0xFFF601;
pub const AQUA: u32 = 0x00F1E7;
pub const GREEN: u32 = 0x3DFF7A;
pub const BLUE: u32 = 0x4D9DFF;
pub const MAGENTA: u32 = 0xFF5CF0;

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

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

    /// One letter with its top left at (x, y), cut to `clip`.
    #[allow(clippy::too_many_arguments)]
    pub fn glyph(&mut self, fonts: &mut Fonts, c: char, bold: bool, italic: bool, x: i32, y: i32, fg: u32, clip: Rect) {
        let Some(g) = fonts.glyph(c, bold, italic) else { return };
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

    /// A line of text in one colour, returns the x after it.
    pub fn text(&mut self, fonts: &mut Fonts, s: &str, x: i32, y: i32, fg: u32, clip: Rect) -> i32 {
        let mut x = x;
        for c in s.chars() {
            self.glyph(fonts, c, false, false, x, y, fg, clip);
            x += fonts.cell_w as i32;
        }
        x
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
