//! Minimal black-and-white desktop window for Azaro Polish.
//! Uses the same cached winit + softbuffer + tiny-skia + ttf-parser stack as Azaro Reader,
//! with zero network calls unless the user selects Cloud mode.

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use azaro_polish::check::{CheckReport, ESTIMATE_DISCLAIMER, check_text};
use azaro_polish::io::{check_gui_input, next_free_polished_path, read_any, resolve_output_path};
use azaro_polish::detector::{self, Detection};
use azaro_polish::llm::{Backend, Style};
use azaro_polish::view::{self, Block, Line, Sentence};
use azaro_polish::polish::{AiOpts, PolishReport, polish_with_report};
use softbuffer::{Context, Surface};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Rect as SkRect, Stroke, Transform};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Icon, Window, WindowAttributes, WindowId};

// Strictly black, white, and neutral greys for all UI chrome (ZWAKE.md rule 5).
const WHITE: u32 = 0xFFFFFF;
const SURFACE: u32 = 0xF5F5F5;
const ACTIVE_BG: u32 = 0xE6E6E6;
const BORDER: u32 = 0xCFCFCF;
const BORDER_STRONG: u32 = 0x111111;
const TEXT: u32 = 0x111111;
const MUTED: u32 = 0x595959;
const BLACK: u32 = 0x000000;

// Official Polish 32x32 pixel grid from brand/logo. Colours come straight from brand/logo/make-logo.py.
const LOGO_GRID: &str = include_str!("../../../brand/logo/apps/polish/polish32.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Offline,
    Local,
    Cloud,
}

impl Mode {
    fn backend(self) -> Option<Backend> {
        match self {
            Mode::Offline => None,
            Mode::Local => Some(Backend::Local),
            Mode::Cloud => Some(Backend::Cloud),
        }
    }
}

const STYLES: [Style; 5] = [
    Style::General,
    Style::Academic,
    Style::Blog,
    Style::Formal,
    Style::Friendly,
];

fn style_label(s: Style) -> &'static str {
    match s {
        Style::General => "general",
        Style::Academic => "academic",
        Style::Blog => "blog",
        Style::Formal => "formal",
        Style::Friendly => "friendly",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

#[derive(Clone, Debug)]
enum RowKind {
    Score(u8),
    Heading,
    Body,
    Muted,
    Disclaimer,
    Rule,
    Spacer,
    ErrorBox,
    Swatch(u32),
}

#[derive(Clone, Debug)]
struct Row {
    kind: RowKind,
    text: String,
    h: f32,
    bold: bool,
    size: f32,
}

enum ResultView {
    Empty,
    Check { file: PathBuf, report: CheckReport, ai: Option<Result<f32, String>>, details: bool },
    Polish(PolishReport),
    Error(String),
}

enum WorkerMsg {
    Checked { file: PathBuf, result: Result<CheckReport, String>, detection: Option<Result<Detection, String>> },
    Loaded { file: PathBuf, result: Result<Vec<Block>, String> },
    Polished { result: Result<PolishReport, String> },
}

#[derive(Default)]
struct DropTracker {
    hovered: usize,
    batch: Vec<PathBuf>,
}

impl DropTracker {
    fn on_hover(&mut self) {
        self.hovered += 1;
    }
    fn on_cancel(&mut self) {
        self.hovered = 0;
        self.batch.clear();
    }
    fn on_drop(&mut self, path: PathBuf) {
        self.batch.push(path);
    }
    /// Resolves accumulated drop events for one frame. Rejects multi-file drops explicitly.
    fn take_result(&mut self) -> Option<Result<PathBuf, String>> {
        if self.batch.is_empty() {
            return None;
        }
        let multi = self.batch.len() > 1 || self.hovered > 1;
        let first = self.batch.remove(0);
        self.batch.clear();
        self.hovered = 0;
        if multi {
            Some(Err("Drop one file at a time.".to_owned()))
        } else {
            Some(Ok(first))
        }
    }
}

struct HitTargets {
    open_btn: Rect,
    clear_btn: Rect,
    check_btn: Rect,
    polish_btn: Rect,
    mode_btns: [(Mode, Rect); 3],
    model_box: Rect,
    style_btns: Vec<(Style, Rect)>,
    save_as_btn: Rect,
    reset_out_btn: Rect,
    results_box: Rect,
    scroll_track: Rect,
    scroll_thumb: Rect,
    drop_zone: Rect,
    page: Rect,
    details_btn: Rect,
    sentence_boxes: Vec<(Rect, usize)>,
}

impl Default for HitTargets {
    fn default() -> Self {
        let z = Rect::new(0.0, 0.0, 0.0, 0.0);
        Self {
            open_btn: z,
            clear_btn: z,
            check_btn: z,
            polish_btn: z,
            mode_btns: [(Mode::Offline, z), (Mode::Local, z), (Mode::Cloud, z)],
            model_box: z,
            style_btns: Vec::new(),
            save_as_btn: z,
            reset_out_btn: z,
            results_box: z,
            scroll_track: z,
            scroll_thumb: z,
            drop_zone: z,
            page: z,
            details_btn: z,
            sentence_boxes: Vec::new(),
        }
    }
}

struct UiFont {
    reg: Option<Vec<u8>>,
    bold: Option<Vec<u8>>,
    italic: Option<Vec<u8>>,
    bold_italic: Option<Vec<u8>>,
    cache: RefCell<HashMap<(u8, char, u16), CachedGlyph>>,
}

struct CachedGlyph {
    adv: f32,
    x0: i32,
    y0: i32,
    w: u32,
    h: u32,
    alpha: Vec<u8>,
}

struct Outline(PathBuilder);

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) { self.0.move_to(x, y) }
    fn line_to(&mut self, x: f32, y: f32) { self.0.line_to(x, y) }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) { self.0.quad_to(x1, y1, x, y) }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y)
    }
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
    let path = ob.0.finish()?.transform(Transform::from_row(k, 0.0, 0.0, -k, 0.0, 0.0))?;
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

impl UiFont {
    fn load() -> Self {
        let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
        let read = |paths: &[String]| paths.iter().find_map(|p| std::fs::read(p).ok());
        let reg = read(&[
            win.clone() + "segoeui.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf".into(),
        ]);
        let italic = read(&[win.clone() + "segoeuii.ttf"]);
        let bold_italic = read(&[win.clone() + "seguisbi.ttf", win.clone() + "segoeuiz.ttf"]);
        let bold = read(&[
            win.clone() + "seguisb.ttf",
            win + "segoeuib.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into(),
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf".into(),
        ]);
        Self { reg, bold, italic, bold_italic, cache: RefCell::new(HashMap::new()) }
    }

    fn run(&self, bold: bool, pm: Option<&mut Pixmap>, s: &str, x: f32, base: f32, size: f32, c: u32) -> f32 {
        self.run_face(u8::from(bold), pm, s, x, base, size, c)
    }

    /// `face`: 1 is bold, 2 is italic, 3 is both.
    fn run_face(&self, face: u8, mut pm: Option<&mut Pixmap>, s: &str, x: f32, base: f32, size: f32, c: u32) -> f32 {
        let data = match face {
            1 => &self.bold,
            2 => &self.italic,
            3 => &self.bold_italic,
            _ => &self.reg,
        };
        let data = data.as_deref().or(self.reg.as_deref());
        let Some(data) = data else {
            return s.chars().count() as f32 * size * 0.52;
        };
        let sz_key = (size * 10.0).round().clamp(10.0, 2000.0) as u16;
        let mut pen = x;
        let by = base.round() as i32;
        for ch in s.chars() {
            let key = (face, ch, sz_key);
            if !self.cache.borrow().contains_key(&key) {
                if let Some(cg) = raster_glyph(data, ch, size) {
                    let mut cache = self.cache.borrow_mut();
                    if cache.len() >= 1500 {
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

    fn width(&self, s: &str, size: f32, bold: bool) -> f32 {
        self.run(bold, None, s, 0.0, 0.0, size, 0)
    }

    fn text(&self, pm: &mut Pixmap, s: &str, x: f32, cy: f32, size: f32, c: u32, bold: bool) -> f32 {
        self.run(bold, Some(pm), s, x, cy + size * 0.35, size, c)
    }

    fn fit(&self, s: &str, size: f32, bold: bool, max_w: f32) -> String {
        if self.width(s, size, bold) <= max_w {
            return s.to_owned();
        }
        let mut chars: Vec<char> = s.chars().collect();
        while !chars.is_empty() {
            let cand: String = chars.iter().collect::<String>() + "...";
            if self.width(&cand, size, bold) <= max_w {
                return cand;
            }
            chars.pop();
        }
        "...".to_owned()
    }
}

fn wrap_lines(text: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    if max_w <= 1.0 {
        return vec![text.to_owned()];
    }
    let mut out = Vec::new();
    for para in text.split('\n') {
        if para.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let cand = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
            if measure(&cand) <= max_w {
                cur = cand;
            } else {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                if measure(word) <= max_w {
                    cur = word.to_owned();
                } else {
                    // Hard-break single long tokens (paths, URLs) so nothing overflows the card.
                    let mut chunk = String::new();
                    for ch in word.chars() {
                        let next = format!("{chunk}{ch}");
                        if !chunk.is_empty() && measure(&next) > max_w {
                            out.push(std::mem::take(&mut chunk));
                        }
                        chunk.push(ch);
                    }
                    cur = chunk;
                }
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn paint(c: u32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255);
    p.anti_alias = true;
    p
}

fn fill(pm: &mut Pixmap, r: Rect, c: u32) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    if let Some(sr) = SkRect::from_xywh(r.x, r.y, r.w, r.h) {
        pm.fill_rect(sr, &paint(c), Transform::identity(), None);
    }
}

fn stroke_rect(pm: &mut Pixmap, r: Rect, c: u32, thickness: f32) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let h = thickness * 0.5;
    let Some(sr) = SkRect::from_xywh(r.x + h, r.y + h, (r.w - thickness).max(0.0), (r.h - thickness).max(0.0)) else {
        return;
    };
    let path = PathBuilder::from_rect(sr);
    let stroke = Stroke { width: thickness, ..Stroke::default() };
    pm.stroke_path(&path, &paint(c), &stroke, Transform::identity(), None);
}

fn round_rect(pm: &mut Pixmap, r: Rect, rad: f32, fill_c: u32, border_c: Option<(u32, f32)>) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let rad = rad.min(r.w * 0.5).min(r.h * 0.5);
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
        pm.fill_path(&p, &paint(fill_c), FillRule::Winding, Transform::identity(), None);
        if let Some((bc, bw)) = border_c {
            let stroke = Stroke { width: bw, ..Stroke::default() };
            pm.stroke_path(&p, &paint(bc), &stroke, Transform::identity(), None);
        }
    }
}

/// Decodes `polish32.txt` into RGBA pixels using `make-logo.py`'s exact palette.
/// When `bw` is true, applies `make-logo.py`'s `bw()` swap for white backgrounds (`#4D9DFF` for `R`).
fn decode_logo(bw: bool) -> (u32, u32, Vec<[u8; 4]>) {
    let rows: Vec<&str> = LOGO_GRID.split_whitespace().collect();
    let h = rows.len() as u32;
    let w = rows.first().map(|r| r.len()).unwrap_or(0) as u32;
    let mut px = Vec::with_capacity((w * h) as usize);
    for row in rows {
        for ch in row.chars() {
            let rgba = if bw {
                match ch {
                    '.' => [0, 0, 0, 0],
                    'K' | 'Y' | 'W' => [255, 255, 255, 255],
                    'R' => [0x4D, 0x9D, 0xFF, 255],
                    _ => [0, 0, 0, 255],
                }
            } else {
                match ch {
                    '.' => [0, 0, 0, 0],
                    'K' => [0, 0, 0, 255],
                    'Y' => [0xFF, 0xF6, 0x01, 255],
                    'C' => [0x00, 0xF1, 0xE7, 255],
                    'R' => [0xFF, 0x4D, 0x5E, 255],
                    'y' => [0xD9, 0xA4, 0x00, 255],
                    'c' => [0x00, 0xA8, 0xA2, 255],
                    'L' => [0xFF, 0xFB, 0x8F, 255],
                    'd' => [0xA8, 0x7B, 0x00, 255],
                    'A' => [0xA0, 0xFF, 0xF9, 255],
                    'e' => [0x00, 0x70, 0x6C, 255],
                    'W' => [255, 255, 255, 255],
                    'g' => [0xB8, 0xB8, 0xB8, 255],
                    _ => [0, 0, 0, 0],
                }
            };
            px.push(rgba);
        }
    }
    (w, h, px)
}

/// Draws the logo scaled by an integer factor only so pixel edges stay sharp (brand/logo/README.md rule 2).
fn draw_logo(pm: &mut Pixmap, logo: &(u32, u32, Vec<[u8; 4]>), x: i32, y: i32, scale_int: u32) {
    let k = scale_int.max(1);
    let (lw, lh, ref src) = *logo;
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let dst = pm.pixels_mut();
    for sy in 0..lh {
        for sx in 0..lw {
            let [r, g, b, a] = src[(sy * lw + sx) as usize];
            if a == 0 {
                continue;
            }
            let c = PremultipliedColorU8::from_rgba(r, g, b, a).unwrap();
            for dy in 0..k {
                let py = y + (sy * k + dy) as i32;
                if py < 0 || py >= ph {
                    continue;
                }
                for dx in 0..k {
                    let px = x + (sx * k + dx) as i32;
                    if px >= 0 && px < pw {
                        dst[(py * pw + px) as usize] = c;
                    }
                }
            }
        }
    }
}

fn build_window_icon() -> Option<Icon> {
    let (w, h, px) = decode_logo(false);
    let mut flat = Vec::with_capacity(px.len() * 4);
    for p in px {
        flat.extend_from_slice(&p);
    }
    Icon::from_rgba(flat, w, h).ok()
}

fn format_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.2} MB", n as f64 / (1024.0 * 1024.0))
    }
}

fn push_wrapped(rows: &mut Vec<Row>, kind: RowKind, text: &str, font: &UiFont, size: f32, bold: bool, line_h: f32, max_w: f32) {
    for line in wrap_lines(text, max_w, |s| font.width(s, size, bold)) {
        rows.push(Row { kind: kind.clone(), text: line, h: line_h, bold, size });
    }
}

/// Highlight colour for a sentence, none while the models are not sure.
fn shade(p: f32) -> Option<u32> {
    match p {
        p if p >= 0.85 => Some(0xF0C05C),
        p if p >= 0.65 => Some(0xFBE3B4),
        p if p >= 0.5 => Some(0xFDEFD5),
        p if p <= 0.05 => Some(0x83CFA0),
        p if p <= 0.2 => Some(0xD0E6DE),
        _ => None,
    }
}

const LEGEND: [(u32, &str); 4] = [(0xF0C05C, "Likely AI"), (0xFDEFD5, "Weak AI signal"), (0x83CFA0, "Strongly human"), (0xD0E6DE, "Likely human")];

fn verdict_word(p: f32) -> &'static str {
    if p >= 0.5 { "Likely AI" } else if p <= 0.2 { "Likely human" } else { "Not sure" }
}

fn build_rows(view: &ResultView, font: &UiFont, max_w: f32, k: f32) -> Vec<Row> {
    let mut rows = Vec::new();
    let sz_h = 15.0 * k;
    let sz_b = 13.0 * k;
    let sz_m = 12.0 * k;
    let lh_h = 24.0 * k;
    let lh_b = 19.0 * k;
    let lh_m = 18.0 * k;
    let pad = 8.0 * k;

    match view {
        ResultView::Empty => {
            rows.push(Row {
                kind: RowKind::Muted,
                text: "Open or drop a .txt, .md, .docx, or .pdf file, then run Check or Polish.".to_owned(),
                h: lh_b,
                bold: false,
                size: sz_b,
            });
        }
        ResultView::Error(err) => {
            push_wrapped(&mut rows, RowKind::ErrorBox, err, font, sz_b, false, lh_b, max_w);
        }
        ResultView::Check { file, report, ai, details } => {
            let spacer = |h: f32| Row { kind: RowKind::Spacer, text: String::new(), h, bold: false, size: sz_m };
            let models = ai.as_ref().and_then(|a| a.as_ref().ok()).copied();
            if let Some(p) = models {
                let percent = (p * 100.0).round() as u8;
                rows.push(Row { kind: RowKind::Score(percent), text: format!("AI: {percent}/100 ({})", verdict_word(p)), h: 92.0 * k, bold: true, size: 40.0 * k });
                for (color, label) in LEGEND {
                    push_wrapped(&mut rows, RowKind::Swatch(color), label, font, sz_m, false, lh_m + 4.0 * k, max_w - 24.0 * k);
                }
                rows.push(spacer(8.0 * k));
                push_wrapped(&mut rows, RowKind::Muted, "An estimate, not proof. No colour means the models are not sure. New or humanized AI text is often missed.", font, sz_m, false, lh_m, max_w);
                if !*details {
                    return rows;
                }
                rows.push(Row { kind: RowKind::Rule, text: String::new(), h: 12.0 * k, bold: false, size: sz_m });
                push_wrapped(&mut rows, RowKind::Heading, "Old rule checker", font, sz_h, true, lh_h, max_w);
            } else if let Some(Err(e)) = ai {
                push_wrapped(&mut rows, RowKind::ErrorBox, &format!("Models unavailable, showing the rule checker only: {e}"), font, sz_m, false, lh_m, max_w);
                rows.push(spacer(8.0 * k));
            }
            let conf = if report.low_confidence {
                " (low confidence, under 25 words)"
            } else {
                ""
            };
            rows.push(Row {
                kind: RowKind::Score(report.score),
                text: format!("Score: {}/100 ({}){conf}", report.score, report.verdict),
                h: 92.0 * k,
                bold: true,
                size: 40.0 * k,
            });
            push_wrapped(&mut rows, RowKind::Muted, &format!("File: {}", file.display()), font, sz_m, false, lh_m, max_w);
            rows.push(Row { kind: RowKind::Spacer, text: String::new(), h: 6.0 * k, bold: false, size: sz_m });
            push_wrapped(&mut rows, RowKind::Disclaimer, ESTIMATE_DISCLAIMER, font, sz_m, false, lh_m, max_w);
            rows.push(Row { kind: RowKind::Rule, text: String::new(), h: 12.0 * k, bold: false, size: sz_m });

            push_wrapped(&mut rows, RowKind::Heading, "Signals", font, sz_h, true, lh_h, max_w);
            let s = &report.signals;
            let lines = [
                format!(
                    "Words: {} | Sentences: {} | Avg words/sentence: {:.1} | Length variance (CV): {:.2}",
                    report.word_count, s.sentence_count, s.avg_sentence_words, s.sentence_len_cv
                ),
                format!(
                    "AI phrases: {} ({:.1}/100w) | AI-vocab words: {} ({:.1}/100w, weight sum {:.1})",
                    s.cliche_hits, s.cliche_per_100, s.vocab_hits, s.vocab_per_100, s.vocab_weight_sum
                ),
                format!(
                    "Contractions: {} | Uncontracted pairs: {} | Formal transitions: {:.1}/100w",
                    s.contraction_count, s.uncontracted_count, s.formal_transition_per_100
                ),
                format!(
                    "Repeated 3-grams: {:.1}% | Repeated openers: {:.1}%",
                    s.repeated_trigram_ratio * 100.0,
                    s.repeated_opener_ratio * 100.0
                ),
            ];
            for line in lines {
                push_wrapped(&mut rows, RowKind::Body, &line, font, sz_b, false, lh_b, max_w);
            }

            rows.push(Row { kind: RowKind::Rule, text: String::new(), h: 12.0 * k, bold: false, size: sz_m });
            push_wrapped(
                &mut rows,
                RowKind::Heading,
                &format!("Flagged sentences ({})", report.flagged_sentences.len()),
                font,
                sz_h,
                true,
                lh_h,
                max_w,
            );
            if report.flagged_sentences.is_empty() {
                push_wrapped(&mut rows, RowKind::Muted, "No individual sentences were flagged.", font, sz_b, false, lh_b, max_w);
            } else {
                for flag in &report.flagged_sentences {
                    push_wrapped(
                        &mut rows,
                        RowKind::Body,
                        &format!("[{}] {}", flag.index, flag.text),
                        font,
                        sz_b,
                        false,
                        lh_b,
                        max_w,
                    );
                    push_wrapped(
                        &mut rows,
                        RowKind::Muted,
                        &format!("Reason: {}", flag.reasons.join("; ")),
                        font,
                        sz_m,
                        false,
                        lh_m,
                        max_w - pad,
                    );
                    rows.push(Row { kind: RowKind::Spacer, text: String::new(), h: 6.0 * k, bold: false, size: sz_m });
                }
            }
        }
        ResultView::Polish(rep) => {
            push_wrapped(&mut rows, RowKind::Heading, "Polish complete", font, 19.0 * k, true, 28.0 * k, max_w);
            push_wrapped(&mut rows, RowKind::Body, &format!("Saved to: {}", rep.output.display()), font, sz_b, true, lh_b, max_w);
            push_wrapped(&mut rows, RowKind::Muted, &format!("Original kept unchanged: {}", rep.input.display()), font, sz_m, false, lh_m, max_w);
            rows.push(Row { kind: RowKind::Spacer, text: String::new(), h: 6.0 * k, bold: false, size: sz_m });
            push_wrapped(&mut rows, RowKind::Body, &format!("Changes applied: {}", rep.changes), font, sz_b, false, lh_b, max_w);
            if let Some(stats) = rep.llm_stats {
                let mut msg = stats.summary();
                if stats.rewritten == 0 && stats.failed > 0 {
                    if let Some(ref e) = rep.llm_error {
                        msg.push_str(&format!(" ({e})"));
                    }
                    push_wrapped(&mut rows, RowKind::ErrorBox, &msg, font, sz_b, true, lh_b, max_w);
                } else {
                    push_wrapped(&mut rows, RowKind::Body, &msg, font, sz_b, false, lh_b, max_w);
                }
            }
            for line in rep.note.lines().filter(|l| !l.trim().is_empty()) {
                // Skip duplicate AI summary line already surfaced above.
                if rep.llm_stats.is_some() && (line.starts_with("AI:") || line.starts_with("AI ")) {
                    continue;
                }
                push_wrapped(&mut rows, RowKind::Muted, line, font, sz_m, false, lh_m, max_w);
            }
            rows.push(Row { kind: RowKind::Rule, text: String::new(), h: 12.0 * k, bold: false, size: sz_m });
            push_wrapped(
                &mut rows,
                RowKind::Body,
                &format!(
                    "Before: {}/100 ({})   ->   After: {}/100 ({})",
                    rep.before.score, rep.before.verdict, rep.after.score, rep.after.verdict
                ),
                font,
                sz_b,
                true,
                lh_b,
                max_w,
            );
            rows.push(Row { kind: RowKind::Spacer, text: String::new(), h: 6.0 * k, bold: false, size: sz_m });
            push_wrapped(&mut rows, RowKind::Disclaimer, ESTIMATE_DISCLAIMER, font, sz_m, false, lh_m, max_w);
        }
    }
    rows
}

fn sanitize_model_input(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect()
}

struct AppState {
    window: Option<Arc<Window>>,
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
    pixmap: Option<Pixmap>,
    font: UiFont,
    logo: (u32, u32, Vec<[u8; 4]>),
    proxy: EventLoopProxy<WorkerMsg>,
    scale: f32,

    file: Option<(PathBuf, u64)>,
    file_error: Option<String>,
    custom_out: Option<PathBuf>,
    auto_out: Option<PathBuf>,
    mode: Mode,
    style: Style,
    model_text: String,
    model_focused: bool,
    model_all_selected: bool,
    modifiers: ModifiersState,

    busy: bool,
    status: String,
    result: ResultView,

    rows: Vec<Row>,
    rows_w: i32,
    rows_dirty: bool,
    scroll_y: f32,
    content_h: f32,
    dragging_thumb: Option<(f32, f32)>,

    blocks: Vec<Block>,
    sentences: Vec<Sentence>,
    scores: Vec<f32>,
    lines: Vec<Line>,
    lines_w: i32,
    page_scroll: f32,
    page_max: f32,
    selected: Option<usize>,
    hover_file: bool,
    drops: DropTracker,
    cursor_pos: (f32, f32),
    hits: HitTargets,
}

impl AppState {
    fn new(proxy: EventLoopProxy<WorkerMsg>) -> Self {
        Self {
            window: None,
            surface: None,
            pixmap: None,
            font: UiFont::load(),
            logo: decode_logo(false),
            proxy,
            scale: 1.0,
            file: None,
            file_error: None,
            custom_out: None,
            auto_out: None,
            mode: Mode::Offline,
            style: Style::General,
            model_text: String::new(),
            model_focused: false,
            model_all_selected: false,
            modifiers: ModifiersState::empty(),
            busy: false,
            status: "Ready".to_owned(),
            result: ResultView::Empty,
            rows: Vec::new(),
            rows_w: -1,
            rows_dirty: true,
            scroll_y: 0.0,
            content_h: 0.0,
            dragging_thumb: None,
            blocks: Vec::new(),
            sentences: Vec::new(),
            scores: Vec::new(),
            lines: Vec::new(),
            lines_w: -1,
            page_scroll: 0.0,
            page_max: 0.0,
            selected: None,
            hover_file: false,
            drops: DropTracker::default(),
            cursor_pos: (0.0, 0.0),
            hits: HitTargets::default(),
        }
    }

    fn request_redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn owner_hwnd(&self) -> isize {
        #[cfg(windows)]
        if let Some(w) = &self.window {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = w.window_handle() {
                if let RawWindowHandle::Win32(win) = h.as_raw() {
                    return win.hwnd.get() as isize;
                }
            }
        }
        0
    }

    fn refresh_auto_out(&mut self) {
        self.auto_out = self
            .file
            .as_ref()
            .and_then(|(p, _)| next_free_polished_path(p).ok());
    }

    fn load_file(&mut self, path: PathBuf) {
        if self.busy {
            self.status = "Busy, wait for the current job to finish.".to_owned();
            self.request_redraw();
            return;
        }
        match check_gui_input(&path) {
            Ok(size) => {
                self.file = Some((path, size));
                self.file_error = None;
                self.custom_out = None;
                self.refresh_auto_out();
                self.status = "File loaded".to_owned();
                self.result = ResultView::Empty;
                self.scroll_y = 0.0;
                self.rows_dirty = true;
                self.clear_page();
                self.busy = true;
                self.status = "Opening...".to_owned();
                let proxy = self.proxy.clone();
                if let Some((path, _)) = self.file.clone() {
                    thread::spawn(move || {
                        let result = panic::catch_unwind(AssertUnwindSafe(|| view::load_blocks(&path)))
                            .unwrap_or_else(|_| Err("Unexpected error while reading this file.".to_owned()));
                        let _ = proxy.send_event(WorkerMsg::Loaded { file: path, result });
                    });
                }
            }
            Err(err) => {
                self.file_error = Some(err.clone());
                self.status = "File rejected".to_owned();
                self.result = ResultView::Error(err);
                self.scroll_y = 0.0;
                self.rows_dirty = true;
            }
        }
        self.request_redraw();
    }

    fn clear_page(&mut self) {
        self.blocks.clear();
        self.sentences.clear();
        self.scores.clear();
        self.lines.clear();
        self.lines_w = -1;
        self.page_scroll = 0.0;
        self.selected = None;
    }

    fn start_check(&mut self) {
        if self.busy {
            return;
        }
        let Some((path, _)) = self.file.clone() else {
            self.result = ResultView::Error("Choose or drop a file first.".to_owned());
            self.rows_dirty = true;
            self.request_redraw();
            return;
        };
        self.busy = true;
        self.model_focused = false;
        self.status = "Checking, the first time loads the models and takes a while...".to_owned();
        let proxy = self.proxy.clone();
        let chunks = view::chunks(&self.blocks, &self.sentences);
        let doc = self.blocks.iter().map(Block::text).collect::<Vec<_>>().join("\n\n");
        // Run off the UI thread so large PDF/DOCX reads never freeze the window,
        // and catch panics so malformed PDFs surface an error instead of sticking busy.
        thread::spawn(move || {
            let result = panic::catch_unwind(AssertUnwindSafe(|| {
                let text = read_any(&path)?;
                Ok::<_, String>(check_text(&text))
            }))
            .unwrap_or_else(|_| Err("Unexpected error while reading this file.".to_owned()));
            let detection = result.is_ok().then(|| detector::detect(&doc, &chunks));
            let _ = proxy.send_event(WorkerMsg::Checked { file: path, result, detection });
        });
        self.request_redraw();
    }

    fn start_polish(&mut self) {
        if self.busy {
            return;
        }
        let Some((input, _)) = self.file.clone() else {
            self.result = ResultView::Error("Choose or drop a file first.".to_owned());
            self.rows_dirty = true;
            self.request_redraw();
            return;
        };
        let target_out = match &self.custom_out {
            Some(p) => match resolve_output_path(&input, Some(p)) {
                Ok(ok) => ok,
                Err(e) => {
                    self.result = ResultView::Error(e);
                    self.status = "Invalid output path".to_owned();
                    self.rows_dirty = true;
                    self.request_redraw();
                    return;
                }
            },
            None => match next_free_polished_path(&input) {
                Ok(p) => p,
                Err(e) => {
                    self.result = ResultView::Error(e);
                    self.status = "Output path error".to_owned();
                    self.rows_dirty = true;
                    self.request_redraw();
                    return;
                }
            },
        };
        let ai = self.mode.backend().map(|backend| {
            let trimmed = self.model_text.trim();
            AiOpts {
                backend,
                model: (!trimmed.is_empty()).then(|| trimmed.to_owned()),
                style: self.style,
            }
        });
        self.busy = true;
        self.model_focused = false;
        self.status = match self.mode {
            Mode::Offline => "Polishing...".to_owned(),
            Mode::Local => "Polishing with local Ollama...".to_owned(),
            Mode::Cloud => "Polishing with Claude (text leaves this PC)...".to_owned(),
        };
        let proxy = self.proxy.clone();
        // Llm::new runs inside the worker thread because `ollama list` can block up to 30 s.
        thread::spawn(move || {
            let result = panic::catch_unwind(AssertUnwindSafe(|| {
                polish_with_report(&input, Some(&target_out), ai)
            }))
            .unwrap_or_else(|_| Err("Unexpected error while polishing this file.".to_owned()));
            let _ = proxy.send_event(WorkerMsg::Polished { result });
        });
        self.request_redraw();
    }

    fn open_picker(&mut self) {
        if self.busy {
            return;
        }
        if let Some(path) = open_file_dialog(self.owner_hwnd()) {
            self.load_file(PathBuf::from(path));
        }
    }

    fn save_as_picker(&mut self) {
        if self.busy {
            return;
        }
        let Some((input, _)) = self.file.clone() else {
            return;
        };
        let suggested = self
            .custom_out
            .clone()
            .or_else(|| self.auto_out.clone())
            .unwrap_or_else(|| PathBuf::from("polished.txt"));
        if let Some(picked) = save_file_dialog(self.owner_hwnd(), &input, &suggested) {
            let p = PathBuf::from(picked);
            match resolve_output_path(&input, Some(&p)) {
                Ok(ok) => {
                    self.custom_out = Some(ok);
                    self.status = "Custom output path set".to_owned();
                }
                Err(e) => {
                    self.file_error = Some(e.clone());
                    self.result = ResultView::Error(e);
                    self.status = "Refused to overwrite input".to_owned();
                    self.rows_dirty = true;
                }
            }
            self.request_redraw();
        }
    }

    fn handle_click(&mut self, px: f32, py: f32) {
        if self.hits.open_btn.contains(px, py) {
            self.model_focused = false;
            self.open_picker();
            return;
        }
        if !self.busy && self.file.is_some() && self.hits.clear_btn.contains(px, py) {
            self.file = None;
            self.clear_page();
            self.file_error = None;
            self.custom_out = None;
            self.auto_out = None;
            self.result = ResultView::Empty;
            self.status = "Ready".to_owned();
            self.scroll_y = 0.0;
            self.rows_dirty = true;
            self.model_focused = false;
            self.request_redraw();
            return;
        }
        if self.hits.details_btn.contains(px, py) {
            if let ResultView::Check { details, .. } = &mut self.result {
                *details = !*details;
                self.scroll_y = 0.0;
                self.rows_dirty = true;
                self.request_redraw();
            }
            return;
        }
        if let Some(&(_, i)) = self.hits.sentence_boxes.iter().find(|(r, _)| r.contains(px, py)) {
            if !self.scores.is_empty() {
                self.selected = Some(i);
                self.scroll_y = 0.0;
                self.rows_dirty = true;
                self.request_redraw();
            }
            return;
        }
        if self.hits.check_btn.contains(px, py) {
            self.start_check();
            return;
        }
        if self.hits.polish_btn.contains(px, py) {
            self.start_polish();
            return;
        }
        if !self.busy {
            for (mode, rect) in self.hits.mode_btns {
                if rect.contains(px, py) {
                    self.mode = mode;
                    if mode == Mode::Offline {
                        self.model_focused = false;
                    }
                    self.request_redraw();
                    return;
                }
            }
            if self.mode != Mode::Offline && self.hits.model_box.contains(px, py) {
                self.model_focused = true;
                self.model_all_selected = false;
                self.request_redraw();
                return;
            }
            if self.mode != Mode::Offline {
                for (st, rect) in self.hits.style_btns.clone() {
                    if rect.contains(px, py) {
                        self.style = st;
                        self.model_focused = false;
                        self.request_redraw();
                        return;
                    }
                }
            }
            if self.file.is_some() && self.hits.save_as_btn.contains(px, py) {
                self.model_focused = false;
                self.save_as_picker();
                return;
            }
            if self.custom_out.is_some() && self.hits.reset_out_btn.contains(px, py) {
                self.custom_out = None;
                self.refresh_auto_out();
                self.model_focused = false;
                self.request_redraw();
                return;
            }
        }
        if self.hits.scroll_thumb.h > 0.0 && self.hits.scroll_thumb.contains(px, py) {
            self.dragging_thumb = Some((py, self.scroll_y));
            self.model_focused = false;
            return;
        }
        if self.hits.scroll_track.w > 0.0 && self.hits.scroll_track.contains(px, py) {
            let max_s = (self.content_h - self.hits.results_box.h + 24.0 * self.scale).max(0.0);
            let frac = ((py - self.hits.scroll_track.y) / self.hits.scroll_track.h.max(1.0)).clamp(0.0, 1.0);
            self.scroll_y = max_s * frac;
            self.model_focused = false;
            self.request_redraw();
            return;
        }
        self.model_focused = false;
        self.request_redraw();
    }

    fn handle_key(&mut self, key: Key, text: Option<&str>) {
        if !self.model_focused || self.busy || self.mode == Mode::Offline {
            return;
        }
        let ctrl = self.modifiers.control_key();
        match key {
            Key::Named(NamedKey::Escape) | Key::Named(NamedKey::Enter) => {
                self.model_focused = false;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.model_all_selected {
                    self.model_text.clear();
                    self.model_all_selected = false;
                } else {
                    self.model_text.pop();
                }
            }
            Key::Named(NamedKey::Delete) => {
                if self.model_all_selected {
                    self.model_text.clear();
                    self.model_all_selected = false;
                }
            }
            Key::Character(ref c) if ctrl && c.eq_ignore_ascii_case("a") => {
                self.model_all_selected = !self.model_text.is_empty();
            }
            Key::Character(ref c) if ctrl && c.eq_ignore_ascii_case("v") => {
                if let Some(clip) = read_clipboard_text() {
                    let clean = sanitize_model_input(&clip);
                    if self.model_all_selected {
                        self.model_text = clean;
                        self.model_all_selected = false;
                    } else {
                        self.model_text.push_str(&clean);
                    }
                }
            }
            _ => {
                if !ctrl {
                    if let Some(t) = text {
                        let clean = sanitize_model_input(t);
                        if !clean.is_empty() {
                            if self.model_all_selected {
                                self.model_text = clean;
                                self.model_all_selected = false;
                            } else {
                                self.model_text.push_str(&clean);
                            }
                        }
                    }
                }
            }
        }
        self.request_redraw();
    }

    fn update_cursor(&self) {
        let Some(w) = &self.window else { return };
        let (px, py) = self.cursor_pos;
        let icon = if self.mode != Mode::Offline && !self.busy && self.hits.model_box.contains(px, py) {
            CursorIcon::Text
        } else if !self.busy
            && (self.hits.open_btn.contains(px, py)
                || (self.file.is_some() && self.hits.clear_btn.contains(px, py))
                || (self.file.is_some() && self.hits.check_btn.contains(px, py))
                || (self.file.is_some() && self.hits.polish_btn.contains(px, py))
                || (self.file.is_some() && self.hits.save_as_btn.contains(px, py))
                || (self.custom_out.is_some() && self.hits.reset_out_btn.contains(px, py))
                || self.hits.mode_btns.iter().any(|(_, r)| r.contains(px, py))
                || (self.mode != Mode::Offline && self.hits.style_btns.iter().any(|(_, r)| r.contains(px, py))))
        {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        };
        w.set_cursor(icon);
    }

    fn render(&mut self) {
        let Some(window) = self.window.clone() else { return };
        let size = window.inner_size();
        let (w, h) = (size.width, size.height);
        if w == 0 || h == 0 {
            return;
        }
        self.scale = window.scale_factor() as f32;
        let k = self.scale;

        if self.pixmap.as_ref().is_none_or(|p| p.width() != w || p.height() != h) {
            self.pixmap = Pixmap::new(w, h);
        }
        let Some(pm) = self.pixmap.as_mut() else { return };
        pm.fill(tiny_skia::Color::WHITE);

        let wf = w as f32;
        let hf = h as f32;
        let pad = 20.0 * k;
        let inner_w = (wf - pad * 2.0).max(120.0);
        let mut y = 14.0 * k;
        self.hits = HitTargets::default();
        let cur = self.cursor_pos;

        // 1. Header with integer-scaled B&W logo from brand/logo/apps/polish/polish32.txt.
        let logo_k = if k >= 1.75 { 2 } else { 1 };
        let inset = 4.0 * k;
        let logo_px = (32 * logo_k) as f32 + inset * 2.0;
        // Brand rule: the colour logo only goes on black, so it gets its own tile.
        round_rect(pm, Rect::new(pad, y, logo_px, logo_px), 8.0 * k, BLACK, None);
        draw_logo(pm, &self.logo, (pad + inset).round() as i32, (y + inset).round() as i32, logo_k);
        let title_x = pad + logo_px + 12.0 * k;
        let header_cy = y + logo_px * 0.5;
        let tw = self.font.text(pm, "Azaro Polish", title_x, header_cy, 19.0 * k, TEXT, true);
        let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
        self.font.text(pm, &ver, title_x + tw + 10.0 * k, header_cy + 1.0 * k, 12.0 * k, MUTED, false);
        let tag = "Offline text polisher and checker";
        let tag_w = self.font.width(tag, 12.0 * k, false);
        if wf > title_x + tw + tag_w + 80.0 * k {
            self.font.text(pm, tag, wf - pad - tag_w, header_cy, 12.0 * k, MUTED, false);
        }
        y += logo_px + 12.0 * k;
        fill(pm, Rect::new(0.0, y, wf, 1.0 * k), BORDER);
        y += 14.0 * k;

        if self.file.is_none() {
            let error = self.file_error.as_deref().or(match &self.result {
                ResultView::Error(e) => Some(e.as_str()),
                _ => None,
            });
            if let Some(err) = error {
                let er = Rect::new(pad, y, inner_w, 30.0 * k);
                round_rect(pm, er, 6.0 * k, SURFACE, Some((BORDER_STRONG, 1.0 * k)));
                let fit = self.font.fit(err, 12.0 * k, false, inner_w - 20.0 * k);
                self.font.text(pm, &fit, er.x + 10.0 * k, er.y + er.h * 0.5, 12.0 * k, TEXT, false);
                y += er.h + 12.0 * k;
            }
            let dz = Rect::new(pad, y, inner_w, (hf - y - pad).max(160.0 * k));
            let over = self.hover_file && !self.busy;
            if over {
                round_rect(pm, dz, 12.0 * k, SURFACE, None);
            }
            dashed_rect(pm, dz, 12.0 * k, if over { BORDER_STRONG } else { BORDER }, 1.5 * k, k);
            let mid = dz.y + dz.h * 0.5;
            let title = if over { "Release to load this file" } else { "Drop a file here" };
            for (text, dy, size, color, bold) in [
                (title, -52.0, 22.0, TEXT, true),
                (".txt, .md, .docx or .pdf, up to 50 MB", -20.0, 13.0, MUTED, false),
                ("Original files are never overwritten", 72.0, 12.0, MUTED, false),
            ] {
                let tw = self.font.width(text, size * k, bold);
                self.font.text(pm, text, dz.x + (dz.w - tw) * 0.5, mid + dy * k, size * k, color, bold);
            }
            let open_r = Rect::new(dz.x + (dz.w - 140.0 * k) * 0.5, mid + 8.0 * k, 140.0 * k, 40.0 * k);
            draw_button(pm, &self.font, open_r, "Open file", true, self.busy, k, cur);
            self.hits.drop_zone = dz;
            self.hits.open_btn = open_r;
            self.present(w, h);
            return;
        }

        // 2. Drop zone card.
        let dz_h = 50.0 * k;
        let dz = Rect::new(pad, y, inner_w, dz_h);
        self.hits.drop_zone = dz;
        let (dz_bg, dz_border, dz_bw) = if self.hover_file && !self.busy {
            (SURFACE, BORDER_STRONG, 2.0 * k)
        } else {
            (WHITE, BORDER, 1.0 * k)
        };
        round_rect(pm, dz, 6.0 * k, dz_bg, Some((dz_border, dz_bw)));

        let btn_h = 32.0 * k;
        if let Some((ref path, bytes)) = self.file {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let clear_w = 64.0 * k;
            let open_w = 82.0 * k;
            let right_gap = 8.0 * k;
            let clear_r = Rect::new(dz.x + dz.w - 14.0 * k - clear_w, dz.y + (dz.h - btn_h) * 0.5, clear_w, btn_h);
            let open_r = Rect::new(clear_r.x - right_gap - open_w, clear_r.y, open_w, btn_h);
            let text_max = (open_r.x - dz.x - 28.0 * k).max(60.0);
            let fit_name = self.font.fit(&name, 14.0 * k, true, text_max);
            self.font.text(pm, &fit_name, dz.x + 16.0 * k, dz.y + 17.0 * k, 14.0 * k, TEXT, true);
            let meta = format!("{}  ({})", path.display(), format_bytes(bytes));
            let fit_meta = self.font.fit(&meta, 12.0 * k, false, text_max);
            self.font.text(pm, &fit_meta, dz.x + 16.0 * k, dz.y + 36.0 * k, 12.0 * k, MUTED, false);
            draw_button(pm, &self.font, open_r, "Change", false, self.busy, k, cur);
            draw_button(pm, &self.font, clear_r, "Clear", false, self.busy, k, cur);
            self.hits.open_btn = open_r;
            self.hits.clear_btn = clear_r;
        }
        y += dz_h + 14.0 * k;

        if let Some(ref err) = self.file_error {
            let fit = self.font.fit(err, 12.0 * k, false, inner_w - 20.0 * k);
            let er = Rect::new(pad, y, inner_w, 28.0 * k);
            round_rect(pm, er, 4.0 * k, SURFACE, Some((BORDER_STRONG, 1.0 * k)));
            self.font.text(pm, &fit, er.x + 10.0 * k, er.y + er.h * 0.5, 12.0 * k, TEXT, false);
            y += er.h + 10.0 * k;
        }

        // 3. Controls row: Check, Polish, and Mode segmented selector.
        let can_run = self.file.is_some() && !self.busy;
        let check_r = Rect::new(pad, y, 88.0 * k, btn_h);
        let polish_r = Rect::new(check_r.x + check_r.w + 8.0 * k, y, 88.0 * k, btn_h);
        draw_button(pm, &self.font, check_r, "Check", true, !can_run, k, cur);
        draw_button(pm, &self.font, polish_r, "Polish", true, !can_run, k, cur);
        self.hits.check_btn = check_r;
        self.hits.polish_btn = polish_r;

        let modes = [
            (Mode::Offline, "Offline"),
            (Mode::Local, "Local (Ollama)"),
            (Mode::Cloud, "Cloud (Claude)"),
        ];
        let mw = [72.0 * k, 108.0 * k, 108.0 * k];
        let total_mw: f32 = mw.iter().sum();
        let mut mx = if wf - pad - total_mw > polish_r.x + polish_r.w + 16.0 * k {
            wf - pad - total_mw
        } else {
            polish_r.x + polish_r.w + 16.0 * k
        };
        for (i, (m, label)) in modes.iter().enumerate() {
            let r = Rect::new(mx, y, mw[i], btn_h);
            let active = self.mode == *m;
            let bg = if active { BLACK } else { WHITE };
            let fg = if active { WHITE } else if self.busy { MUTED } else { TEXT };
            fill(pm, r, bg);
            stroke_rect(pm, r, if active { BLACK } else { BORDER }, 1.0 * k);
            let lw = self.font.width(label, 12.0 * k, active);
            self.font.text(pm, label, r.x + (r.w - lw) * 0.5, r.y + r.h * 0.5, 12.0 * k, fg, active);
            self.hits.mode_btns[i] = (*m, r);
            mx += mw[i] - 1.0 * k;
        }
        y += btn_h + 14.0 * k;

        // Optional AI settings row (shown only when Local or Cloud is selected).
        if self.mode != Mode::Offline {
            let row_h = 30.0 * k;
            self.font.text(pm, "Model:", pad, y + row_h * 0.5, 12.0 * k, MUTED, false);
            let mbox_x = pad + 48.0 * k;
            let mbox_w = (190.0 * k).min(inner_w * 0.42);
            let mbox = Rect::new(mbox_x, y, mbox_w, row_h);
            let mb_border = if self.model_focused { (BORDER_STRONG, 1.5 * k) } else { (BORDER, 1.0 * k) };
            round_rect(pm, mbox, 4.0 * k, WHITE, Some(mb_border));
            if self.model_text.is_empty() {
                let ph = if self.mode == Mode::Local { "Auto (first installed)" } else { "haiku (default)" };
                let fit = self.font.fit(ph, 12.0 * k, false, mbox.w - 14.0 * k);
                self.font.text(pm, &fit, mbox.x + 8.0 * k, mbox.y + mbox.h * 0.5, 12.0 * k, MUTED, false);
            } else {
                let shown = self.font.fit(&self.model_text, 12.0 * k, false, mbox.w - 16.0 * k);
                if self.model_all_selected {
                    let sw = self.font.width(&shown, 12.0 * k, false);
                    fill(pm, Rect::new(mbox.x + 7.0 * k, mbox.y + 6.0 * k, sw + 2.0 * k, mbox.h - 12.0 * k), ACTIVE_BG);
                }
                let tw = self.font.text(pm, &shown, mbox.x + 8.0 * k, mbox.y + mbox.h * 0.5, 12.0 * k, TEXT, false);
                if self.model_focused && !self.model_all_selected {
                    fill(pm, Rect::new(mbox.x + 9.0 * k + tw, mbox.y + 6.0 * k, 1.5 * k, mbox.h - 12.0 * k), BLACK);
                }
            }
            if self.model_focused && self.model_text.is_empty() {
                fill(pm, Rect::new(mbox.x + 8.0 * k, mbox.y + 6.0 * k, 1.5 * k, mbox.h - 12.0 * k), BLACK);
            }
            self.hits.model_box = mbox;

            let mut sx = mbox.x + mbox.w + 16.0 * k;
            self.font.text(pm, "Style:", sx, y + row_h * 0.5, 12.0 * k, MUTED, false);
            sx += 40.0 * k;
            for st in STYLES {
                let label = style_label(st);
                let sw = self.font.width(label, 12.0 * k, self.style == st) + 16.0 * k;
                let sr = Rect::new(sx, y, sw, row_h);
                if sr.x + sr.w <= wf - pad + 1.0 {
                    let active = self.style == st;
                    round_rect(
                        pm,
                        sr,
                        4.0 * k,
                        if active { BLACK } else { WHITE },
                        Some((if active { BLACK } else { BORDER }, 1.0 * k)),
                    );
                    let lw = self.font.width(label, 12.0 * k, active);
                    self.font.text(
                        pm,
                        label,
                        sr.x + (sr.w - lw) * 0.5,
                        sr.y + sr.h * 0.5,
                        12.0 * k,
                        if active { WHITE } else { TEXT },
                        active,
                    );
                    self.hits.style_btns.push((st, sr));
                }
                sx += sw + 6.0 * k;
            }
            y += row_h + 8.0 * k;

            if self.mode == Mode::Cloud {
                let note_r = Rect::new(pad, y, inner_w, 26.0 * k);
                round_rect(pm, note_r, 4.0 * k, SURFACE, Some((BORDER_STRONG, 1.0 * k)));
                let note = "Cloud mode: your text leaves this PC and is sent to Claude. Switch to Local or Offline to stay private.";
                let fit = self.font.fit(note, 12.0 * k, false, note_r.w - 20.0 * k);
                self.font.text(pm, &fit, note_r.x + 10.0 * k, note_r.y + note_r.h * 0.5, 12.0 * k, TEXT, false);
                y += note_r.h + 8.0 * k;
            }
        }

        // Output path row + Save As button.
        let out_h = 26.0 * k;
        let reset_w = if self.custom_out.is_some() { 54.0 * k } else { 0.0 };
        let save_w = 72.0 * k;
        let save_r = Rect::new(wf - pad - save_w, y, save_w, out_h);
        let reset_r = Rect::new(save_r.x - 6.0 * k - reset_w, y, reset_w, out_h);
        let out_label = match self.custom_out.as_ref().or(self.auto_out.as_ref()) {
            Some(p) => format!("Output: {}", p.display()),
            None => "Output: name.polished.ext (never overwrites input)".to_owned(),
        };
        let out_max = ((if self.custom_out.is_some() { reset_r.x } else { save_r.x }) - pad - 10.0 * k).max(60.0);
        let fit_out = self.font.fit(&out_label, 12.0 * k, false, out_max);
        self.font.text(pm, &fit_out, pad, y + out_h * 0.5, 12.0 * k, MUTED, false);
        draw_button(pm, &self.font, save_r, "Save As", false, self.file.is_none() || self.busy, k, cur);
        self.hits.save_as_btn = save_r;
        if self.custom_out.is_some() {
            draw_button(pm, &self.font, reset_r, "Reset", false, self.busy, k, cur);
            self.hits.reset_out_btn = reset_r;
        }
        y += out_h + 14.0 * k;

        // 4. Status strip.
        let status_h = 22.0 * k;
        let st_txt = if self.busy { format!("Status: {}", self.status) } else { self.status.clone() };
        self.font.text(pm, &st_txt, pad, y + status_h * 0.5, 12.0 * k, if self.busy { TEXT } else { MUTED }, self.busy);
        y += status_h + 6.0 * k;

        let area_h = (hf - y - pad).max(80.0 * k);
        let panel_w = if matches!(self.result, ResultView::Empty) { 0.0 } else { (320.0 * k).min(inner_w * 0.45) };
        let gap = if panel_w > 0.0 { 12.0 * k } else { 0.0 };
        if !self.blocks.is_empty() {
            self.draw_page(Rect::new(pad, y, inner_w - panel_w - gap, area_h), k);
        }
        let Some(pm) = self.pixmap.as_mut() else { return };

        if !matches!(self.result, ResultView::Empty) {
            // 5. Scrollable results card (draws only visible rows).
            let details = matches!(&self.result, ResultView::Check { ai: Some(Ok(_)), .. });
            let box_h = if details { (area_h - btn_h - 8.0 * k).max(80.0 * k) } else { area_h };
            if details {
                let open = matches!(&self.result, ResultView::Check { details: true, .. });
                let r = Rect::new(wf - pad - panel_w, y + box_h + 8.0 * k, panel_w, btn_h);
                draw_button(pm, &self.font, r, if open { "Hide details" } else { "Details" }, false, false, k, cur);
                self.hits.details_btn = r;
            }
            let rb = if self.blocks.is_empty() {
                Rect::new(pad, y, inner_w, box_h)
            } else {
                Rect::new(wf - pad - panel_w, y, panel_w, box_h)
            };
            self.hits.results_box = rb;
            round_rect(pm, rb, 6.0 * k, WHITE, Some((BORDER, 1.0 * k)));

            let sb_w = 10.0 * k;
            let text_x = rb.x + 16.0 * k;
            let text_w = (rb.w - 32.0 * k - sb_w).max(60.0);
            let text_w_i = text_w.round() as i32;
            if self.rows_dirty || self.rows_w != text_w_i {
                self.rows = build_rows(&self.result, &self.font, text_w, k);
                if let Some(p) = self.selected.and_then(|i| self.scores.get(i)) {
                    let text = format!("Selected sentence: {:.0}% AI ({})", p * 100.0, verdict_word(*p));
                    self.rows.insert(0, Row { kind: RowKind::Body, text, h: 30.0 * k, bold: true, size: 13.0 * k });
                }
                self.content_h = self.rows.iter().map(|r| r.h).sum();
                self.rows_w = text_w_i;
                self.rows_dirty = false;
            }

            let inner_h = (rb.h - 24.0 * k).max(1.0);
            let max_scroll = (self.content_h - inner_h).max(0.0);
            self.scroll_y = self.scroll_y.clamp(0.0, max_scroll);

            // Clip rendering to the results card interior by skipping rows outside [view_top, view_bot].
            let view_top = rb.y + 12.0 * k;
            let view_bot = rb.y + rb.h - 12.0 * k;
            let mut cy = view_top - self.scroll_y;
            for (idx, row) in self.rows.iter().enumerate() {
                let row_bot = cy + row.h;
                if row_bot >= view_top && cy <= view_bot {
                    let mid = cy + row.h * 0.5;
                    match row.kind {
                        RowKind::Score(score) => {
                            let num = score.to_string();
                            let nw = self.font.text(pm, &num, text_x, cy + 28.0 * k, row.size, TEXT, true);
                            self.font.text(pm, "/100", text_x + nw + 6.0 * k, cy + 36.0 * k, 14.0 * k, MUTED, false);
                            let verdict = row.text.split_once('(').map_or("", |(_, v)| v).replacen(')', "", 1);
                            let fit = self.font.fit(&verdict, 14.0 * k, true, (text_w - nw - 70.0 * k).max(40.0));
                            self.font.text(pm, &fit, text_x + nw + 56.0 * k, cy + 36.0 * k, 14.0 * k, TEXT, true);
                            let bar = Rect::new(text_x, cy + 64.0 * k, text_w, 10.0 * k);
                            round_rect(pm, bar, 5.0 * k, ACTIVE_BG, None);
                            let filled = bar.w * f32::from(score.min(100)) / 100.0;
                            round_rect(pm, Rect::new(bar.x, bar.y, filled, bar.h), 5.0 * k, BLACK, None);
                        }
                        RowKind::Heading => {
                            self.font.text(pm, &row.text, text_x, mid, row.size, TEXT, true);
                        }
                        RowKind::Body => {
                            self.font.text(pm, &row.text, text_x, mid, row.size, TEXT, row.bold);
                        }
                        RowKind::Muted => {
                            self.font.text(pm, &row.text, text_x, mid, row.size, MUTED, false);
                        }
                        RowKind::Disclaimer => {
                            let br = Rect::new(text_x - 2.0 * k, cy, text_w + 4.0 * k, row.h);
                            fill(pm, br, SURFACE);
                            fill(pm, Rect::new(text_x - 2.0 * k, cy, 2.5 * k, row.h), BLACK);
                            self.font.text(pm, &row.text, text_x + 8.0 * k, mid, row.size, TEXT, false);
                        }
                        RowKind::ErrorBox => {
                            let prev_err = idx > 0 && matches!(self.rows[idx - 1].kind, RowKind::ErrorBox);
                            let next_err = idx + 1 < self.rows.len() && matches!(self.rows[idx + 1].kind, RowKind::ErrorBox);
                            let br = Rect::new(text_x - 2.0 * k, cy, text_w + 4.0 * k, row.h);
                            fill(pm, br, SURFACE);
                            fill(pm, Rect::new(br.x, br.y, 1.0 * k, br.h), BORDER_STRONG);
                            fill(pm, Rect::new(br.x + br.w - 1.0 * k, br.y, 1.0 * k, br.h), BORDER_STRONG);
                            if !prev_err {
                                fill(pm, Rect::new(br.x, br.y, br.w, 1.0 * k), BORDER_STRONG);
                            }
                            if !next_err {
                                fill(pm, Rect::new(br.x, br.y + br.h - 1.0 * k, br.w, 1.0 * k), BORDER_STRONG);
                            }
                            self.font.text(pm, &row.text, text_x + 8.0 * k, mid, row.size, TEXT, row.bold);
                        }
                        RowKind::Rule => {
                            fill(pm, Rect::new(text_x, mid, text_w, 1.0 * k), BORDER);
                        }
                        RowKind::Spacer => {}
                    RowKind::Swatch(color) => {
                        round_rect(pm, Rect::new(text_x, mid - 7.0 * k, 14.0 * k, 14.0 * k), 3.0 * k, color, None);
                        self.font.text(pm, &row.text, text_x + 22.0 * k, mid, row.size, TEXT, false);
                    }
                    }
                }
                cy = row_bot;
                if cy > view_bot {
                    break;
                }
            }

            // Scrollbar when content overflows.
            if max_scroll > 0.5 {
                let track = Rect::new(rb.x + rb.w - sb_w - 4.0 * k, rb.y + 8.0 * k, 6.0 * k, rb.h - 16.0 * k);
                fill(pm, track, SURFACE);
                let frac = (inner_h / self.content_h.max(1.0)).clamp(0.08, 1.0);
                let th = (track.h * frac).max(20.0 * k);
                let ty = track.y + (track.h - th) * (self.scroll_y / max_scroll);
                let thumb = Rect::new(track.x, ty, track.w, th);
                round_rect(pm, thumb, 3.0 * k, MUTED, None);
                self.hits.scroll_track = track;
                self.hits.scroll_thumb = thumb;
            }

            // Clean top/bottom masks so partially clipped rows never bleed past the card border.
            fill(pm, Rect::new(rb.x + 1.0 * k, rb.y + 1.0 * k, rb.w - 2.0 * k, 11.0 * k), WHITE);
            fill(pm, Rect::new(rb.x + 1.0 * k, rb.y + rb.h - 12.0 * k, rb.w - 2.0 * k, 11.0 * k), WHITE);
            round_rect_border_only(pm, rb, 6.0 * k, BORDER, 1.0 * k);
        }

        self.present(w, h);
    }

    /// The document as a white page, with a highlight behind every scored sentence. Only whole lines are drawn.
    fn draw_page(&mut self, area: Rect, k: f32) {
        let Some(pm) = self.pixmap.as_mut() else { return };
        fill(pm, area, SURFACE);
        let sheet_w = (area.w - 24.0 * k).min(760.0 * k);
        let sheet = Rect::new(area.x + (area.w - sheet_w) * 0.5, area.y + 10.0 * k, sheet_w, area.h - 10.0 * k);
        round_rect(pm, sheet, 4.0 * k, WHITE, Some((BORDER, 1.0 * k)));
        let margin = 36.0 * k;
        let text_w = (sheet.w - margin * 2.0).max(60.0);
        if self.lines_w != text_w.round() as i32 {
            let font = &self.font;
            self.lines = view::layout(&self.blocks, &self.sentences, text_w, k, |t, size, bold, italic| {
                font.run_face(u8::from(bold) + 2 * u8::from(italic), None, t, 0.0, 0.0, size, 0)
            });
            self.lines_w = text_w.round() as i32;
        }
        let view_h = sheet.h - 40.0 * k;
        let content = self.lines.last().map_or(0.0, |l| l.y + l.h);
        self.page_max = (content - view_h).max(0.0);
        self.page_scroll = self.page_scroll.clamp(0.0, self.page_max);
        let top = sheet.y + 24.0 * k;
        self.hits.page = area;
        for line in &self.lines {
            let ly = top + line.y - self.page_scroll;
            if ly < sheet.y + 4.0 * k || ly + line.h > sheet.y + sheet.h - 4.0 * k {
                continue;
            }
            for piece in &line.pieces {
                let r = Rect::new(sheet.x + margin + piece.x, ly, piece.w, line.h);
                if let Some(i) = piece.sentence {
                    if let Some(color) = self.scores.get(i).and_then(|&p| shade(p)) {
                        fill(pm, Rect::new(r.x, r.y + 1.0 * k, r.w + 0.5, r.h - 2.0 * k), color);
                    }
                    if self.selected == Some(i) {
                        fill(pm, Rect::new(r.x, r.y + r.h - 2.0 * k, r.w, 2.0 * k), BLACK);
                    }
                    self.hits.sentence_boxes.push((r, i));
                }
                let face = u8::from(piece.bold) + 2 * u8::from(piece.italic);
                self.font.run_face(face, Some(pm), &piece.text, r.x, ly + line.h * 0.5 + line.size * 0.35, line.size, TEXT);
            }
        }
        if self.page_max > 0.5 {
            let track_h = sheet.h - 12.0 * k;
            let th = (track_h * view_h / content).max(24.0 * k);
            let ty = sheet.y + 6.0 * k + (track_h - th) * self.page_scroll / self.page_max;
            round_rect(pm, Rect::new(sheet.x + sheet.w - 9.0 * k, ty, 5.0 * k, th), 2.5 * k, BORDER, None);
        }
    }

    fn present(&mut self, w: u32, h: u32) {
        let (Some(pm), Some(surface)) = (self.pixmap.as_ref(), self.surface.as_mut()) else { return };
        let (Some(nw), Some(nh)) = (std::num::NonZeroU32::new(w), std::num::NonZeroU32::new(h)) else { return };
        let _ = surface.resize(nw, nh);
        if let Ok(mut buf) = surface.buffer_mut() {
            for (dst, p) in buf.iter_mut().zip(pm.pixels()) {
                *dst = ((p.red() as u32) << 16) | ((p.green() as u32) << 8) | (p.blue() as u32);
            }
            let _ = buf.present();
        }
    }
}

/// Rounded outline drawn in dashes, marks the drop target.
fn dashed_rect(pm: &mut Pixmap, r: Rect, rad: f32, c: u32, width: f32, k: f32) {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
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
        let dash = tiny_skia::StrokeDash::new(vec![8.0 * k, 6.0 * k], 0.0);
        let stroke = Stroke { width, dash, ..Stroke::default() };
        pm.stroke_path(&p, &paint(c), &stroke, Transform::identity(), None);
    }
}

fn round_rect_border_only(pm: &mut Pixmap, r: Rect, rad: f32, c: u32, bw: f32) {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let rad = rad.min(r.w * 0.5).min(r.h * 0.5);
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
        let stroke = Stroke { width: bw, ..Stroke::default() };
        pm.stroke_path(&p, &paint(c), &stroke, Transform::identity(), None);
    }
}

fn draw_button(pm: &mut Pixmap, font: &UiFont, r: Rect, label: &str, primary: bool, disabled: bool, k: f32, cur: (f32, f32)) {
    let hover = !disabled && r.contains(cur.0, cur.1);
    let (bg, border, fg) = if disabled {
        (SURFACE, SURFACE, 0x9A9A9A)
    } else if primary && hover {
        (0x333333, 0x333333, WHITE)
    } else if primary {
        (BLACK, BLACK, WHITE)
    } else if hover {
        (ACTIVE_BG, BORDER_STRONG, TEXT)
    } else {
        (WHITE, BORDER_STRONG, TEXT)
    };
    round_rect(pm, r, 8.0 * k, bg, Some((border, 1.0 * k)));
    let lw = font.width(label, 12.5 * k, primary && !disabled);
    font.text(pm, label, r.x + (r.w - lw) * 0.5, r.y + r.h * 0.5, 12.5 * k, fg, primary && !disabled);
}

impl ApplicationHandler<WorkerMsg> for AppState {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = WindowAttributes::default()
            .with_title("Azaro Polish")
            .with_inner_size(LogicalSize::new(1100.0, 700.0))
            .with_min_inner_size(LogicalSize::new(820.0, 560.0));
        if let Some(icon) = build_window_icon() {
            attrs = attrs.with_window_icon(Some(icon));
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("error: cannot create window: {e}");
                event_loop.exit();
                return;
            }
        };
        let ctx = Context::new(window.clone()).ok();
        let surface = ctx.and_then(|c| Surface::new(&c, window.clone()).ok());
        self.surface = surface;
        self.window = Some(window);
        self.request_redraw();
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: WorkerMsg) {
        self.busy = false;
        match event {
            WorkerMsg::Loaded { file, result } => {
                if self.file.as_ref().is_some_and(|(p, _)| *p == file) {
                    match result {
                        Ok(blocks) => {
                            self.sentences = view::sentences(&blocks);
                            self.blocks = blocks;
                            self.status = "File loaded".to_owned();
                        }
                        Err(e) => {
                            self.status = "Could not read the file".to_owned();
                            self.result = ResultView::Error(e);
                        }
                    }
                }
            }
            WorkerMsg::Checked { file, result, detection } => match result {
                Ok(report) => {
                    let ai = detection.map(|d| {
                        d.map(|d| {
                            self.scores = d.chunks;
                            d.ai
                        })
                    });
                    self.status = "Check complete".to_owned();
                    self.result = ResultView::Check { file, report, ai, details: false };
                }
                Err(err) => {
                    self.status = "Check failed".to_owned();
                    self.result = ResultView::Error(err);
                }
            },
            WorkerMsg::Polished { result } => match result {
                Ok(rep) => {
                    let ai_failed = rep.llm_stats.is_some_and(|s| s.rewritten == 0 && s.failed > 0);
                    self.status = if ai_failed {
                        "Polish finished (AI did not run, rules only)".to_owned()
                    } else {
                        format!("Polish complete: {} changes", rep.changes)
                    };
                    self.result = ResultView::Polish(rep);
                    // Pick the next free name so clicking Polish again never overwrites the first copy.
                    self.custom_out = None;
                    self.refresh_auto_out();
                }
                Err(err) => {
                    self.status = "Polish failed".to_owned();
                    self.result = ResultView::Error(err);
                }
            },
        }
        self.scroll_y = 0.0;
        self.rows_dirty = true;
        self.request_redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.render(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.rows_dirty = true;
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = (position.x as f32, position.y as f32);
                self.request_redraw();
                if let Some((start_y, start_scroll)) = self.dragging_thumb {
                    let track_h = self.hits.scroll_track.h.max(1.0);
                    let inner_h = (self.hits.results_box.h - 24.0 * self.scale).max(1.0);
                    let max_s = (self.content_h - inner_h).max(0.0);
                    let thumb_h = self.hits.scroll_thumb.h.max(1.0);
                    let usable = (track_h - thumb_h).max(1.0);
                    self.scroll_y = (start_scroll + (self.cursor_pos.1 - start_y) * (max_s / usable)).clamp(0.0, max_s);
                    self.request_redraw();
                } else {
                    self.update_cursor();
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if state == ElementState::Pressed {
                    self.handle_click(self.cursor_pos.0, self.cursor_pos.1);
                } else {
                    self.dragging_thumb = None;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => lines * 42.0 * self.scale,
                    MouseScrollDelta::PixelDelta(pos) => pos.y as f32,
                };
                if self.hits.page.contains(self.cursor_pos.0, self.cursor_pos.1) {
                    self.page_scroll = (self.page_scroll - dy).clamp(0.0, self.page_max);
                    self.request_redraw();
                    return;
                }
                let inner_h = (self.hits.results_box.h - 24.0 * self.scale).max(1.0);
                let max_s = (self.content_h - inner_h).max(0.0);
                self.scroll_y = (self.scroll_y - dy).clamp(0.0, max_s);
                self.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let txt = event.text.as_deref();
                self.handle_key(event.logical_key, txt);
            }
            WindowEvent::HoveredFile(_) => {
                self.hover_file = true;
                self.drops.on_hover();
                self.request_redraw();
            }
            WindowEvent::HoveredFileCancelled => {
                self.hover_file = false;
                self.drops.on_cancel();
                self.request_redraw();
            }
            WindowEvent::DroppedFile(path) => {
                self.hover_file = false;
                self.drops.on_drop(path);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(res) = self.drops.take_result() {
            match res {
                Ok(path) => self.load_file(path),
                Err(msg) => {
                    self.file_error = Some(msg.clone());
                    self.result = ResultView::Error(msg);
                    self.status = "Drop rejected".to_owned();
                    self.rows_dirty = true;
                    self.request_redraw();
                }
            }
        }
    }
}

pub fn run() -> Result<(), String> {
    let event_loop = EventLoop::<WorkerMsg>::with_user_event()
        .build()
        .map_err(|e| format!("cannot start event loop: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = AppState::new(event_loop.create_proxy());
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("window error: {e}"))
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn open_file_dialog(owner: isize) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let filter: Vec<u16> =
            "Supported files (*.txt;*.md;*.docx;*.pdf)\0*.txt;*.md;*.docx;*.pdf\0All files (*.*)\0*.*\0\0"
                .encode_utf16()
                .collect();
        let mut buf = vec![0u16; 4096];
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = owner as _;
        o.lpstrFilter = filter.as_ptr();
        o.lpstrFile = buf.as_mut_ptr();
        o.nMaxFile = buf.len() as u32;
        o.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
        if GetOpenFileNameW(&mut o) == 0 {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
        None
    }
}

fn save_file_dialog(owner: isize, input: &Path, suggested: &Path) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let ext = input
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("txt")
            .to_ascii_lowercase();
        let (filter_str, def_ext) = if ext == "docx" {
            ("Word document (*.docx)\0*.docx\0All files (*.*)\0*.*\0\0", "docx")
        } else if ext == "pdf" {
            ("Word or text (*.docx;*.md;*.txt)\0*.docx;*.md;*.txt\0All files (*.*)\0*.*\0\0", "docx")
        } else if ext == "md" {
            ("Markdown (*.md)\0*.md\0Text (*.txt)\0*.txt\0All files (*.*)\0*.*\0\0", "md")
        } else {
            ("Text (*.txt)\0*.txt\0Markdown (*.md)\0*.md\0All files (*.*)\0*.*\0\0", "txt")
        };
        let filter: Vec<u16> = filter_str.encode_utf16().collect();
        let def = wide(def_ext);
        let mut buf = vec![0u16; 4096];
        let sug_s = suggested.to_string_lossy();
        let sug: Vec<u16> = sug_s.encode_utf16().take(4000).collect();
        buf[..sug.len()].copy_from_slice(&sug);
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = owner as _;
        o.lpstrFilter = filter.as_ptr();
        o.lpstrFile = buf.as_mut_ptr();
        o.nMaxFile = buf.len() as u32;
        o.lpstrDefExt = def.as_ptr();
        o.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT;
        if GetSaveFileNameW(&mut o) == 0 {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, input, suggested);
        None
    }
}

fn read_clipboard_text() -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
        const CF_UNICODETEXT: u32 = 13;
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let out = if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            let text = if !ptr.is_null() {
                let mut len = 0;
                while *ptr.add(len) != 0 && len < 256 {
                    len += 1;
                }
                Some(String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)))
            } else {
                None
            };
            let _ = GlobalUnlock(handle);
            text
        } else {
            None
        };
        CloseClipboard();
        out
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use azaro_polish::llm::LlmStats;

    #[test]
    fn bw_logo_matches_make_logo_palette_only() {
        let (w, h, px) = decode_logo(true);
        assert_eq!((w, h), (32, 32));
        for p in px {
            assert!(
                matches!(p, [0, 0, 0, 0] | [0, 0, 0, 255] | [255, 255, 255, 255] | [0x4D, 0x9D, 0xFF, 255]),
                "unexpected logo pixel: {p:?}"
            );
        }
    }

    #[test]
    fn wrap_lines_handles_spaces_long_tokens_and_newlines() {
        let m = |s: &str| s.chars().count() as f32;
        assert_eq!(wrap_lines("one two three four", 9.0, m), vec!["one two", "three", "four"]);
        assert_eq!(wrap_lines("abcdefghij", 4.0, m), vec!["abcd", "efgh", "ij"]);
        assert_eq!(wrap_lines("a\n\nb", 10.0, m), vec!["a", "", "b"]);
    }

    #[test]
    fn drop_tracker_rejects_multiple_files() {
        let mut dt = DropTracker::default();
        dt.on_hover();
        dt.on_drop(PathBuf::from("a.txt"));
        assert_eq!(dt.take_result().unwrap().unwrap(), PathBuf::from("a.txt"));

        dt.on_hover();
        dt.on_hover();
        dt.on_drop(PathBuf::from("a.txt"));
        dt.on_drop(PathBuf::from("b.txt"));
        assert!(dt.take_result().unwrap().unwrap_err().contains("one file"));
    }

    #[test]
    fn sanitize_model_strips_whitespace_and_control_chars() {
        assert_eq!(sanitize_model_input("  qwen2.5:7b\r\n\t "), "qwen2.5:7b");
    }

    #[test]
    fn check_and_polish_rows_include_disclaimer_and_ai_failure() {
        let font = UiFont { reg: None, bold: None, italic: None, bold_italic: None, cache: RefCell::new(HashMap::new()) };
        let report = check_text("Furthermore, organizations utilize comprehensive templates.");
        let rows = build_rows(&ResultView::Check { file: PathBuf::from("a.txt"), report: report.clone(), ai: None, details: false }, &font, 600.0, 1.0);
        let joined: String = rows.iter().map(|r| format!("{}\n", r.text)).collect();
        assert!(joined.contains("Score:"));
        assert!(joined.contains("Signals"));
        assert!(joined.contains(" | "));
        assert!(joined.contains("Flagged sentences"));
        assert!(joined.contains(ESTIMATE_DISCLAIMER));

        let pr = PolishReport {
            input: PathBuf::from("in.txt"),
            output: PathBuf::from("in.polished.txt"),
            changes: 1,
            note: "\nAI did not run, rules only (2 failed, 0 rejected) (down)".to_owned(),
            before: report.clone(),
            after: report,
            llm_stats: Some(LlmStats { rewritten: 0, rejected: 0, failed: 2, skipped_short: 0 }),
            llm_error: Some("ollama missing".to_owned()),
        };
        let prows = build_rows(&ResultView::Polish(pr), &font, 600.0, 1.0);
        let pjoined: String = prows.iter().map(|r| format!("{}\n", r.text)).collect();
        assert!(pjoined.contains("in.polished.txt"));
        assert!(pjoined.contains("AI did not run, rules only"));
        assert!(pjoined.contains("ollama missing"));
        assert!(pjoined.contains(ESTIMATE_DISCLAIMER));
    }
}
