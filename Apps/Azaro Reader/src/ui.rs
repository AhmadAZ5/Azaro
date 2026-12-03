//! Our own small UI kit: Azaro palette, UI text, icons, filled boxes.
//! Widgets are plain drawing calls into a Pixmap plus Rect hit tests, no toolkit.

use std::cell::RefCell;
use std::collections::HashMap;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Rect as SkRect, Transform};

// brand/palette.md, app palette
pub const BG: u32 = 0x000000;
pub const CHROME: u32 = 0x0B0B0B;
pub const SURFACE: u32 = 0x121212;
pub const BORDER: u32 = 0x262626;
pub const SELECTION: u32 = 0x2B2B2B;
pub const TEXT: u32 = 0xEDEDED;
pub const MUTED: u32 = 0x9A9A9A;
pub const YELLOW: u32 = 0xFFF601;
pub const AQUA: u32 = 0x00F1E7;
pub const RED: u32 = 0xFF4D5E;
pub const DIM: u32 = 0x565656;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

/// Segoe Fluent / MDL2 code point, and a text label for systems without the icon font.
pub type Icon = (char, &'static str);
pub const I_OPEN: Icon = ('\u{E838}', "Open");
pub const I_PANE: Icon = ('\u{E8A0}', "Pages");
pub const I_ZOOM_OUT: Icon = ('\u{E71F}', "-");
pub const I_ZOOM_IN: Icon = ('\u{E8A3}', "+");
pub const I_SELECT: Icon = ('\u{E8B0}', "Sel");
pub const I_PAN: Icon = ('\u{E759}', "Pan");
pub const I_HIGHLIGHT: Icon = ('\u{E7E6}', "Hi");
pub const I_UNDERLINE: Icon = ('\u{E8DC}', "U");
pub const I_STRIKE: Icon = ('\u{EDE0}', "S");
pub const I_INK: Icon = ('\u{E70F}', "Ink");
pub const I_RECT: Icon = ('\u{E739}', "Box");
pub const I_ELLIPSE: Icon = ('\u{EA3A}', "O");
pub const I_NOTE: Icon = ('\u{E90A}', "Note");
pub const I_UNDO: Icon = ('\u{E7A7}', "Undo");
pub const I_REDO: Icon = ('\u{E7A6}', "Redo");
pub const I_SAVE: Icon = ('\u{E74E}', "Save");
pub const I_BROWSER: Icon = ('\u{E774}', "Web");
pub const I_SEARCH: Icon = ('\u{E721}', "Find");
pub const I_UP: Icon = ('\u{E70E}', "^");
pub const I_DOWN: Icon = ('\u{E70D}', "v");
pub const I_CLOSE: Icon = ('\u{E711}', "x");
pub const I_MORE: Icon = ('\u{E712}', "...");
pub const I_TEXT: Icon = ('\u{E8D2}', "T");
pub const I_ERASE: Icon = ('\u{E75C}', "Er");
pub const I_NOTEBOOK: Icon = ('\u{E70B}', "Nb");

struct CachedGlyph {
    adv: f32,
    x0: i32,
    y0: i32,
    w: u32,
    h: u32,
    alpha: Vec<u8>,
}

/// shortcut: the UI font file (about 1 MB) stays loaded, cache glyph bitmaps so UI redraws stay instant.
pub struct Ui {
    text: Option<Vec<u8>>,
    icons: Option<Vec<u8>>,
    cache: RefCell<HashMap<(bool, char, u16), CachedGlyph>>,
}

pub fn paint(c: u32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255);
    p.anti_alias = true;
    p
}

pub fn fill(pm: &mut Pixmap, r: Rect, c: u32) {
    if let Some(sr) = SkRect::from_xywh(r.x, r.y, r.w.max(0.0), r.h.max(0.0)) {
        pm.fill_rect(sr, &paint(c), Transform::identity(), None);
    }
}

pub fn circle(pm: &mut Pixmap, cx: f32, cy: f32, rad: f32, c: u32) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, rad) {
        pm.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None);
    }
}

pub fn round_rect(pm: &mut Pixmap, r: Rect, rad: f32, c: u32) {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let rad = rad.min(r.w / 2.0).min(r.h / 2.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.quad_to(x1, y0, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.quad_to(x1, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.quad_to(x0, y1, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.quad_to(x0, y0, x0 + rad, y0);
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None);
    }
}

struct Outline(PathBuilder);
impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) { self.0.move_to(x, y) }
    fn line_to(&mut self, x: f32, y: f32) { self.0.line_to(x, y) }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) { self.0.quad_to(x1, y1, x, y) }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) { self.0.cubic_to(x1, y1, x2, y2, x, y) }
    fn close(&mut self) { self.0.close() }
}

fn raster_glyph(data: &[u8], ch: char, size: f32) -> Option<CachedGlyph> {
    let face = ttf_parser::Face::parse(data, 0).ok()?;
    let k = size / face.units_per_em().max(1) as f32;
    let g = face.glyph_index(ch).or_else(|| face.glyph_index('?'))?;
    let adv = face.glyph_hor_advance(g).unwrap_or(0) as f32 * k;
    let mut ob = Outline(PathBuilder::new());
    if face.outline_glyph(g, &mut ob).is_none() {
        return Some(CachedGlyph { adv, x0: 0, y0: 0, w: 0, h: 0, alpha: Vec::new() });
    }
    let Some(path) = ob.0.finish().and_then(|p| p.transform(Transform::from_row(k, 0.0, 0.0, -k, 0.0, 0.0))) else {
        return Some(CachedGlyph { adv, x0: 0, y0: 0, w: 0, h: 0, alpha: Vec::new() });
    };
    let b = path.bounds();
    let x0 = b.left().floor() as i32 - 1;
    let y0 = b.top().floor() as i32 - 1;
    let w = (b.right().ceil() as i32 - x0 + 1).clamp(1, 256) as u32;
    let h = (b.bottom().ceil() as i32 - y0 + 1).clamp(1, 256) as u32;
    let mut tmp = Pixmap::new(w, h)?;
    tmp.fill_path(&path, &paint(0xFFFFFF), FillRule::Winding, Transform::from_translate(-x0 as f32, -y0 as f32), None);
    let alpha = tmp.pixels().iter().map(|p| p.alpha()).collect();
    Some(CachedGlyph { adv, x0, y0, w, h, alpha })
}

fn blend_glyph(pm: &mut Pixmap, cg: &CachedGlyph, dx: i32, dy: i32, c: u32) {
    if cg.w == 0 || cg.h == 0 {
        return;
    }
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let (sr, sg, sb) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    let px = pm.pixels_mut();
    let (gx0, gy0) = (dx + cg.x0, dy + cg.y0);
    for row in 0.max(-gy0)..(cg.h as i32).min(ph - gy0) {
        let dst_row = ((gy0 + row) * pw) as usize;
        let src_row = (row * cg.w as i32) as usize;
        for col in 0.max(-gx0)..(cg.w as i32).min(pw - gx0) {
            let a = cg.alpha[src_row + col as usize] as u32;
            if a == 0 {
                continue;
            }
            let di = dst_row + (gx0 + col) as usize;
            let d = px[di];
            let inv = 255 - a;
            let r = ((sr * a + d.red() as u32 * inv) / 255).min(255) as u8;
            let g = ((sg * a + d.green() as u32 * inv) / 255).min(255) as u8;
            let b = ((sb * a + d.blue() as u32 * inv) / 255).min(255) as u8;
            let ao = (a + (d.alpha() as u32 * inv) / 255).min(255) as u8;
            px[di] = PremultipliedColorU8::from_rgba(r.min(ao), g.min(ao), b.min(ao), ao).unwrap_or(d);
        }
    }
}

impl Ui {
    pub fn load() -> Ui {
        let (text, icons) = crate::platform::ui_fonts();
        Ui { text, icons, cache: RefCell::new(HashMap::new()) }
    }

    /// Draws (when `pm` is given) or measures `s` using the cached glyph atlas.
    fn run_cached(&self, icon_font: bool, mut pm: Option<&mut Pixmap>, s: &str, x: f32, base: f32, size: f32, c: u32) -> f32 {
        let Some(data) = (if icon_font { self.icons.as_deref() } else { self.text.as_deref() }) else {
            return 0.0;
        };
        let sz_key = (size * 10.0).round().clamp(10.0, 2000.0) as u16;
        let mut pen = x;
        let by = base.round() as i32;
        for ch in s.chars() {
            let key = (icon_font, ch, sz_key);
            if !self.cache.borrow().contains_key(&key) {
                if let Some(cg) = raster_glyph(data, ch, size) {
                    let mut cache = self.cache.borrow_mut();
                    if cache.len() >= 1024 {
                        cache.clear();
                    }
                    cache.insert(key, cg);
                } else {
                    continue;
                }
            }
            let cache = self.cache.borrow();
            if let Some(cg) = cache.get(&key) {
                if let Some(pm) = pm.as_deref_mut() {
                    blend_glyph(pm, cg, pen.round() as i32, by, c);
                }
                pen += cg.adv;
            }
        }
        pen - x
    }

    pub fn width(&self, s: &str, size: f32) -> f32 {
        if self.text.is_none() {
            return s.len() as f32 * size * 0.5;
        }
        self.run_cached(false, None, s, 0.0, 0.0, size, 0)
    }

    /// Text with its vertical centre at `cy`.
    pub fn text(&self, pm: &mut Pixmap, s: &str, x: f32, cy: f32, size: f32, c: u32) -> f32 {
        self.run_cached(false, Some(pm), s, x, cy + size * 0.36, size, c)
    }

    /// `s` cut with an ellipsis to fit `max` pixels.
    pub fn fit(&self, s: &str, size: f32, max: f32) -> String {
        if self.width(s, size) <= max {
            return s.to_string();
        }
        let mut t: Vec<char> = s.chars().collect();
        while !t.is_empty() && self.width(&(t.iter().collect::<String>() + "\u{2026}"), size) > max {
            t.pop();
        }
        t.into_iter().collect::<String>() + "\u{2026}"
    }

    /// Icon centred in `r`; the text label when there is no icon font.
    pub fn icon(&self, pm: &mut Pixmap, ic: Icon, r: Rect, size: f32, c: u32) {
        if self.icons.is_some() {
            let mut buf = [0u8; 4];
            let s = ic.0.encode_utf8(&mut buf);
            let w = self.run_cached(true, None, s, 0.0, 0.0, size, c);
            self.run_cached(true, Some(pm), s, r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + size / 2.0, size, c);
        } else {
            let s = size * 0.75;
            let w = self.width(ic.1, s);
            self.text(pm, ic.1, r.x + (r.w - w) / 2.0, r.y + r.h / 2.0, s, c);
        }
    }
}

/// Multiplies the window pixels in `r` (x0, y0, x1, y1) by colour `c`, like a highlighter.
pub fn tint(buf: &mut [u32], bw: usize, r: [f64; 4], c: u32) {
    let (cr, cg, cb) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    let bh = buf.len() / bw.max(1);
    for y in (r[1].max(0.0) as usize)..(r[3].max(0.0) as usize).min(bh) {
        for x in (r[0].max(0.0) as usize)..(r[2].max(0.0) as usize).min(bw) {
            let p = buf[y * bw + x];
            buf[y * bw + x] = (((p >> 16) & 255) * cr / 255) << 16 | (((p >> 8) & 255) * cg / 255) << 8 | (p & 255) * cb / 255;
        }
    }
}

/// Recolours dark/neutral text pixels inside `r` to `c` while leaving paper backgrounds untouched.
pub fn tint_text(buf: &mut [u32], bw: usize, r: [f64; 4], c: u32) {
    let (cr, cg, cb) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    let bh = buf.len() / bw.max(1);
    for y in (r[1].max(0.0) as usize)..(r[3].max(0.0) as usize).min(bh) {
        for x in (r[0].max(0.0) as usize)..(r[2].max(0.0) as usize).min(bw) {
            let p = buf[y * bw + x];
            let (pr, pg, pb) = ((p >> 16) & 255, (p >> 8) & 255, p & 255);
            let max_c = pr.max(pg).max(pb);
            let min_c = pr.min(pg).min(pb);
            let lum = (pr * 30 + pg * 59 + pb * 11) / 100;
            if lum >= 220 || max_c - min_c > 50 {
                continue;
            }
            let cov = 255 - lum;
            let nr = (255 * (255 - cov) + cr * cov) / 255;
            let ng = (255 * (255 - cov) + cg * cov) / 255;
            let nb = (255 * (255 - cov) + cb * cov) / 255;
            buf[y * bw + x] = (nr << 16) | (ng << 8) | nb;
        }
    }
}

/// Draws a transparent pixmap over the window buffer (source over).
pub fn blend(buf: &mut [u32], bw: usize, bh: usize, pm: &Pixmap, x: i32, y: i32) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let px = pm.pixels();
    for row in 0.max(-y)..h.min(bh as i32 - y) {
        for col in 0.max(-x)..w.min(bw as i32 - x) {
            let s = px[(row * w + col) as usize];
            let a = s.alpha() as u32;
            if a == 0 {
                continue;
            }
            let i = (y + row) as usize * bw + (x + col) as usize;
            let d = buf[i];
            let mix = |sc: u8, dc: u32| sc as u32 + dc * (255 - a) / 255;
            buf[i] = mix(s.red(), (d >> 16) & 255) << 16 | mix(s.green(), (d >> 8) & 255) << 8 | mix(s.blue(), d & 255);
        }
    }
}

/// Copies an opaque pixmap into the 0RGB window buffer at (`x`, `y`), clipped to the buffer.
pub fn blit(buf: &mut [u32], bw: usize, bh: usize, pm: &Pixmap, x: i32, y: i32) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let px = pm.pixels();
    for row in 0.max(-y)..h.min(bh as i32 - y) {
        let dy = (y + row) as usize;
        for col in 0.max(-x)..w.min(bw as i32 - x) {
            let c = px[(row * w + col) as usize];
            buf[dy * bw + (x + col) as usize] = (c.red() as u32) << 16 | (c.green() as u32) << 8 | c.blue() as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_text_turns_dark_text_blue_without_touching_white_or_color() {
        let mut buf = vec![0x000000, 0xFFFFFF, 0xCC2222, 0x808080];
        tint_text(&mut buf, 4, [0.0, 0.0, 4.0, 1.0], 0x2563EB);
        assert_eq!(buf[0], 0x2563EB);
        assert_eq!(buf[1], 0xFFFFFF);
        assert_eq!(buf[2], 0xCC2222);
        assert!(buf[3] & 255 > (buf[3] >> 16) & 255);
    }
}
