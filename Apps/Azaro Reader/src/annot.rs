//! Edits made in the View tab, kept as standard PDF annotations: highlight,
//! underline, strike out, ink, box, ellipse, sticky note and text box. Each one carries its
//! own appearance stream so every PDF reader draws it the same way.

use crate::document::Page;
use crate::object::{Dict, Obj};
use crate::render::{Appearance, IDENT, M, apply, invert, page_matrix};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Highlight,
    Underline,
    StrikeOut,
    Ink,
    Square,
    Circle,
    Note,
    FreeText,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Annot {
    pub page: usize,
    pub kind: Kind,
    /// markup: one box per line, PDF user space
    pub quads: Vec<[f64; 4]>,
    /// ink: strokes in PDF user space
    pub ink: Vec<Vec<(f64, f64)>>,
    pub rect: [f64; 4],
    pub color: [f64; 3],
    pub contents: String,
    pub text: Option<TextBox>,
}

/// A typed text box: where it was put on the page as shown, and how to get from there to user space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    pub at: (f32, f32),
    pub size: f32,
    to_user: M,
}

pub const YELLOW: [f64; 3] = [1.0, 0.965, 0.004];
pub const RED: [f64; 3] = [0.9, 0.12, 0.2];
pub const BLACK: u32 = 0x111111;
/// Toolbar swatch palette (0xRRGGBB).
pub const PALETTE: [u32; 7] = [0xFFF601, 0xE61F33, 0x00F1E7, 0x38E54D, 0x3B82F6, 0xFF9A3C, BLACK];
pub const PALETTE_NAMES: [&str; 7] = ["Yellow", "Red", "Aqua", "Green", "Blue", "Orange", "Black"];
const LINE_W: f64 = 2.0;
pub const TEXT_PAD: f32 = 2.0;
pub const TEXT_LEADING: f32 = 1.2;
/// Baseline of the first line below the top of a text box, in font sizes.
pub const TEXT_ASCENT: f32 = 0.9;

/// Helvetica advance widths for ' ' to '~', in thousandths of the font size.
#[rustfmt::skip]
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// The built in PDF fonts only hold Latin letters.
pub fn printable(c: char) -> bool {
    c == '\n' || (' '..='~').contains(&c) || ('\u{a0}'..='\u{ff}').contains(&c)
}

pub fn text_width(line: &str, size: f32) -> f32 {
    line.chars().map(|c| HELVETICA.get((c as usize).wrapping_sub(32)).copied().unwrap_or(611) as f32).sum::<f32>() * size / 1000.0
}

pub fn rgb_f64(hex: u32) -> [f64; 3] {
    [((hex >> 16) & 255) as f64 / 255.0, ((hex >> 8) & 255) as f64 / 255.0, (hex & 255) as f64 / 255.0]
}

pub fn rgb_u32(c: [f64; 3]) -> u32 {
    let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (q(c[0]) << 16) | (q(c[1]) << 8) | q(c[2])
}

/// From the page as shown (points, top left origin, after /Rotate) to PDF user space.
pub fn view_to_user(page: &Page) -> M {
    invert(&page_matrix(page, 1.0).0)
}

fn user_box(m: &M, r: [f32; 4]) -> [f64; 4] {
    let pts = [apply(m, r[0] as f64, r[1] as f64), apply(m, r[2] as f64, r[3] as f64)];
    [pts[0].0.min(pts[1].0), pts[0].1.min(pts[1].1), pts[0].0.max(pts[1].0), pts[0].1.max(pts[1].1)]
}

fn union(boxes: impl IntoIterator<Item = [f64; 4]>, pad: f64) -> [f64; 4] {
    let mut u = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for b in boxes {
        u = [u[0].min(b[0]), u[1].min(b[1]), u[2].max(b[2]), u[3].max(b[3])];
    }
    [u[0] - pad, u[1] - pad, u[2] + pad, u[3] + pad]
}

impl Annot {
    /// Highlight, underline or strike out over the line boxes of a text selection.
    pub fn markup(page: &Page, kind: Kind, view_rects: &[[f32; 4]]) -> Annot {
        let m = view_to_user(page);
        let quads: Vec<[f64; 4]> = view_rects.iter().map(|r| user_box(&m, *r)).collect();
        let color = if kind == Kind::Highlight { YELLOW } else { RED };
        Annot { page: page.index, kind, rect: union(quads.iter().copied(), 1.0), quads, ink: vec![], color, contents: String::new(), text: None }
    }

    pub fn ink(page: &Page, strokes: &[Vec<(f32, f32)>]) -> Annot {
        let m = view_to_user(page);
        let ink: Vec<Vec<(f64, f64)>> = strokes.iter().map(|s| s.iter().map(|p| apply(&m, p.0 as f64, p.1 as f64)).collect()).collect();
        let rect = union(ink.iter().flatten().map(|p| [p.0, p.1, p.0, p.1]), LINE_W);
        Annot { page: page.index, kind: Kind::Ink, quads: vec![], ink, rect, color: RED, contents: String::new(), text: None }
    }

    /// Box or ellipse between two corners.
    pub fn shape(page: &Page, kind: Kind, a: (f32, f32), b: (f32, f32)) -> Annot {
        let rect = user_box(&view_to_user(page), [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]);
        Annot { page: page.index, kind, quads: vec![], ink: vec![], rect, color: RED, contents: String::new(), text: None }
    }

    pub fn note(page: &Page, at: (f32, f32)) -> Annot {
        let (x, y) = apply(&view_to_user(page), at.0 as f64, at.1 as f64);
        Annot { page: page.index, kind: Kind::Note, quads: vec![], ink: vec![], rect: [x, y - 20.0, x + 20.0, y], color: YELLOW, contents: String::new(), text: None }
    }

    /// Text typed on the page with its top left corner at `at`.
    pub fn free_text(page: &Page, at: (f32, f32), size: f32, contents: &str) -> Annot {
        let to_user = view_to_user(page);
        let w = contents.split('\n').map(|l| text_width(l, size)).fold(size, f32::max) + 2.0 * TEXT_PAD;
        let h = contents.split('\n').count() as f32 * size * TEXT_LEADING + 2.0 * TEXT_PAD;
        let rect = user_box(&to_user, [at.0, at.1, at.0 + w, at.1 + h]);
        let text = Some(TextBox { at, size, to_user });
        Annot { page: page.index, kind: Kind::FreeText, quads: vec![], ink: vec![], rect, color: rgb_f64(BLACK), contents: contents.into(), text }
    }

    pub fn with_color(mut self, hex: u32) -> Self {
        self.color = rgb_f64(hex);
        self
    }

    pub fn subtype(&self) -> &'static str {
        match self.kind {
            Kind::Highlight => "Highlight",
            Kind::Underline => "Underline",
            Kind::StrikeOut => "StrikeOut",
            Kind::Ink => "Ink",
            Kind::Square => "Square",
            Kind::Circle => "Circle",
            Kind::Note => "Text",
            Kind::FreeText => "FreeText",
        }
    }

    /// Appearance content stream, drawn in user space (BBox = Rect, identity matrix).
    pub fn content(&self) -> String {
        let [r, g, b] = self.color;
        let mut s = String::new();
        let f = |v: f64| format!("{v:.2}");
        match self.kind {
            Kind::Highlight => {
                s += &format!("/G0 gs {} {} {} rg\n", f(r), f(g), f(b));
                for q in &self.quads {
                    s += &format!("{} {} {} {} re f\n", f(q[0]), f(q[1]), f(q[2] - q[0]), f(q[3] - q[1]));
                }
            }
            Kind::Underline | Kind::StrikeOut => {
                s += &format!("{} {} {} RG\n", f(r), f(g), f(b));
                for q in &self.quads {
                    let h = q[3] - q[1];
                    // glyph boxes run from the descender (20% of the box) to the ascender
                    let y = q[1] + h * if self.kind == Kind::Underline { 0.15 } else { 0.45 };
                    s += &format!("{} w {} {} m {} {} l S\n", f((h / 14.0).max(0.5)), f(q[0]), f(y), f(q[2]), f(y));
                }
            }
            Kind::Ink => {
                s += &format!("{} w 1 J 1 j {} {} {} RG\n", f(LINE_W), f(r), f(g), f(b));
                for st in &self.ink {
                    for (i, p) in st.iter().enumerate() {
                        s += &format!("{} {} {}\n", f(p.0), f(p.1), if i == 0 { "m" } else { "l" });
                    }
                    if st.len() == 1 {
                        s += &format!("{} {} l\n", f(st[0].0 + 0.1), f(st[0].1));
                    }
                    s += "S\n";
                }
            }
            Kind::Square => {
                let [x0, y0, x1, y1] = self.rect;
                let h = LINE_W / 2.0;
                s += &format!("{} w {} {} {} RG {} {} {} {} re S\n", f(LINE_W), f(r), f(g), f(b), f(x0 + h), f(y0 + h), f(x1 - x0 - LINE_W), f(y1 - y0 - LINE_W));
            }
            Kind::Circle => {
                let [x0, y0, x1, y1] = self.rect;
                let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let (rx, ry) = (((x1 - x0) - LINE_W) / 2.0, ((y1 - y0) - LINE_W) / 2.0);
                // four Bezier quarters; 0.5523 puts the control points on a circle
                let (kx, ky) = (rx * 0.5523, ry * 0.5523);
                s += &format!("{} w {} {} {} RG\n", f(LINE_W), f(r), f(g), f(b));
                s += &format!("{} {} m\n", f(cx + rx), f(cy));
                s += &format!("{} {} {} {} {} {} c\n", f(cx + rx), f(cy + ky), f(cx + kx), f(cy + ry), f(cx), f(cy + ry));
                s += &format!("{} {} {} {} {} {} c\n", f(cx - kx), f(cy + ry), f(cx - rx), f(cy + ky), f(cx - rx), f(cy));
                s += &format!("{} {} {} {} {} {} c\n", f(cx - rx), f(cy - ky), f(cx - kx), f(cy - ry), f(cx), f(cy - ry));
                s += &format!("{} {} {} {} {} {} c S\n", f(cx + kx), f(cy - ry), f(cx + rx), f(cy - ky), f(cx + rx), f(cy));
            }
            Kind::Note => {
                let [x0, y0, ..] = self.rect;
                s += &format!("{} {} {} rg 0.1 0.1 0.1 RG 1 w {} {} 19 19 re B\n", f(r), f(g), f(b), f(x0 + 0.5), f(y0 + 0.5));
                for dy in [14.0, 10.0, 6.0] {
                    s += &format!("{} {} m {} {} l S\n", f(x0 + 4.0), f(y0 + dy), f(x0 + 16.0), f(y0 + dy));
                }
            }
            Kind::FreeText => {
                if let Some(t) = self.text {
                    let [ma, mb, mc, md, me, mf] = t.to_user;
                    // drawn in the page as shown (y downwards), so it stays upright on rotated pages
                    s += &format!("q {ma:.5} {mb:.5} {mc:.5} {md:.5} {} {} cm BT /F0 {} Tf {} {} {} rg\n", f(me), f(mf), f(t.size as f64), f(r), f(g), f(b));
                    for (i, line) in self.contents.split('\n').enumerate() {
                        let y = t.at.1 + TEXT_PAD + t.size * (TEXT_ASCENT + i as f32 * TEXT_LEADING);
                        let hex: String = line.chars().map(|c| format!("{:02X}", if printable(c) { c as u32 } else { '?' as u32 })).collect();
                        s += &format!("1 0 0 -1 {} {} Tm <{hex}> Tj\n", f((t.at.0 + TEXT_PAD) as f64), f(y as f64));
                    }
                    s += "ET Q\n";
                }
            }
        }
        s
    }

    pub fn resources(&self) -> Dict {
        let mut res = Dict::new();
        if self.kind == Kind::Highlight {
            let mut g0 = Dict::new();
            g0.insert("BM".into(), Obj::Name("Multiply".into()));
            let mut egs = Dict::new();
            egs.insert("G0".into(), Obj::Dict(g0));
            res.insert("ExtGState".into(), Obj::Dict(egs));
        }
        if self.kind == Kind::FreeText {
            let font: Dict = [("Type", "Font"), ("Subtype", "Type1"), ("BaseFont", "Helvetica"), ("Encoding", "WinAnsiEncoding")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), Obj::Name(v.into())))
                .collect();
            let mut fonts = Dict::new();
            fonts.insert("F0".into(), Obj::Dict(font));
            res.insert("Font".into(), Obj::Dict(fonts));
        }
        res
    }

    pub fn appearance(&self) -> Appearance {
        Appearance { data: self.content().into_bytes(), res: self.resources(), bbox: self.rect, matrix: IDENT, rect: self.rect }
    }

    /// The annotation dictionary as written to the file.
    pub fn pdf_dict(&self, page_ref: (u32, u16), ap: u32) -> String {
        let f = |v: f64| format!("{v:.2}");
        let [x0, y0, x1, y1] = self.rect;
        let [r, g, b] = self.color;
        let mut s = format!(
            "<< /Type /Annot /Subtype /{} /Rect [{} {} {} {}] /F 4 /P {} {} R /AP << /N {} 0 R >>",
            self.subtype(), f(x0), f(y0), f(x1), f(y1), page_ref.0, page_ref.1, ap
        );
        // on a text box /C means the background, which stays clear
        if self.kind != Kind::FreeText {
            s += &format!(" /C [{} {} {}]", f(r), f(g), f(b));
        }
        match self.kind {
            Kind::Highlight | Kind::Underline | Kind::StrikeOut => {
                // Acrobat's corner order: upper left, upper right, lower left, lower right
                s += " /QuadPoints [";
                for q in &self.quads {
                    s += &format!("{} {} {} {} {} {} {} {} ", f(q[0]), f(q[3]), f(q[2]), f(q[3]), f(q[0]), f(q[1]), f(q[2]), f(q[1]));
                }
                s += "]";
            }
            Kind::Ink => {
                s += " /InkList [";
                for st in &self.ink {
                    s += "[";
                    for p in st {
                        s += &format!("{} {} ", f(p.0), f(p.1));
                    }
                    s += "]";
                }
                s += &format!("] /BS << /W {} >>", f(LINE_W));
            }
            Kind::Square | Kind::Circle => s += &format!(" /BS << /W {} >>", f(LINE_W)),
            Kind::Note => s += " /Name /Comment /Open false",
            Kind::FreeText => {
                let size = self.text.map_or(12.0, |t| t.size);
                s += &format!(" /DA ({} {} {} rg /Helv {size:.1} Tf) /BS << /W 0 >>", f(r), f(g), f(b));
            }
        }
        if !self.contents.is_empty() {
            // UTF-16BE with a byte order mark covers any language
            s += " /Contents <FEFF";
            for u in self.contents.encode_utf16() {
                s += &format!("{u:04X}");
            }
            s += ">";
        }
        s + " >>"
    }
}
