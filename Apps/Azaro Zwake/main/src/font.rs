// Proportional UI font loader and glyph alpha cache using ttf-parser and tiny-skia.

use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};
use ttf_parser::{Face, OutlineBuilder, Tag};

pub struct Glyph {
    pub w: usize,
    pub h: usize,
    pub adv: i32,
    pub alpha: Vec<u8>,
}

struct FontFile {
    data: Rc<Vec<u8>>,
    bold_axis: bool,
}

pub struct Fonts {
    regular: FontFile,
    bold: FontFile,
    fallback: Vec<(String, Option<FontFile>)>,
    pub size: f32,
    pub line_h: usize,
    pub em_w: usize,
    baseline: f32,
    cache: HashMap<(char, bool), Option<Glyph>>,
}

fn read(path: &str) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

impl Fonts {
    pub fn load(size: f32) -> Option<Fonts> {
        let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
        let pairs: [(String, Option<String>); 4] = [
            (win.clone() + "segoeui.ttf", Some(win.clone() + "segoeuib.ttf")),
            (win.clone() + "CascadiaMono.ttf", None),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(), Some("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into())),
            ("/usr/share/fonts/dejavu/DejaVuSans.ttf".into(), Some("/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf".into())),
        ];
        let (regular, bold) = pairs.iter().find_map(|(r, b)| {
            let data = Rc::new(read(r)?);
            let bold = match b.as_deref().and_then(read) {
                Some(d) => FontFile { data: Rc::new(d), bold_axis: false },
                None => FontFile { data: data.clone(), bold_axis: true },
            };
            Some((FontFile { data, bold_axis: false }, bold))
        })?;
        let fallback = [
            win.clone() + "seguisym.ttf",
            win + "CascadiaMono.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
        ]
        .into_iter()
        .map(|p| (p, None))
        .collect();
        let mut f = Fonts {
            regular,
            bold,
            fallback,
            size,
            line_h: 1,
            em_w: 1,
            baseline: 0.0,
            cache: HashMap::new(),
        };
        f.set_size(size);
        Some(f)
    }

    pub fn set_size(&mut self, size: f32) {
        let Ok(face) = Face::parse(&self.regular.data, 0) else { return };
        let scale = size / face.units_per_em() as f32;
        let adv = face.glyph_index('M').and_then(|g| face.glyph_hor_advance(g)).unwrap_or(face.units_per_em() / 2);
        self.size = size;
        self.em_w = (adv as f32 * scale).round().max(1.0) as usize;
        self.line_h = ((face.ascender() - face.descender()) as f32 * scale).ceil().max(1.0) as usize;
        self.baseline = face.ascender() as f32 * scale;
        self.cache.clear();
    }

    pub fn glyph(&mut self, c: char, bold: bool) -> Option<&Glyph> {
        if !self.cache.contains_key(&(c, bold)) {
            let (size, h, base) = (self.size, self.line_h, self.baseline);
            let main = if bold { &self.bold } else { &self.regular };
            let mut g = draw(main, main.bold_axis, c, size, h, base);
            for (path, font) in &mut self.fallback {
                if g.is_some() {
                    break;
                }
                if font.is_none() {
                    *font = Some(FontFile { data: Rc::new(read(path).unwrap_or_default()), bold_axis: false });
                }
                g = font.as_ref().and_then(|f| draw(f, false, c, size, h, base));
            }
            self.cache.insert((c, bold), g);
        }
        self.cache.get(&(c, bold)).and_then(Option::as_ref)
    }

    pub fn measure(&mut self, s: &str, bold: bool) -> i32 {
        let space = (self.size * 0.28).round().max(3.0) as i32;
        let fallback_adv = self.em_w as i32 / 2;
        let mut x = 0i32;
        for c in s.chars() {
            if c == ' ' {
                x += space;
            } else if !c.is_control() {
                x += self.glyph(c, bold).map_or(fallback_adv, |g| g.adv);
            }
        }
        x
    }

    pub fn wrap(&mut self, s: &str, max_w: i32, bold: bool) -> Vec<String> {
        if max_w <= 20 {
            return vec![s.to_string()];
        }
        let mut out = Vec::new();
        for para in s.split('\n') {
            if para.is_empty() {
                out.push(String::new());
                continue;
            }
            let mut line = String::new();
            for word in para.split_inclusive(' ') {
                let candidate = format!("{line}{word}");
                if !line.is_empty() && self.measure(candidate.trim_end(), bold) > max_w {
                    out.push(line.trim_end().to_string());
                    line = word.trim_start().to_string();
                } else {
                    line = candidate;
                }
                while self.measure(line.trim_end(), bold) > max_w && line.chars().count() > 1 {
                    let mut cut = 0;
                    for (idx, ch) in line.char_indices() {
                        let next = idx + ch.len_utf8();
                        if self.measure(&line[..next], bold) > max_w && idx > 0 {
                            break;
                        }
                        cut = next;
                    }
                    if cut == 0 {
                        break;
                    }
                    out.push(line[..cut].to_string());
                    line = line[cut..].to_string();
                }
            }
            out.push(line.trim_end().to_string());
        }
        if out.is_empty() {
            out.push(String::new());
        }
        out
    }
}

struct Outline(PathBuilder);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) { self.0.move_to(x, y) }
    fn line_to(&mut self, x: f32, y: f32) { self.0.line_to(x, y) }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) { self.0.quad_to(x1, y1, x, y) }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) { self.0.cubic_to(x1, y1, x2, y2, x, y) }
    fn close(&mut self) { self.0.close() }
}

fn draw(font: &FontFile, bold_axis: bool, c: char, size: f32, h: usize, baseline: f32) -> Option<Glyph> {
    let mut face = Face::parse(&font.data, 0).ok()?;
    if bold_axis {
        face.set_variation(Tag::from_bytes(b"wght"), 700.0);
    }
    let id = face.glyph_index(c)?;
    let scale = size / face.units_per_em() as f32;
    let adv = (face.glyph_hor_advance(id).unwrap_or(0) as f32 * scale).round().max(1.0) as i32;
    let mut out = Outline(PathBuilder::new());
    face.outline_glyph(id, &mut out)?;
    let path = out.0.finish()?;
    let bb = path.bounds();
    let max_x = (bb.right() * scale).ceil().max(adv as f32) as usize + 2;
    let w = max_x.max(1);
    let mut pm = Pixmap::new(w as u32, h as u32)?;
    let mut paint = Paint::default();
    paint.set_color(Color::WHITE);
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::from_row(scale, 0.0, 0.0, -scale, 0.0, baseline), None);
    Some(Glyph { w, h, adv, alpha: pm.data().chunks_exact(4).map(|p| p[3]).collect() })
}
