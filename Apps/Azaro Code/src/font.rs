//! The monospace font, its cell size, and a cache of glyphs drawn once as alpha masks.

use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};
use ttf_parser::{Face, OutlineBuilder, Tag};

pub struct Glyph {
    pub w: usize,
    pub h: usize,
    pub alpha: Vec<u8>,
}

#[derive(Clone)]
struct FontFile {
    data: Rc<Vec<u8>>,
    /// Bold comes from the variable weight axis instead of a separate file.
    bold_axis: bool,
}

pub struct Fonts {
    regular: FontFile,
    bold: FontFile,
    /// Fallback paths, each read only when a letter first needs it.
    fallback: Vec<(String, Option<FontFile>)>,
    pub size: f32,
    pub cell_w: usize,
    pub cell_h: usize,
    baseline: f32,
    /// Keyed by letter, bold, italic.
    cache: HashMap<(char, bool, bool), Option<Glyph>>,
}

fn read(path: &str) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

impl Fonts {
    pub fn load(size: f32) -> Option<Fonts> {
        let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
        let pairs: [(String, Option<String>); 3] = [
            (win.clone() + "CascadiaMono.ttf", None),
            (win.clone() + "consola.ttf", Some(win.clone() + "consolab.ttf")),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".into(), Some("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf".into())),
        ];
        let (regular, bold) = pairs.iter().find_map(|(r, b)| {
            let data = Rc::new(read(r)?);
            let bold = match b.as_deref().and_then(read) {
                Some(d) => FontFile { data: Rc::new(d), bold_axis: false },
                None => FontFile { data: data.clone(), bold_axis: true },
            };
            Some((FontFile { data, bold_axis: false }, bold))
        })?;
        // Braille spinners, arrows and symbols that agents print but code fonts often lack
        let fallback = [win.clone() + "seguisym.ttf", win + "segoeui.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into()]
            .into_iter()
            .map(|p| (p, None))
            .collect();
        let mut f = Fonts { regular, bold, fallback, size, cell_w: 1, cell_h: 1, baseline: 0.0, cache: HashMap::new() };
        f.set_size(size);
        Some(f)
    }

    /// The same fonts at another size, sharing the font files (preview headings).
    pub fn sized(&self, size: f32) -> Fonts {
        let mut f = Fonts {
            regular: self.regular.clone(),
            bold: self.bold.clone(),
            fallback: self.fallback.clone(),
            size,
            cell_w: 1,
            cell_h: 1,
            baseline: 0.0,
            cache: HashMap::new(),
        };
        f.set_size(size);
        f
    }

    pub fn set_size(&mut self, size: f32) {
        let Ok(face) = Face::parse(&self.regular.data, 0) else { return };
        let scale = size / face.units_per_em() as f32;
        let adv = face.glyph_index('M').and_then(|g| face.glyph_hor_advance(g)).unwrap_or(face.units_per_em() / 2);
        self.size = size;
        self.cell_w = (adv as f32 * scale).round().max(1.0) as usize;
        // ascender to descender with no line gap, so box drawing lines touch the rows above and below
        self.cell_h = ((face.ascender() - face.descender()) as f32 * scale).ceil().max(1.0) as usize;
        self.baseline = face.ascender() as f32 * scale;
        self.cache.clear();
    }

    pub fn glyph(&mut self, c: char, bold: bool, italic: bool) -> Option<&Glyph> {
        if !self.cache.contains_key(&(c, bold, italic)) {
            let w = self.cell_w;
            let (size, h, base) = (self.size, self.cell_h, self.baseline);
            let main = if bold { &self.bold } else { &self.regular };
            let mut g = draw(main, main.bold_axis, italic, c, size, w, h, base);
            for (path, font) in &mut self.fallback {
                if g.is_some() {
                    break;
                }
                if font.is_none() {
                    // an empty file marks a missing font so it isn't read again
                    *font = Some(FontFile { data: Rc::new(read(path).unwrap_or_default()), bold_axis: false });
                }
                g = font.as_ref().and_then(|f| draw(f, false, italic, c, size, w, h, base));
            }
            self.cache.insert((c, bold, italic), g);
        }
        self.cache.get(&(c, bold, italic)).and_then(Option::as_ref)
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

fn draw(font: &FontFile, bold_axis: bool, italic: bool, c: char, size: f32, w: usize, h: usize, baseline: f32) -> Option<Glyph> {
    let mut face = Face::parse(&font.data, 0).ok()?;
    if bold_axis {
        face.set_variation(Tag::from_bytes(b"wght"), 700.0);
    }
    let id = face.glyph_index(c)?;
    let scale = size / face.units_per_em() as f32;
    let mut out = Outline(PathBuilder::new());
    face.outline_glyph(id, &mut out)?;
    let path = out.0.finish()?;
    // glyphs from proportional fallback fonts can be wider than the cell: squeeze them in and centre them
    let adv = face.glyph_hor_advance(id).unwrap_or(0) as f32 * scale;
    let sx = if adv > w as f32 { w as f32 / adv } else { 1.0 };
    let dx = (w as f32 - adv * sx).max(0.0) / 2.0;
    let mut pm = Pixmap::new(w as u32, h as u32)?;
    let mut paint = Paint::default();
    paint.set_color(Color::WHITE);
    // code fonts here have no italic file, so italic is the regular glyph slanted 12 degrees
    let (kx, shift) = if italic { (0.2 * scale * sx, 0.1 * baseline) } else { (0.0, 0.0) };
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::from_row(scale * sx, 0.0, kx, -scale, dx - shift, baseline), None);
    Some(Glyph { w, h, alpha: pm.data().chunks_exact(4).map(|p| p[3]).collect() })
}
