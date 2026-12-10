// Speech bubble, popup typing box, text wrapping limits, and crisp UI font rendering.

use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
use ttf_parser::{Face, OutlineBuilder, Tag};

use crate::sprite::{WARDROBE_ROWS, WardrobeLook};

pub const MAX_BUBBLE_CHARS: usize = 220;
pub const MAX_BUBBLE_LINES: usize = 6;
pub const MAX_INPUT_CHARS: usize = 300;

#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[cfg(test)]
pub fn wrap_text(text: &str, max_chars_per_line: usize, max_lines: usize) -> Vec<String> {
    let max_cols = max_chars_per_line.max(8);
    let max_rows = max_lines.max(1);
    let clipped: String = text.trim().chars().take(MAX_BUBBLE_CHARS).collect();
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut truncated = text.trim().chars().count() > MAX_BUBBLE_CHARS;

    for raw_line in clipped.lines() {
        for word in raw_line.split_whitespace() {
            let cur_len = current.chars().count();
            let word_len = word.chars().count();
            if cur_len > 0 && cur_len + 1 + word_len > max_cols {
                lines.push(std::mem::take(&mut current));
                if lines.len() >= max_rows {
                    truncated = true;
                    break;
                }
            }
            if word_len > max_cols {
                for ch in word.chars() {
                    if current.chars().count() >= max_cols {
                        lines.push(std::mem::take(&mut current));
                        if lines.len() >= max_rows {
                            truncated = true;
                            break;
                        }
                    }
                    current.push(ch);
                }
            } else {
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(word);
            }
            if lines.len() >= max_rows {
                break;
            }
        }
        if lines.len() >= max_rows {
            break;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
            if lines.len() >= max_rows {
                break;
            }
        }
    }
    if !current.is_empty() && lines.len() < max_rows {
        lines.push(current);
    }
    if truncated && let Some(last) = lines.last_mut() {
        let keep: String = last.chars().take(max_cols.saturating_sub(3)).collect();
        *last = format!("{keep}...");
    }
    lines
}

/// Lines per page, short enough that the bubble stays above her head
pub const PAGE_LINES: usize = 3;
pub const MAX_REPLY_CHARS: usize = 4000;

/// Splits a long reply into pages that each fit the bubble, never cutting a word
pub fn paginate(fonts: &mut FontCache, text: &str, max_w: f32) -> Vec<String> {
    let lines = fonts.wrap_to_width(text, max_w, 160, MAX_REPLY_CHARS);
    let pages: Vec<String> = lines.chunks(PAGE_LINES).map(|c| c.join("\n")).collect();
    if pages.is_empty() { vec![String::new()] } else { pages }
}

pub struct BubbleState {
    pub text: String,
    pub header: String,
    pub is_error: bool,
    pub is_reply: bool,
    pub ttl: f64,
    /// later pages of the same reply, shown one after another like a visual novel
    pub rest: Vec<String>,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct WardrobeRects {
    pub card: Rect,
    pub close: Rect,
    pub rows: [(Rect, Rect); WARDROBE_ROWS.len()],
}

#[derive(Default)]
pub struct InputBox {
    pub open: bool,
    pub text: String,
    pub blink_time: f32,
}

impl InputBox {
    pub fn push_str(&mut self, s: &str) {
        for c in s.chars() {
            if !c.is_control() && self.text.chars().count() < MAX_INPUT_CHARS {
                self.text.push(c);
            }
        }
    }

    pub fn backspace(&mut self) {
        self.text.pop();
    }

    pub fn take_submit(&mut self) -> Option<String> {
        let trimmed = self.text.trim().to_string();
        self.text.clear();
        self.open = false;
        (!trimmed.is_empty()).then_some(trimmed)
    }
}

struct Glyph {
    pm: Option<Pixmap>,
    adv: f32,
}

pub struct FontCache {
    regular: Rc<Vec<u8>>,
    bold: Rc<Vec<u8>>,
    pub size: f32,
    pub line_h: f32,
    baseline: f32,
    cache: HashMap<(char, bool), Glyph>,
}

impl FontCache {
    pub fn load(size: f32) -> Option<Self> {
        let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
        let pairs = [
            (win.clone() + "segoeui.ttf", win.clone() + "segoeuib.ttf"),
            (win + "CascadiaMono.ttf", String::new()),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(), "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into()),
        ];
        let (reg, bld) = pairs.iter().find_map(|(r, b)| {
            let reg = Rc::new(std::fs::read(r).ok()?);
            let bld = std::fs::read(b).ok().map(Rc::new).unwrap_or_else(|| reg.clone());
            Some((reg, bld))
        })?;
        let mut fc = Self { regular: reg, bold: bld, size, line_h: size * 1.3, baseline: size, cache: HashMap::new() };
        fc.set_size(size);
        Some(fc)
    }

    pub fn set_size(&mut self, size: f32) {
        let Ok(face) = Face::parse(&self.regular, 0) else { return };
        let scale = size / face.units_per_em() as f32;
        self.size = size;
        self.line_h = ((face.ascender() - face.descender()) as f32 * scale).ceil().max(1.0);
        self.baseline = face.ascender() as f32 * scale;
        self.cache.clear();
    }

    fn glyph(&mut self, c: char, bold: bool) -> &Glyph {
        if !self.cache.contains_key(&(c, bold)) {
            let data = if bold { &self.bold } else { &self.regular };
            let g = rasterize(data, c, self.size, self.line_h, self.baseline);
            self.cache.insert((c, bold), g);
        }
        &self.cache[&(c, bold)]
    }

    pub fn draw_text(&mut self, canvas: &mut Pixmap, text: &str, x: f32, y: f32, color: Color, bold: bool, max_w: f32) -> f32 {
        let mut cx = x;
        let limit = x + max_w;
        for c in text.chars() {
            if c == ' ' {
                cx += self.size * 0.28;
                continue;
            }
            if c.is_control() {
                continue;
            }
            let adv = self.glyph(c, bold).adv;
            if cx + adv > limit {
                break;
            }
            if let Some(pm) = &self.glyph(c, bold).pm {
                // Tint white glyph pixmap into target color via premultiplied pixel blit.
                blit_tinted(canvas, pm, cx.round() as i32, y.round() as i32, color);
            }
            cx += adv;
        }
        cx - x
    }

    pub fn measure(&mut self, text: &str, bold: bool) -> f32 {
        let mut w = 0.0;
        for c in text.chars() {
            if c == ' ' {
                w += self.size * 0.28;
            } else if !c.is_control() {
                w += self.glyph(c, bold).adv;
            }
        }
        w
    }

    pub fn wrap_to_width(&mut self, text: &str, max_w: f32, max_lines: usize, max_chars: usize) -> Vec<String> {
        let max_rows = max_lines.max(1);
        let clipped: String = text.trim().chars().take(max_chars).collect();
        let mut lines = Vec::new();
        let mut current = String::new();
        let mut truncated = text.trim().chars().count() > max_chars;

        for raw_line in clipped.lines() {
            for word in raw_line.split_whitespace() {
                let candidate = if current.is_empty() { word.to_string() } else { format!("{current} {word}") };
                if !current.is_empty() && self.measure(&candidate, false) > max_w {
                    lines.push(std::mem::take(&mut current));
                    if lines.len() >= max_rows {
                        truncated = true;
                        break;
                    }
                }
                if self.measure(word, false) > max_w {
                    for ch in word.chars() {
                        let next = format!("{current}{ch}");
                        if !current.is_empty() && self.measure(&next, false) > max_w {
                            lines.push(std::mem::take(&mut current));
                            if lines.len() >= max_rows {
                                truncated = true;
                                break;
                            }
                        }
                        current.push(ch);
                    }
                } else {
                    current = if current.is_empty() { word.to_string() } else { format!("{current} {word}") };
                }
                if lines.len() >= max_rows {
                    break;
                }
            }
            if lines.len() >= max_rows {
                break;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                if lines.len() >= max_rows {
                    break;
                }
            }
        }
        if !current.is_empty() && lines.len() < max_rows {
            lines.push(current);
        }
        if truncated && let Some(last) = lines.last_mut() {
            while !last.is_empty() && self.measure(&format!("{last}..."), false) > max_w {
                last.pop();
            }
            last.push_str("...");
        }
        lines
    }
}

struct Outline(PathBuilder);
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) { self.0.move_to(x, y); }
    fn line_to(&mut self, x: f32, y: f32) { self.0.line_to(x, y); }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) { self.0.quad_to(x1, y1, x, y); }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) { self.0.cubic_to(x1, y1, x2, y2, x, y); }
    fn close(&mut self) { self.0.close(); }
}

fn rasterize(font: &[u8], c: char, size: f32, line_h: f32, baseline: f32) -> Glyph {
    let Ok(mut face) = Face::parse(font, 0) else { return Glyph { pm: None, adv: size * 0.5 }; };
    let _ = face.set_variation(Tag::from_bytes(b"wght"), 400.0);
    let Some(id) = face.glyph_index(c) else { return Glyph { pm: None, adv: size * 0.5 }; };
    let scale = size / face.units_per_em() as f32;
    let adv = (face.glyph_hor_advance(id).unwrap_or(0) as f32 * scale).max(1.0);
    let mut out = Outline(PathBuilder::new());
    let Some(_) = face.outline_glyph(id, &mut out) else { return Glyph { pm: None, adv }; };
    let Some(path) = out.0.finish() else { return Glyph { pm: None, adv }; };
    let w = (path.bounds().right() * scale).ceil().max(adv) as u32 + 2;
    let Some(mut pm) = Pixmap::new(w.max(1), (line_h as u32).max(1)) else { return Glyph { pm: None, adv }; };
    let mut paint = Paint::default();
    paint.set_color(Color::WHITE);
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::from_row(scale, 0.0, 0.0, -scale, 0.0, baseline), None);
    Glyph { pm: Some(pm), adv }
}

fn blit_tinted(dst: &mut Pixmap, mask: &Pixmap, x: i32, y: i32, col: Color) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (mw, mh) = (mask.width() as i32, mask.height() as i32);
    let (cr, cg, cb, ca) = ((col.red() * 255.0) as u32, (col.green() * 255.0) as u32, (col.blue() * 255.0) as u32, col.alpha());
    let src = mask.data();
    let out = dst.data_mut();
    for gy in 0..mh {
        let py = y + gy;
        if py < 0 || py >= dh {
            continue;
        }
        for gx in 0..mw {
            let px = x + gx;
            if px < 0 || px >= dw {
                continue;
            }
            let a = (src[(gy * mw + gx) as usize * 4 + 3] as f32 * ca) as u32;
            if a == 0 {
                continue;
            }
            let inv = 255 - a;
            let idx = (py * dw + px) as usize * 4;
            out[idx] = ((cr * a + out[idx] as u32 * inv) / 255) as u8;
            out[idx + 1] = ((cg * a + out[idx + 1] as u32 * inv) / 255) as u8;
            out[idx + 2] = ((cb * a + out[idx + 2] as u32 * inv) / 255) as u8;
            out[idx + 3] = (a + (out[idx + 3] as u32 * inv) / 255).min(255) as u8;
        }
    }
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn draw_card(canvas: &mut Pixmap, rect: Rect, r: f32, bg: Color, border: Color, stroke_w: f32) {
    if let Some(path) = rounded_rect(rect.x, rect.y, rect.w, rect.h, r) {
        let mut p = Paint::default();
        p.set_color(bg);
        p.anti_alias = true;
        canvas.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);

        let mut b = Paint::default();
        b.set_color(border);
        b.anti_alias = true;
        canvas.stroke_path(&path, &b, &Stroke { width: stroke_w, ..Stroke::default() }, Transform::identity(), None);
    }
}

pub fn draw_bubble(canvas: &mut Pixmap, fonts: &mut FontCache, bubble: &BubbleState, scale: f32, anchor_x: f32, top_y: f32) -> Rect {
    let pad = 12.0 * scale;
    let card_w = (anchor_x - 12.0 * scale).clamp(220.0 * scale, 360.0 * scale);
    let char_cap = if bubble.is_reply { MAX_BUBBLE_CHARS.max(bubble.text.chars().count()) } else { MAX_BUBBLE_CHARS };
    let lines = fonts.wrap_to_width(&bubble.text, card_w - pad * 2.0, MAX_BUBBLE_LINES, char_cap);
    let hdr_h = fonts.line_h + 4.0 * scale;
    let body_h = (lines.len().max(1) as f32) * fonts.line_h;
    let card_h = pad * 2.0 + hdr_h + body_h;
    let rect = Rect { x: (anchor_x - card_w).max(8.0 * scale), y: top_y, w: card_w, h: card_h };
    let border = if bubble.is_error {
        Color::from_rgba8(255, 77, 94, 240)
    } else {
        Color::from_rgba8(255, 246, 1, 220)
    };
    draw_card(canvas, rect, 10.0 * scale, Color::from_rgba8(11, 11, 11, 242), border, 1.5 * scale);

    let hdr_col = if bubble.is_error {
        Color::from_rgba8(255, 77, 94, 255)
    } else {
        Color::from_rgba8(255, 246, 1, 255)
    };
    fonts.draw_text(canvas, &bubble.header, rect.x + pad, rect.y + pad * 0.8, hdr_col, true, rect.w - pad * 2.0);
    let text_col = Color::from_rgba8(237, 237, 237, 255);
    for (i, line) in lines.iter().enumerate() {
        let ly = rect.y + pad * 0.8 + hdr_h + i as f32 * fonts.line_h;
        fonts.draw_text(canvas, line, rect.x + pad, ly, text_col, false, rect.w - pad * 2.0);
    }
    if !bubble.rest.is_empty() {
        // small blinking arrow in the corner: more is coming, click to skip ahead
        let (ax, ay, r) = (rect.x + rect.w - pad - 4.0 * scale, rect.y + rect.h - pad * 0.9, 5.0 * scale);
        let mut pb = PathBuilder::new();
        pb.move_to(ax - r, ay - r * 0.6);
        pb.line_to(ax + r, ay - r * 0.6);
        pb.line_to(ax, ay + r * 0.7);
        pb.close();
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.set_color(hdr_col);
            p.anti_alias = true;
            canvas.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    }
    rect
}

pub fn draw_input(canvas: &mut Pixmap, fonts: &mut FontCache, input: &InputBox, scale: f32, win_w: f32, win_h: f32) -> Rect {
    let pad = 10.0 * scale;
    let box_w = (win_w - 24.0 * scale).min(360.0 * scale);
    let box_h = fonts.line_h + pad * 2.0;
    let rect = Rect { x: 12.0 * scale, y: win_h - box_h - 12.0 * scale, w: box_w, h: box_h };
    draw_card(canvas, rect, 8.0 * scale, Color::from_rgba8(18, 18, 18, 250), Color::from_rgba8(255, 246, 1, 255), 1.6 * scale);

    let inner_w = rect.w - pad * 2.0;
    let (label, col) = if input.text.is_empty() {
        ("Ask Rema... (Enter send, Esc close)".to_string(), Color::from_rgba8(154, 154, 154, 255))
    } else {
        // Show tail of text if wider than box.
        let mut tail: String = input.text.chars().rev().take(42).collect::<String>().chars().rev().collect();
        if tail.len() < input.text.len() {
            tail = format!("...{tail}");
        }
        (tail, Color::from_rgba8(237, 237, 237, 255))
    };
    let drawn_w = fonts.draw_text(canvas, &label, rect.x + pad, rect.y + pad, col, false, inner_w - 4.0 * scale);
    if (input.blink_time * 2.0) as u32 % 2 == 0 {
        let cx = rect.x + pad + if input.text.is_empty() { 0.0 } else { drawn_w + 2.0 * scale };
        let mut p = Paint::default();
        p.set_color(Color::from_rgba8(255, 246, 1, 255));
        if let Some(r) = tiny_skia::Rect::from_xywh(cx, rect.y + pad, 2.0 * scale, fonts.line_h) {
            canvas.fill_rect(r, &p, Transform::identity(), None);
        }
    }
    rect
}

pub fn draw_wardrobe(canvas: &mut Pixmap, fonts: &mut FontCache, look: &WardrobeLook, scale: f32, win_h: f32) -> WardrobeRects {
    let pad = 10.0 * scale;
    let card_w = 224.0 * scale;
    let row_h = fonts.line_h + 8.0 * scale;
    let hdr_h = fonts.line_h + 8.0 * scale;
    let card_h = pad * 2.0 + hdr_h + WARDROBE_ROWS.len() as f32 * row_h;
    let card = Rect { x: 8.0 * scale, y: win_h - card_h - 14.0 * scale, w: card_w, h: card_h };

    let yellow = Color::from_rgba8(255, 246, 1, 255);
    let text_col = Color::from_rgba8(237, 237, 237, 255);
    let muted = Color::from_rgba8(154, 154, 154, 255);
    draw_card(canvas, card, 10.0 * scale, Color::from_rgba8(11, 11, 11, 244), Color::from_rgba8(255, 246, 1, 220), 1.5 * scale);

    fonts.draw_text(canvas, "WARDROBE", card.x + pad, card.y + pad * 0.85, yellow, true, 130.0 * scale);
    let close_sz = 20.0 * scale;
    let close = Rect { x: card.x + card.w - pad - close_sz, y: card.y + pad * 0.65, w: close_sz, h: close_sz };
    draw_card(canvas, close, 4.0 * scale, Color::from_rgba8(24, 24, 24, 255), Color::from_rgba8(90, 90, 90, 220), 1.0 * scale);
    let x_w = fonts.measure("X", true);
    fonts.draw_text(canvas, "X", close.x + (close.w - x_w) * 0.5, close.y + (close.h - fonts.line_h) * 0.5, text_col, true, close.w);

    let btn_w = 20.0 * scale;
    let val_w = 78.0 * scale;
    let mut rows = [(Rect::default(), Rect::default()); WARDROBE_ROWS.len()];
    for (i, label) in WARDROBE_ROWS.iter().enumerate() {
        let ry = card.y + pad + hdr_h + i as f32 * row_h;
        let ty = ry + (row_h - fonts.line_h) * 0.5;
        fonts.draw_text(canvas, label, card.x + pad, ty, muted, false, 84.0 * scale);

        let prev = Rect { x: card.x + card.w - pad - btn_w * 2.0 - val_w, y: ry + 1.0 * scale, w: btn_w, h: row_h - 2.0 * scale };
        let next = Rect { x: card.x + card.w - pad - btn_w, y: ry + 1.0 * scale, w: btn_w, h: row_h - 2.0 * scale };
        let lw = fonts.measure("<", true);
        let rw = fonts.measure(">", true);
        fonts.draw_text(canvas, "<", prev.x + (prev.w - lw) * 0.5, ty, yellow, true, prev.w);
        fonts.draw_text(canvas, ">", next.x + (next.w - rw) * 0.5, ty, yellow, true, next.w);

        let val = look.row_label(i);
        let vw = fonts.measure(val, false).min(val_w);
        let vx = prev.x + prev.w + (val_w - vw) * 0.5;
        fonts.draw_text(canvas, val, vx, ty, text_col, false, val_w);
        rows[i] = (prev, next);
    }

    WardrobeRects { card, close, rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_respects_line_and_char_limits() {
        let long = "word ".repeat(80);
        let lines = wrap_text(&long, 28, MAX_BUBBLE_LINES);
        assert!(lines.len() <= MAX_BUBBLE_LINES);
        assert!(lines.last().unwrap().ends_with("..."));
    }

    #[test]
    fn long_replies_split_into_pages_that_fit_three_lines() {
        let Some(mut fonts) = FontCache::load(14.0) else { return };
        let text = "I looked at your desk and nothing is late today. The lab report is due tomorrow at nine. Start with the intro, then the plots. I will remind you after lunch if you want.";
        let pages = paginate(&mut fonts, text, 196.0);
        assert!(pages.len() >= 2);
        for p in &pages {
            assert!(fonts.wrap_to_width(p, 196.0, 40, 700).len() <= PAGE_LINES, "page too tall: {p}");
        }
    }

    #[test]
    fn long_replies_over_700_chars_reach_the_end_without_cutoff() {
        let Some(mut fonts) = FontCache::load(14.0) else { return };
        let mut text = "Start of the reply. ".to_string();
        text.push_str(&"Middle detail sentence for testing. ".repeat(26));
        text.push_str("FinalEndingToken.");
        assert!(text.len() > 800);
        let pages = paginate(&mut fonts, &text, 196.0);
        assert!(pages.len() >= 8);
        assert!(pages.last().unwrap().contains("FinalEndingToken."));
        for p in &pages {
            assert!(fonts.wrap_to_width(p, 196.0, 40, MAX_REPLY_CHARS).len() <= PAGE_LINES, "page too tall: {p}");
        }
    }

    #[test]
    fn input_box_submits_and_clears() {
        let mut box_state = InputBox { open: true, ..Default::default() };
        box_state.push_str("hi rema\n");
        assert_eq!(box_state.take_submit().as_deref(), Some("hi rema"));
        assert!(!box_state.open && box_state.text.is_empty());
    }

    #[test]
    fn wardrobe_card_lays_out_close_and_five_arrow_rows_inside_card() {
        let Some(mut fonts) = FontCache::load(14.0) else { return };
        let mut pm = Pixmap::new(430, 480).unwrap();
        let rects = draw_wardrobe(&mut pm, &mut fonts, &WardrobeLook::default(), 1.0, 480.0);
        assert_eq!(rects.rows.len(), 5);
        assert!(rects.card.w > 0.0 && rects.card.h > 0.0);
        assert!(rects.card.contains(rects.close.x + 1.0, rects.close.y + 1.0));
        for (prev, next) in rects.rows {
            assert!(rects.card.contains(prev.x + 1.0, prev.y + 1.0));
            assert!(rects.card.contains(next.x + 1.0, next.y + 1.0));
            assert!(prev.x + prev.w < next.x);
        }
    }
}
