//! Lightweight HTML viewer engine built from scratch (no browser engine).
//! Pages that draw themselves with scripts go through `script` and `live` instead.
//! Parses HTML into styled blocks/runs, paginates cleanly into 640x842 pt pages,
//! and supports band rendering, text extraction for search/copy, links, and anchors.

pub mod live;

use crate::platform;
use crate::text::{Glyph, LinkTarget, PageLink};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, PathSegment, Pixmap, Rect as SkRect, Stroke, StrokeDash, Transform};
use ttf_parser::{Face, OutlineBuilder};

pub const PAGE_W: f64 = 640.0;
pub const LIVE_W: f64 = 855.0;
pub const PAGE_H: f64 = 842.0;
const MARGIN_X: f32 = 44.0;
const MARGIN_Y: f32 = 42.0;
const BODY_SIZE: f32 = 12.0;
const TEXT_CHUNK: usize = 64 * 1024;
const LINK_COLOR: u32 = 0x2563EB;
const TEXT_COLOR: u32 = 0x1E1E1E;
const MUTED_COLOR: u32 = 0x555555;
const CODE_BG: u32 = 0xF3F4F6;
const QUOTE_BAR: u32 = 0xCBD5E1;
const BORDER_COLOR: u32 = 0xD4D4D8;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum FaceKind {
    Reg,
    Bold,
    Italic,
    Mono,
    /// signs the text fonts lack, only loaded for pages with scripts
    Sym,
}

/// One font file for each FaceKind, shared by every layout of a page.
pub type Fonts = Arc<[Option<Vec<u8>>; 5]>;

pub fn load_fonts() -> Fonts {
    let (reg, bold, ital, mono) = platform::doc_fonts();
    Arc::new([reg, bold, ital, mono, None])
}

#[derive(Clone)]
struct Style {
    kind: FaceKind,
    size: f32,
    color: u32,
    bg: Option<u32>,
    underline: bool,
    strike: bool,
    href: Option<String>,
}

impl Style {
    fn same(&self, other: &Style) -> bool {
        self.kind == other.kind
            && (self.size - other.size).abs() < 0.01
            && self.color == other.color
            && self.bg == other.bg
            && self.underline == other.underline
            && self.strike == other.strike
            && self.href == other.href
    }
}

impl Default for Style {
    fn default() -> Self {
        Self { kind: FaceKind::Reg, size: BODY_SIZE, color: TEXT_COLOR, bg: None, underline: false, strike: false, href: None }
    }
}

#[derive(Clone)]
enum Item {
    Rect { r: [f32; 4], color: u32 },
    Path { path: Path, bounds: [f32; 4], fill: Option<u32>, stroke: Option<(u32, f32, Option<(Vec<f32>, f32)>)> },
    Text { x: f32, baseline: f32, top: f32, bottom: f32, width: f32, text: String, style: Style },
}

fn same_item(a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Rect { r: r1, color: c1 }, Item::Rect { r: r2, color: c2 }) => r1 == r2 && c1 == c2,
        (
            Item::Path { path: p1, bounds: b1, fill: f1, stroke: s1 },
            Item::Path { path: p2, bounds: b2, fill: f2, stroke: s2 },
        ) => b1 == b2 && f1 == f2 && s1 == s2 && p1.verbs() == p2.verbs() && p1.points() == p2.points(),
        (
            Item::Text { x: x1, baseline: bl1, top: t1, bottom: bt1, width: w1, text: tx1, style: st1 },
            Item::Text { x: x2, baseline: bl2, top: t2, bottom: bt2, width: w2, text: tx2, style: st2 },
        ) => x1 == x2 && bl1 == bl2 && t1 == t2 && bt1 == bt2 && w1 == w2 && tx1 == tx2 && st1.same(st2),
        _ => false,
    }
}

// No stored glyphs: at 20 bytes per character they were most of an HTML file's memory.
// extract_text rebuilds them from the text items for the one page that needs them.
#[derive(Default)]
struct HtmlPage {
    items: Vec<Item>,
    links: Vec<PageLink>,
    // A finished page keeps its items deflated here and `items` is empty: live items cost
    // about 14 bytes per byte of HTML, packed ones about 1, so big HTML fits the memory limit.
    packed: Option<Vec<u8>>,
    /// places that react to the mouse, only on pages with scripts
    hits: Vec<live::Hit>,
}

impl HtmlPage {
    fn seal(&mut self) {
        if self.packed.is_none() {
            self.packed = Some(pack_items(&std::mem::take(&mut self.items)));
            self.links.shrink_to_fit();
        }
    }

    fn items(&self) -> Cow<'_, [Item]> {
        match &self.packed {
            Some(b) => Cow::Owned(unpack_items(b)),
            None => Cow::Borrowed(&self.items),
        }
    }
}

pub struct HtmlDoc {
    pub title: String,
    pub width: f64,
    pages: Vec<HtmlPage>,
    anchors: HashMap<String, (usize, f64)>,
    fonts: Fonts,
}

impl HtmlDoc {
    /// Refuses the file as soon as it would take the process over `limit`, before reading it
    /// when its size alone is too much, otherwise during layout.
    pub fn open(path: &str, limit: u64) -> Result<HtmlDoc, String> {
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        platform::check_memory(platform::private_bytes().map(|b| b.saturating_add(size)), limit)?;
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        // reuse the read buffer: a second copy of a big file is a few MB of peak memory
        let src = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
        };
        let mut lay = Layout::new(load_fonts());
        lay.limit = limit;
        lay.parse_and_layout(&src);
        match lay.refused.take() {
            Some(e) => Err(e),
            None => Ok(lay.finish()),
        }
    }

    #[cfg(test)]
    pub fn from_str(src: &str) -> HtmlDoc {
        let mut lay = Layout::new(load_fonts());
        lay.parse_and_layout(src);
        lay.finish()
    }

    pub fn page_count(&self) -> usize {
        self.pages.len().max(1)
    }

    pub fn anchor(&self, id: &str) -> Option<(usize, f64)> {
        self.anchors.get(id).copied()
    }

    /// The innermost element of a page with scripts at a point of `page`.
    pub fn hit(&self, page: usize, x: f32, y: f32) -> Option<&live::Hit> {
        let hits = &self.pages.get(page)?.hits;
        hits.iter().rev().find(|h| x >= h.rect[0] && x < h.rect[2] && y >= h.rect[1] && y < h.rect[3])
    }

    /// True when `page` draws the same items in both versions, so cached pixels stay valid.
    pub fn same_page(&self, other: &HtmlDoc, page: usize) -> bool {
        let (Some(a), Some(b)) = (self.pages.get(page), other.pages.get(page)) else {
            return false;
        };
        if let (Some(pa), Some(pb)) = (&a.packed, &b.packed) {
            return pa == pb;
        }
        let (ia, ib) = (a.items(), b.items());
        ia.len() == ib.len() && ia.iter().zip(ib.iter()).all(|(x, y)| same_item(x, y))
    }

    pub fn extract_text(&self, page: usize) -> Vec<Glyph> {
        let Some(pg) = self.pages.get(page) else { return Vec::new() };
        let faces = [FaceKind::Reg, FaceKind::Bold, FaceKind::Italic, FaceKind::Mono, FaceKind::Sym].map(|k| self.face_for(k));
        let mut cache: HashMap<(FaceKind, char), f32> = HashMap::new();
        let mut out = Vec::new();
        for item in pg.items().iter() {
            if let Item::Text { x, baseline, text, style, .. } = item {
                let face = faces[style.kind as usize].as_ref().or(faces[0].as_ref());
                let mut cx = *x;
                for ch in text.chars() {
                    let adv = *cache.entry((style.kind, ch)).or_insert_with(|| unit_adv(face, ch)) * style.size;
                    out.push(Glyph { ch, r: [cx, baseline - style.size * 0.85, cx + adv, baseline + style.size * 0.25] });
                    cx += adv;
                }
            }
        }
        out
    }

    pub fn page_links(&self, page: usize) -> Vec<PageLink> {
        self.pages.get(page).map(|p| p.links.clone()).unwrap_or_default()
    }

    pub fn render_region(&self, page: usize, scale: f64, x0: i32, y0: i32, w: u32, h: u32) -> Option<Pixmap> {
        let mut pm = Pixmap::new(w, h)?;
        pm.fill(Color::WHITE);
        let Some(pg) = self.pages.get(page) else { return Some(pm) };
        let sc = scale as f32;
        let vx0 = x0 as f32 / sc;
        let vy0 = y0 as f32 / sc;
        let vx1 = (x0 + w as i32) as f32 / sc;
        let vy1 = (y0 + h as i32) as f32 / sc;
        let faces: [Option<Face<'_>>; 5] = [
            self.face_for(FaceKind::Reg),
            self.face_for(FaceKind::Bold),
            self.face_for(FaceKind::Italic),
            self.face_for(FaceKind::Mono),
            self.face_for(FaceKind::Sym),
        ];

        let xf = Transform::from_row(sc, 0.0, 0.0, sc, -(x0 as f32), -(y0 as f32));
        for item in pg.items().iter() {
            match item {
                Item::Rect { r, color } => {
                    if r[2] < vx0 || r[0] > vx1 || r[3] < vy0 || r[1] > vy1 {
                        continue;
                    }
                    fill_rect(&mut pm, [r[0] * sc - x0 as f32, r[1] * sc - y0 as f32, r[2] * sc - x0 as f32, r[3] * sc - y0 as f32], *color);
                }
                Item::Path { path, bounds, fill, stroke } => {
                    if bounds[2] < vx0 || bounds[0] > vx1 || bounds[3] < vy0 || bounds[1] > vy1 {
                        continue;
                    }
                    if let Some(c) = fill {
                        pm.fill_path(path, &paint(*c), FillRule::Winding, xf, None);
                    }
                    if let Some((c, sw, dash)) = stroke {
                        // `xf` already scales path and stroke width by `sc`, so keep `sw` unscaled here.
                        let mut st = Stroke { width: (*sw).max(0.75 / sc.max(0.01)), ..Default::default() };
                        if let Some((arr, off)) = dash {
                            st.dash = StrokeDash::new(arr.clone(), *off);
                        }
                        pm.stroke_path(path, &paint(*c), &st, xf, None);
                    }
                }
                Item::Text { x, baseline, top, bottom, width, text, style } => {
                    if x + width < vx0 || *x > vx1 || *bottom < vy0 || *top > vy1 {
                        continue;
                    }
                    if let Some(bg) = style.bg {
                        fill_rect(
                            &mut pm,
                            [(x - 2.0) * sc - x0 as f32, (*top - 1.0) * sc - y0 as f32, (x + width + 2.0) * sc - x0 as f32, (*bottom + 1.0) * sc - y0 as f32],
                            bg,
                        );
                    }
                    let face = faces[style.kind as usize].as_ref().or(faces[0].as_ref());
                    if let Some(face) = face {
                        draw_text(&mut pm, face, text, *x * sc - x0 as f32, *baseline * sc - y0 as f32, style.size * sc, style.color);
                    }
                    if style.underline {
                        let uy = (*baseline + style.size * 0.14) * sc - y0 as f32;
                        let uh = (style.size * sc / 14.0).max(1.0);
                        fill_rect(&mut pm, [*x * sc - x0 as f32, uy, (x + width) * sc - x0 as f32, uy + uh], style.color);
                    }
                    if style.strike {
                        let sy = (*baseline - style.size * 0.3) * sc - y0 as f32;
                        let sh = (style.size * sc / 14.0).max(1.0);
                        fill_rect(&mut pm, [*x * sc - x0 as f32, sy, (x + width) * sc - x0 as f32, sy + sh], style.color);
                    }
                }
            }
        }
        Some(pm)
    }

    fn face_for(&self, kind: FaceKind) -> Option<Face<'_>> {
        self.fonts[kind as usize].as_deref().and_then(|d| Face::parse(d, 0).ok())
    }
}

/// Advance of `ch` in em units, shared by layout and extract_text so both place glyphs alike.
fn unit_adv(face: Option<&Face<'_>>, ch: char) -> f32 {
    face.and_then(|f| {
        let upem = f.units_per_em().max(1) as f32;
        let g = f.glyph_index(ch).or_else(|| f.glyph_index('?'))?;
        Some(f.glyph_hor_advance(g).unwrap_or(0) as f32 / upem)
    })
    .unwrap_or(0.5)
}

fn paint(c: u32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255);
    p.anti_alias = true;
    p
}

fn fill_rect(pm: &mut Pixmap, r: [f32; 4], color: u32) {
    if let Some(sr) = SkRect::from_ltrb(r[0], r[1], r[2], r[3]) {
        pm.fill_rect(sr, &paint(color), Transform::identity(), None);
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

fn draw_text(pm: &mut Pixmap, face: &Face<'_>, s: &str, mut x: f32, base: f32, size: f32, color: u32) {
    let k = size / face.units_per_em().max(1) as f32;
    let p = paint(color);
    for ch in s.chars() {
        let Some(g) = face.glyph_index(ch).or_else(|| face.glyph_index('?')) else { continue };
        let mut ob = Outline(PathBuilder::new());
        if face.outline_glyph(g, &mut ob).is_some() {
            if let Some(path) = ob.0.finish() {
                pm.fill_path(&path, &p, FillRule::Winding, Transform::from_row(k, 0.0, 0.0, -k, x, base), None);
            }
        }
        x += face.glyph_hor_advance(g).unwrap_or(0) as f32 * k;
    }
}

// ---------- HTML tokenization, entities, inline styles & layout ----------

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq)]
enum Display {
    Block,
    InlineBlock,
    Flex,
    Grid,
}

#[derive(Clone, Copy)]
enum CssLen {
    Px(f32),
    Pct(f32),
}

#[derive(Clone, Default)]
struct CssDecl {
    color: Option<u32>,
    bg: Option<u32>,
    font_size_pt: Option<f32>,
    font_size_raw: Option<f32>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    align: Option<Align>,
    display: Option<Display>,
    list_none: Option<bool>,
    nowrap: Option<bool>,
    border: Option<(u32, f32)>,
    radii: Option<[f32; 4]>,
    pad: [Option<f32>; 4],
    margin: [Option<f32>; 4],
    width: Option<CssLen>,
    height: Option<f32>,
    gap: Option<f32>,
    grid_min_col: Option<f32>,
}

impl CssDecl {
    fn is_empty(&self) -> bool {
        self.color.is_none()
            && self.bg.is_none()
            && self.font_size_pt.is_none()
            && self.font_size_raw.is_none()
            && self.bold.is_none()
            && self.italic.is_none()
            && self.underline.is_none()
            && self.strike.is_none()
            && self.align.is_none()
            && self.display.is_none()
            && self.list_none.is_none()
            && self.nowrap.is_none()
            && self.border.is_none()
            && self.radii.is_none()
            && self.pad.iter().all(Option::is_none)
            && self.margin.iter().all(Option::is_none)
            && self.width.is_none()
            && self.height.is_none()
            && self.gap.is_none()
            && self.grid_min_col.is_none()
    }

    fn merge(&mut self, o: &CssDecl) {
        if o.color.is_some() { self.color = o.color; }
        if o.bg.is_some() { self.bg = o.bg; }
        if o.font_size_pt.is_some() { self.font_size_pt = o.font_size_pt; }
        if o.font_size_raw.is_some() { self.font_size_raw = o.font_size_raw; }
        if o.bold.is_some() { self.bold = o.bold; }
        if o.italic.is_some() { self.italic = o.italic; }
        if o.underline.is_some() { self.underline = o.underline; }
        if o.strike.is_some() { self.strike = o.strike; }
        if o.align.is_some() { self.align = o.align; }
        if o.display.is_some() { self.display = o.display; }
        if o.list_none.is_some() { self.list_none = o.list_none; }
        if o.nowrap.is_some() { self.nowrap = o.nowrap; }
        if o.border.is_some() { self.border = o.border; }
        if o.radii.is_some() { self.radii = o.radii; }
        for i in 0..4 {
            if o.pad[i].is_some() { self.pad[i] = o.pad[i]; }
            if o.margin[i].is_some() { self.margin[i] = o.margin[i]; }
        }
        if o.width.is_some() { self.width = o.width; }
        if o.height.is_some() { self.height = o.height; }
        if o.gap.is_some() { self.gap = o.gap; }
        if o.grid_min_col.is_some() { self.grid_min_col = o.grid_min_col; }
    }
}

#[derive(Clone)]
enum SelPart {
    Tag(String),
    Class(String),
}

#[derive(Clone)]
struct CssRule {
    parts: Vec<SelPart>,
    spec: (u16, u16),
    decl: CssDecl,
}

#[derive(Clone)]
struct InlineBox {
    w: f32,
    h: f32,
    bg: Option<u32>,
    border: Option<(u32, f32)>,
    radii: [f32; 4],
    margin_r: f32,
}

#[derive(Clone)]
struct Span {
    text: String,
    style: Style,
    inline_box: Option<InlineBox>,
}

struct Buffered {
    pages: Vec<HtmlPage>,
    end_y: f32,
    anchors: Vec<(String, usize, f32)>,
}

struct BufState {
    pages: Vec<HtmlPage>,
    y: f32,
    anchors: Vec<(String, usize, f32)>,
    max_x_override: Option<f32>,
    indent: f32,
    pending_heading: Option<(Buffered, f32, f32)>,
}

struct TableCell {
    width_pct: Option<f32>,
    pad: [f32; 4],
    align: Align,
    spans: Vec<Span>,
    bar: Option<(f32, f32, u32, [f32; 4])>,
}

struct TableState {
    rows: Vec<Vec<TableCell>>,
    cur_cell: Option<TableCell>,
}

struct GridCell {
    buf: Buffered,
    bg: Option<u32>,
    border: Option<(u32, f32)>,
    radii: [f32; 4],
    pad: [f32; 4],
}

enum FrameKind {
    Normal,
    Heading { saved: BufState, margin_bottom: f32 },
    HeadingFollow { saved: BufState, heading: Buffered, gap: f32, margin_bottom: f32 },
    Card { saved: BufState, box_w: f32, bg: Option<u32>, border: Option<(u32, f32)>, radii: [f32; 4], pad: [f32; 4] },
    Grid { cols: usize, gap: f32, col_w: f32, items: Vec<GridCell> },
    GridItem { saved: BufState, bg: Option<u32>, border: Option<(u32, f32)>, radii: [f32; 4], pad: [f32; 4] },
    Flex { gap: f32, avail_w: f32, items: Vec<(Buffered, f32)> },
    FlexItem { saved: BufState, width: f32 },
    Table,
}

struct TagFrame {
    name: String,
    classes: Vec<String>,
    is_block: bool,
    prev_indent: f32,
    prev_align: Align,
    has_content: bool,
    inline_box: Option<InlineBox>,
    margin_bottom: Option<f32>,
    kind: FrameKind,
}

struct Layout {
    fonts: Fonts,
    adv_cache: HashMap<(FaceKind, char), f32>,
    pages: Vec<HtmlPage>,
    anchors: HashMap<String, (usize, f64)>,
    buf_anchors: Vec<(String, usize, f32)>,
    buffering: usize,
    // pages before this index are already packed
    sealed: usize,
    limit: u64,
    // set when layout stopped because memory passed `limit`
    refused: Option<String>,
    steps: usize,
    max_x_override: Option<f32>,
    css_rules: Vec<CssRule>,
    // Page styles and boxed layout are only for the Zwake metrics page: applied to any
    // other file they squeeze text, overlap table cells and hide code.
    dashboard: bool,
    title: String,
    y: f32,
    indent: f32,
    pre_depth: usize,
    quote_depth: usize,
    list_stack: Vec<(bool, usize, bool)>,
    align: Align,
    line: Vec<Span>,
    styles: Vec<Style>,
    tag_stack: Vec<TagFrame>,
    pending_heading: Option<(Buffered, f32, f32)>,
    table: Option<TableState>,
}

impl Layout {
    fn new(fonts: Fonts) -> Self {
        Self {
            fonts,
            adv_cache: HashMap::new(),
            pages: vec![HtmlPage::default()],
            anchors: HashMap::new(),
            buf_anchors: Vec::new(),
            buffering: 0,
            sealed: 0,
            limit: u64::MAX,
            refused: None,
            steps: 0,
            max_x_override: None,
            css_rules: Vec::new(),
            dashboard: false,
            title: String::new(),
            y: MARGIN_Y,
            indent: 0.0,
            pre_depth: 0,
            quote_depth: 0,
            list_stack: Vec::new(),
            align: Align::Left,
            line: Vec::new(),
            styles: vec![Style::default()],
            tag_stack: Vec::new(),
            pending_heading: None,
            table: None,
        }
    }

    fn finish(mut self) -> HtmlDoc {
        self.flush_line(false);
        if let Some(tbl) = self.table.take() {
            self.render_table(tbl);
        }
        self.flush_pending_heading();
        for pg in &mut self.pages {
            pg.seal();
        }
        HtmlDoc { title: self.title, width: PAGE_W, pages: self.pages, anchors: self.anchors, fonts: self.fonts }
    }

    fn cur_style(&self) -> Style {
        self.styles.last().cloned().unwrap_or_default()
    }

    fn char_adv(&mut self, kind: FaceKind, ch: char, size: f32) -> f32 {
        let unit = if let Some(&u) = self.adv_cache.get(&(kind, ch)) {
            u
        } else {
            let data = self.fonts[kind as usize].as_deref().or(self.fonts[0].as_deref());
            let face = data.and_then(|d| Face::parse(d, 0).ok());
            let u = unit_adv(face.as_ref(), ch);
            self.adv_cache.insert((kind, ch), u);
            u
        };
        unit * size
    }

    fn text_width(&mut self, kind: FaceKind, s: &str, size: f32) -> f32 {
        s.chars().map(|ch| self.char_adv(kind, ch, size)).sum()
    }

    fn max_x(&self) -> f32 {
        self.max_x_override.unwrap_or(PAGE_W as f32 - MARGIN_X)
    }

    fn start_x(&self) -> f32 {
        (MARGIN_X + self.indent).min(self.max_x() - 40.0)
    }

    fn avail_w(&self) -> f32 {
        (self.max_x() - self.start_x()).max(40.0)
    }

    fn ensure_page(&mut self, needed_h: f32) {
        if self.y + needed_h > PAGE_H as f32 - MARGIN_Y && self.y > MARGIN_Y + 4.0 {
            self.pages.push(HtmlPage::default());
            self.y = MARGIN_Y;
            self.seal_done_pages();
        }
    }

    /// Packs every page before the last. Layout only ever writes to the last page, but a
    /// buffer's pages are still shifted later, so nothing is packed while buffering.
    fn seal_done_pages(&mut self) {
        if self.buffering > 0 {
            return;
        }
        let done = self.pages.len().saturating_sub(1);
        for pg in &mut self.pages[self.sealed.min(done)..done] {
            pg.seal();
        }
        self.sealed = self.sealed.max(done);
    }

    fn add_gap(&mut self, gap: f32) {
        if gap > 0.0 && self.y > MARGIN_Y + 1.0 {
            self.y += gap;
            if self.y > PAGE_H as f32 - MARGIN_Y {
                self.pages.push(HtmlPage::default());
                self.y = MARGIN_Y;
                self.seal_done_pages();
            }
        }
    }

    fn record_anchor(&mut self, id: &str) {
        let id = id.trim();
        if id.is_empty() {
            return;
        }
        let page = self.pages.len().saturating_sub(1);
        if self.buffering > 0 {
            self.buf_anchors.push((id.to_string(), page, self.y));
        } else if !self.anchors.contains_key(id) {
            let frac = (self.y / PAGE_H as f32).clamp(0.0, 0.999) as f64;
            self.anchors.insert(id.to_string(), (page, frac));
        }
    }

    fn begin_buf(&mut self, width: f32) -> BufState {
        let saved = BufState {
            pages: std::mem::replace(&mut self.pages, vec![HtmlPage::default()]),
            y: std::mem::replace(&mut self.y, MARGIN_Y),
            anchors: std::mem::take(&mut self.buf_anchors),
            max_x_override: self.max_x_override.replace(MARGIN_X + width.max(40.0)),
            indent: std::mem::replace(&mut self.indent, 0.0),
            pending_heading: self.pending_heading.take(),
        };
        self.buffering += 1;
        saved
    }

    fn end_buf(&mut self, saved: BufState) -> Buffered {
        self.flush_line(false);
        self.flush_pending_heading();
        self.buffering = self.buffering.saturating_sub(1);
        let buf = Buffered {
            pages: std::mem::replace(&mut self.pages, saved.pages),
            end_y: std::mem::replace(&mut self.y, saved.y),
            anchors: std::mem::replace(&mut self.buf_anchors, saved.anchors),
        };
        self.max_x_override = saved.max_x_override;
        self.indent = saved.indent;
        self.pending_heading = saved.pending_heading;
        buf
    }

    fn buf_height(buf: &Buffered) -> f32 {
        if buf.pages.len() == 1 {
            (buf.end_y - MARGIN_Y).max(0.0)
        } else {
            (buf.pages.len() as f32 - 1.0) * (PAGE_H as f32 - 2.0 * MARGIN_Y) + (buf.end_y - MARGIN_Y).max(0.0)
        }
    }

    fn commit_buffered(
        &mut self,
        mut buf: Buffered,
        dx: f32,
        dy_extra: f32,
        card: Option<(f32, Option<f32>, Option<u32>, Option<(u32, f32)>, [f32; 4])>,
        pad: [f32; 4],
    ) {
        if buf.pages.is_empty() {
            return;
        }
        if buf.pages.len() == 1 {
            let content_h = (buf.end_y - MARGIN_Y).max(0.0);
            let natural_h = pad[0] + content_h + pad[2];
            let box_h = card.as_ref().and_then(|c| c.1).unwrap_or(natural_h).max(natural_h);
            if dy_extra == 0.0 {
                self.ensure_page(box_h);
            }
            let top_y = self.y + dy_extra.max(0.0);
            let base_x = self.start_x() + dx;
            if let Some((box_w, _, bg, border, radii)) = card {
                if let Some(path) = rounded_rect_path(base_x, top_y, box_w, box_h, radii) {
                    let b = path.bounds();
                    let pad_b = border.map(|(_, w)| w).unwrap_or(0.0);
                    let bounds = [b.left() - pad_b, b.top() - pad_b, b.right() + pad_b, b.bottom() + pad_b];
                    let stroke = border.map(|(c, w)| (c, w, None));
                    self.pages.last_mut().unwrap().items.push(Item::Path { path, bounds, fill: bg, stroke });
                }
            }
            let shift_x = base_x + pad[3] - MARGIN_X;
            let shift_y = top_y + pad[0] - MARGIN_Y;
            let target_pg = self.pages.len().saturating_sub(1);
            let mut src_pg = buf.pages.pop().unwrap();
            shift_page_items(&mut src_pg, shift_x, shift_y);
            let dst = self.pages.last_mut().unwrap();
            dst.items.extend(src_pg.items);
            dst.links.extend(src_pg.links);
            for (id, pg_i, ay) in buf.anchors {
                if pg_i == 0 {
                    self.record_anchor_at(&id, target_pg, ay + shift_y);
                }
            }
            if dy_extra < 0.0 {
                // Caller manages `self.y` (e.g. Flex row).
            } else if dy_extra == 0.0 {
                self.y += box_h;
            }
            return;
        }
        // Multi-page block (> 1 page tall): start on a clean page only if current page has content,
        // and split across pages without ever looping or leaving blank pages.
        if self.y > MARGIN_Y + 4.0 {
            self.pages.push(HtmlPage::default());
            self.y = MARGIN_Y;
        }
        let base_pg = self.pages.len().saturating_sub(1);
        let shift_x = self.start_x() + dx - MARGIN_X;
        for (pi, mut pg) in buf.pages.into_iter().enumerate() {
            shift_page_items(&mut pg, shift_x, 0.0);
            if pi == 0 {
                let dst = self.pages.last_mut().unwrap();
                dst.items.extend(pg.items);
                dst.links.extend(pg.links);
            } else {
                self.pages.push(pg);
            }
        }
        for (id, pg_i, ay) in buf.anchors {
            self.record_anchor_at(&id, base_pg + pg_i, ay);
        }
        self.y = buf.end_y;
        self.seal_done_pages();
    }

    fn record_anchor_at(&mut self, id: &str, page: usize, y: f32) {
        if self.buffering > 0 {
            self.buf_anchors.push((id.to_string(), page, y));
        } else if !self.anchors.contains_key(id) {
            let frac = (y / PAGE_H as f32).clamp(0.0, 0.999) as f64;
            self.anchors.insert(id.to_string(), (page, frac));
        }
    }

    fn flush_pending_heading(&mut self) {
        if let Some((h_buf, mt, mb)) = self.pending_heading.take() {
            let h_h = Self::buf_height(&h_buf);
            if h_h > 0.0 {
                self.add_gap(mt);
                self.ensure_page(h_h + 36.0);
                self.commit_buffered(h_buf, 0.0, 0.0, None, [0.0; 4]);
                self.add_gap(mb);
            }
        }
    }

    /// Measures memory on every 1024th call and remembers a refusal.
    fn over_limit(&mut self) -> bool {
        self.steps += 1;
        if self.refused.is_none() && self.steps % 1024 == 0 {
            self.refused = platform::check_memory(platform::private_bytes(), self.limit).err();
        }
        self.refused.is_some()
    }

    fn push_text(&mut self, raw: &str) {
        if self.pre_depth > 0 {
            for (li, part) in raw.split('\n').enumerate() {
                // one <pre> can be the whole file, so the parse loop's check is not enough
                if self.over_limit() {
                    return;
                }
                if li > 0 {
                    self.flush_line(true);
                }
                let clean = part.replace('\r', "").replace('\t', "    ");
                if !clean.is_empty() {
                    self.push_inline(&clean);
                }
            }
            return;
        }
        let mut s = String::with_capacity(raw.len());
        let mut prev_ws = self.line.last().is_some_and(|sp| sp.text.ends_with(' '));
        for ch in raw.chars() {
            if ch.is_whitespace() {
                if !prev_ws {
                    s.push(' ');
                    prev_ws = true;
                }
            } else {
                s.push(ch);
                prev_ws = false;
            }
        }
        if s == " " && self.line.is_empty() {
            return;
        }
        if !s.is_empty() {
            if !s.trim().is_empty() {
                self.abort_direct_flex();
                if self.table.is_none() && self.pending_heading.is_some() {
                    self.flush_pending_heading();
                }
            }
            self.push_inline(&s);
        }
    }

    fn abort_direct_flex(&mut self) {
        if let Some(frame) = self.tag_stack.last_mut() {
            if let FrameKind::Flex { items, .. } = &mut frame.kind {
                let drained = std::mem::take(items);
                frame.kind = FrameKind::Normal;
                for (buf, _) in drained {
                    self.commit_buffered(buf, 0.0, 0.0, None, [0.0; 4]);
                }
            }
        }
    }

    fn push_inline(&mut self, s: &str) {
        if !s.trim().is_empty() {
            for f in &mut self.tag_stack {
                f.has_content = true;
            }
        }
        let style = self.cur_style();
        if let Some(last) = self.line.last_mut() {
            if last.inline_box.is_none() && last.style.same(&style) {
                last.text.push_str(s);
                return;
            }
        }
        self.line.push(Span { text: s.to_string(), style, inline_box: None });
    }

    fn flush_line(&mut self, keep_empty: bool) {
        let spans = std::mem::take(&mut self.line);
        let has_content = spans.iter().any(|s| s.inline_box.is_some() || !s.text.trim().is_empty());
        if !has_content && !keep_empty {
            return;
        }
        let x0 = self.start_x();
        let avail = (self.max_x() - x0).max(40.0);
        // Split spans into wrapped visual lines.
        let mut wrapped: Vec<Vec<(String, Style, f32, Option<InlineBox>)>> = vec![Vec::new()];
        let mut cur_w = 0.0f32;
        for sp in spans {
            if let Some(ib) = sp.inline_box {
                let tw = ib.w + ib.margin_r;
                if cur_w > 0.0 && cur_w + tw > avail {
                    wrapped.push(Vec::new());
                    cur_w = 0.0;
                }
                wrapped.last_mut().unwrap().push((String::new(), sp.style, tw, Some(ib)));
                cur_w += tw;
                continue;
            }
            if self.pre_depth > 0 {
                let w = self.text_width(sp.style.kind, &sp.text, sp.style.size);
                wrapped.last_mut().unwrap().push((sp.text, sp.style, w, None));
                continue;
            }
            for tok in split_words(&sp.text) {
                let tw = self.text_width(sp.style.kind, &tok, sp.style.size);
                if cur_w > 0.0 && cur_w + tw > avail && !tok.trim().is_empty() {
                    wrapped.push(Vec::new());
                    cur_w = 0.0;
                    let trimmed = tok.trim_start();
                    if !trimmed.is_empty() {
                        let w = self.text_width(sp.style.kind, trimmed, sp.style.size);
                        wrapped.last_mut().unwrap().push((trimmed.to_string(), sp.style.clone(), w, None));
                        cur_w += w;
                    }
                    continue;
                }
                if cur_w == 0.0 && tok.trim().is_empty() {
                    continue;
                }
                wrapped.last_mut().unwrap().push((tok, sp.style.clone(), tw, None));
                cur_w += tw;
            }
        }
        if wrapped.len() == 1 && wrapped[0].is_empty() && keep_empty {
            let lh = self.cur_style().size * 1.4;
            self.ensure_page(lh);
            self.y += lh;
            return;
        }
        for line in wrapped {
            if line.is_empty() {
                continue;
            }
            let max_sz = line.iter().map(|(_, s, _, _)| s.size).fold(BODY_SIZE, f32::max);
            let max_box_h = line.iter().filter_map(|(_, _, _, ib)| ib.as_ref().map(|b| b.h)).fold(0.0f32, f32::max);
            let line_h = (max_sz * 1.42).max(max_box_h + 2.0);
            self.ensure_page(line_h);
            let total_w: f32 = line.iter().map(|(_, _, w, _)| *w).sum();
            let mut x = match self.align {
                Align::Left => x0,
                Align::Center => x0 + ((avail - total_w) * 0.5).max(0.0),
                Align::Right => x0 + (avail - total_w).max(0.0),
            };
            let top = self.y;
            let baseline = top + max_sz * 1.02;
            let bottom = top + max_sz * 1.24;
            if self.quote_depth > 0 {
                let bx = MARGIN_X + (self.quote_depth as f32 - 1.0) * 16.0;
                self.pages.last_mut().unwrap().items.push(Item::Rect { r: [bx, top, bx + 3.0, top + line_h], color: QUOTE_BAR });
            }
            if self.pre_depth > 0 {
                let rx = self.max_x() + 4.0;
                self.pages.last_mut().unwrap().items.push(Item::Rect { r: [x0 - 4.0, top, rx, top + line_h], color: CODE_BG });
            }
            let mut merged: Vec<(String, Style, f32, Option<InlineBox>)> = Vec::new();
            for (text, style, w, ib) in line {
                if ib.is_none() {
                    if let Some(last) = merged.last_mut().filter(|(_, s, _, lib)| lib.is_none() && s.same(&style)) {
                        last.0.push_str(&text);
                        last.2 += w;
                        continue;
                    }
                }
                merged.push((text, style, w, ib));
            }
            for (text, style, w, ib) in merged {
                if let Some(b) = ib {
                    let by = top + ((line_h - b.h) * 0.5).max(0.0);
                    if let Some(path) = rounded_rect_path(x, by, b.w, b.h, b.radii) {
                        let pb = path.bounds();
                        let pad = b.border.map(|(_, bw)| bw).unwrap_or(0.0);
                        let bounds = [pb.left() - pad, pb.top() - pad, pb.right() + pad, pb.bottom() + pad];
                        let stroke = b.border.map(|(c, bw)| (c, bw, None));
                        self.pages.last_mut().unwrap().items.push(Item::Path { path, bounds, fill: b.bg, stroke });
                    }
                    x += w;
                    continue;
                }
                let pg = self.pages.last_mut().unwrap();
                if let Some(href) = &style.href {
                    if let Some(target) = parse_href(href) {
                        pg.links.push(PageLink { rect: [x, top, x + w, bottom], target });
                    }
                }
                pg.items.push(Item::Text { x, baseline, top, bottom, width: w, text, style });
                x += w;
            }
            self.y += line_h;
        }
    }

    fn parse_and_layout(&mut self, src: &str) {
        let b = src.as_bytes();
        let mut i = 0;
        let mut skip_until: Option<&str> = None;
        let mut in_title = false;
        let mut in_style = false;
        while i < b.len() {
            if self.over_limit() {
                return;
            }
            if let Some(end_tag) = skip_until {
                if let Some(pos) = find_ci(&src[i..], end_tag) {
                    if in_title {
                        self.title = decode_entities(&src[i..i + pos]).trim().to_string();
                        self.dashboard = self.title == "Zwake metrics";
                        in_title = false;
                    } else if in_style {
                        if self.dashboard {
                            self.css_rules.extend(parse_stylesheet(&src[i..i + pos]));
                        }
                        in_style = false;
                    }
                    i += pos + end_tag.len();
                    skip_until = None;
                } else {
                    break;
                }
                continue;
            }
            if b[i] == b'<' {
                if src[i..].starts_with("<!--") {
                    i = src[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(b.len());
                    continue;
                }
                if src[i..].starts_with("<!") || src[i..].starts_with("<?") {
                    i = src[i..].find('>').map(|p| i + p + 1).unwrap_or(b.len());
                    continue;
                }
                let Some(end) = find_tag_end(&src[i + 1..]) else { break };
                let raw_tag = src[i + 1..i + 1 + end].trim();
                i += 1 + end + 1;
                if raw_tag.is_empty() {
                    continue;
                }
                let closing = raw_tag.starts_with('/');
                let self_closing = raw_tag.ends_with('/');
                let body = raw_tag.trim_start_matches('/').trim_end_matches('/').trim();
                let (name, attrs) = split_tag(body);
                if !closing {
                    match name.as_str() {
                        "script" => { skip_until = Some("</script>"); continue; }
                        "style" => { in_style = true; skip_until = Some("</style>"); continue; }
                        "svg" => {
                            if !self_closing {
                                if let Some(end_svg) = find_ci(&src[i..], "</svg>") {
                                    self.handle_svg(attrs, &src[i..i + end_svg]);
                                    i += end_svg + 6;
                                } else {
                                    break;
                                }
                            }
                            continue;
                        }
                        "title" => { in_title = true; skip_until = Some("</title>"); continue; }
                        "head" | "meta" | "link" | "noscript" => {
                            if name == "head" && !self_closing {
                                // Only skip unknown head text, but allow <title> inside <head>.
                            }
                            continue;
                        }
                        _ => {}
                    }
                    self.open_tag(&name, attrs, self_closing);
                } else {
                    self.close_tag(&name);
                }
            } else {
                let mut next = src[i..].find('<').unwrap_or(src.len() - i);
                // A huge <pre> goes through in pieces: the steps below copy their input. Cut just
                // before a line break, where no entity or word can be split.
                if next > TEXT_CHUNK {
                    if let Some(nl) = b[i + TEXT_CHUNK..i + next].iter().position(|&c| c == b'\n') {
                        next = TEXT_CHUNK + nl;
                    }
                }
                let txt = decode_entities(&src[i..i + next]);
                self.push_text(&txt);
                i += next;
            }
        }
    }

    fn handle_svg(&mut self, attrs: &str, body: &str) {
        let parsed = parse_attrs(attrs);
        let svg_classes: Vec<String> = parsed
            .iter()
            .find(|(k, _)| k == "class")
            .map(|(_, v)| v.split_whitespace().map(|s| s.to_ascii_lowercase()).collect())
            .unwrap_or_default();
        let css = self.resolve_css("svg", &svg_classes, None);
        let css_w = match css.width {
            Some(CssLen::Px(w)) => Some(w),
            _ => None,
        };
        if matches!(self.tag_stack.last().map(|f| &f.kind), Some(FrameKind::Flex { .. })) {
            let w_hint = css_w.unwrap_or_else(|| self.avail_w());
            let saved = self.begin_buf(w_hint);
            let used_w = self.render_svg(attrs, &svg_classes, css_w, body);
            let buf = self.end_buf(saved);
            if let Some(FrameKind::Flex { items, .. }) = self.tag_stack.last_mut().map(|f| &mut f.kind) {
                items.push((buf, used_w));
            }
            return;
        }
        if let Some((h_buf, mt, mb)) = self.pending_heading.take() {
            let h_h = Self::buf_height(&h_buf);
            let saved = self.begin_buf(self.avail_w());
            self.render_svg(attrs, &svg_classes, css_w, body);
            let svg_buf = self.end_buf(saved);
            let svg_h = Self::buf_height(&svg_buf);
            self.add_gap(mt);
            let combined = h_h + mb + svg_h;
            if combined <= PAGE_H as f32 - 2.0 * MARGIN_Y {
                self.ensure_page(combined);
            } else {
                self.ensure_page(h_h + 36.0);
            }
            self.commit_buffered(h_buf, 0.0, 0.0, None, [0.0; 4]);
            self.add_gap(mb);
            self.commit_buffered(svg_buf, 0.0, 0.0, None, [0.0; 4]);
            return;
        }
        self.render_svg(attrs, &svg_classes, css_w, body);
    }

    fn open_tag(&mut self, name: &str, attrs: &str, self_closing: bool) {
        let mut id_val = None;
        let mut href_val = None;
        let mut style_val = None;
        let mut alt_val = None;
        let mut class_val = None;
        for (k, v) in parse_attrs(attrs) {
            match k.as_str() {
                "id" | "name" if id_val.is_none() => id_val = Some(v),
                "href" => href_val = Some(v),
                "style" => style_val = Some(v),
                "alt" => alt_val = Some(v),
                "class" => class_val = Some(v),
                _ => {}
            }
        }
        let classes: Vec<String> = class_val
            .map(|c| c.split_whitespace().map(|s| s.to_ascii_lowercase()).collect())
            .unwrap_or_default();
        let inline_css = style_val.as_deref().filter(|_| self.dashboard).map(parse_css_decls).unwrap_or_default();
        let mut css = self.resolve_css(name, &classes, None);
        css.merge(&inline_css);

        let is_block = matches!(
            name,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section" | "article" | "header" | "footer" | "main"
                | "nav" | "blockquote" | "pre" | "ul" | "ol" | "li" | "hr" | "table" | "tr" | "figure" | "figcaption"
        ) || matches!(css.display, Some(Display::Block | Display::Flex | Display::Grid));

        if is_block {
            self.flush_line(false);
        }

        // Inside an HTML table, capture rows/cells/bars cleanly without emitting lines directly.
        if let Some(tbl) = self.table.as_mut() {
            match name {
                "tr" => {
                    if let Some(mut cell) = tbl.cur_cell.take() {
                        cell.spans = std::mem::take(&mut self.line);
                        if let Some(row) = tbl.rows.last_mut() {
                            row.push(cell);
                        }
                    }
                    tbl.rows.push(Vec::new());
                }
                "th" | "td" => {
                    if let Some(mut cell) = tbl.cur_cell.take() {
                        cell.spans = std::mem::take(&mut self.line);
                        if let Some(row) = tbl.rows.last_mut() {
                            row.push(cell);
                        }
                    }
                    if tbl.rows.is_empty() {
                        tbl.rows.push(Vec::new());
                    }
                    let width_pct = match css.width {
                        Some(CssLen::Pct(p)) => Some(p),
                        _ => None,
                    };
                    let pad = [
                        css.pad[0].unwrap_or(2.0).min(16.0),
                        css.pad[1].unwrap_or(4.0).min(16.0),
                        css.pad[2].unwrap_or(2.0).min(16.0),
                        css.pad[3].unwrap_or(4.0).min(16.0),
                    ];
                    tbl.cur_cell = Some(TableCell {
                        width_pct,
                        pad,
                        align: css.align.unwrap_or(Align::Left),
                        spans: Vec::new(),
                        bar: None,
                    });
                }
                _ => {}
            }
            if self_closing || matches!(name, "meta" | "link" | "input" | "area" | "base" | "col" | "embed" | "param" | "source" | "track" | "wbr") {
                return;
            }
            let mut st = self.cur_style();
            let prev_indent = self.indent;
            let prev_align = self.align;
            if name == "th" || name == "b" || name == "strong" {
                st.kind = FaceKind::Bold;
            } else if name == "i" || name == "em" {
                if st.kind != FaceKind::Bold { st.kind = FaceKind::Italic; }
            }
            if let Some(href) = href_val {
                st.color = LINK_COLOR;
                st.href = Some(href);
            }
            apply_css_to_style(&css, &mut st, &mut self.align, !is_block, inline_css.align.is_some() || matches!(name, "th" | "td"));
            let mut bar_pct_box = None;
            if css.display == Some(Display::Block) {
                if let (Some(CssLen::Pct(pct)), Some(h), Some(bg)) = (css.width, css.height, css.bg) {
                    bar_pct_box = Some(InlineBox {
                        w: pct,
                        h,
                        bg: Some(bg),
                        border: css.border,
                        radii: css.radii.unwrap_or([0.0; 4]),
                        margin_r: 0.0,
                    });
                }
            }
            self.styles.push(st);
            self.tag_stack.push(TagFrame {
                name: name.to_string(),
                classes,
                is_block,
                prev_indent,
                prev_align,
                has_content: false,
                inline_box: bar_pct_box,
                margin_bottom: None,
                kind: FrameKind::Normal,
            });
            return;
        }

        if let Some(id) = &id_val {
            self.record_anchor(id);
        }

        match name {
            "br" => {
                self.flush_line(true);
                return;
            }
            "hr" => {
                self.flush_pending_heading();
                self.add_gap(6.0);
                self.ensure_page(6.0);
                let y = self.y;
                let (x0, x1) = (self.start_x(), self.max_x());
                self.pages.last_mut().unwrap().items.push(Item::Rect { r: [x0, y, x1, y + 1.0], color: BORDER_COLOR });
                self.y += 10.0;
                return;
            }
            "img" => {
                if let Some(alt) = alt_val.filter(|a| !a.trim().is_empty()) {
                    let mut st = self.cur_style();
                    st.color = MUTED_COLOR;
                    st.kind = FaceKind::Italic;
                    self.styles.push(st);
                    self.push_inline(&format!("[{alt}]"));
                    self.styles.pop();
                }
                return;
            }
            _ => {}
        }

        if !is_block {
            self.abort_direct_flex();
            if self.pending_heading.is_some() && !self_closing {
                // Inline elements outside a block shouldn't stay behind an orphaned heading.
                if name != "a" && name != "span" {
                    self.flush_pending_heading();
                }
            }
        }

        if self_closing || matches!(name, "meta" | "link" | "input" | "area" | "base" | "col" | "embed" | "param" | "source" | "track" | "wbr") {
            return;
        }

        // Keep heading with its following <p> only when short (e.g. "nothing yet"), so lecture paragraphs flow normally.
        let is_heading = matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        let is_p_follow = name == "p" && self.pending_heading.is_some()
            && !matches!(self.tag_stack.last().map(|f| &f.kind), Some(FrameKind::Grid { .. } | FrameKind::Flex { .. }));
        if !is_heading && !is_p_follow && is_block {
            self.flush_pending_heading();
        }

        let mut kind = FrameKind::Normal;
        let mut margin_bottom = None;
        let in_grid = match self.tag_stack.last().map(|f| &f.kind) {
            Some(FrameKind::Grid { cols, col_w, .. }) => Some((*cols, *col_w)),
            _ => None,
        };
        let in_flex = match self.tag_stack.last().map(|f| &f.kind) {
            Some(FrameKind::Flex { gap, avail_w, items }) => {
                let used: f32 = items.iter().map(|(_, w)| *w + *gap).sum();
                Some((*avail_w - used).max(60.0))
            }
            _ => None,
        };

        if let Some((cols, col_w)) = in_grid {
            if cols > 1 && is_block && css.border.is_some() {
                let pad = [
                    css.pad[0].unwrap_or(0.0).min(24.0),
                    css.pad[1].unwrap_or(0.0).min(24.0),
                    css.pad[2].unwrap_or(0.0).min(24.0),
                    css.pad[3].unwrap_or(0.0).min(24.0),
                ];
                let saved = self.begin_buf((col_w - pad[1] - pad[3]).max(40.0));
                kind = FrameKind::GridItem { saved, bg: css.bg, border: css.border, radii: css.radii.unwrap_or([0.0; 4]), pad };
            } else if cols == 1 && is_block && css.border.is_some() {
                let mut add_g = 0.0f32;
                if let Some(FrameKind::Grid { gap, items, .. }) = self.tag_stack.last_mut().map(|f| &mut f.kind) {
                    if !items.is_empty() {
                        add_g = *gap;
                    }
                    // Track item count in `items` for 1-col spacing without buffering the card here.
                    items.push(GridCell { buf: Buffered { pages: Vec::new(), end_y: 0.0, anchors: Vec::new() }, bg: None, border: None, radii: [0.0; 4], pad: [0.0; 4] });
                }
                if add_g > 0.0 {
                    self.add_gap(add_g);
                }
            }
        } else if let Some(rem_w) = in_flex {
            if is_block {
                let saved = self.begin_buf(rem_w);
                kind = FrameKind::FlexItem { saved, width: rem_w };
            }
        }

        if matches!(kind, FrameKind::Normal) {
            if is_heading && self.dashboard {
                let mt = if css.font_size_pt.is_some() { css.margin[0].unwrap_or(10.0).min(32.0) } else { 10.0 };
                let mb = if css.font_size_pt.is_some() { css.margin[2].unwrap_or(4.0).min(24.0) } else { 4.0 };
                self.add_gap(mt);
                let saved = self.begin_buf(self.avail_w());
                kind = FrameKind::Heading { saved, margin_bottom: mb };
            } else if is_p_follow {
                let (h_buf, mt, mb) = self.pending_heading.take().unwrap();
                let p_mt = 6.0;
                let p_mb = 6.0;
                self.add_gap(mt);
                let saved = self.begin_buf(self.avail_w());
                kind = FrameKind::HeadingFollow { saved, heading: h_buf, gap: mb.max(p_mt), margin_bottom: p_mb };
            } else if name == "table" && self.dashboard {
                self.add_gap(6.0);
                self.table = Some(TableState { rows: Vec::new(), cur_cell: None });
                kind = FrameKind::Table;
                margin_bottom = Some(6.0);
            } else if css.display == Some(Display::Grid) && css.grid_min_col.is_some() {
                if let Some(mt) = css.margin[0] {
                    self.add_gap(mt.min(32.0));
                }
                let gap = css.gap.unwrap_or(0.0).min(32.0);
                let min_col = css.grid_min_col.unwrap();
                let avail = self.avail_w();
                let cols = ((avail + gap) / (min_col + gap)).floor().max(1.0) as usize;
                let col_w = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
                kind = FrameKind::Grid { cols, gap, col_w, items: Vec::new() };
                margin_bottom = None;
            } else if css.display == Some(Display::Flex) && classes.iter().any(|c| c == "pie") {
                let gap = css.gap.unwrap_or(0.0).min(32.0);
                kind = FrameKind::Flex { gap, avail_w: self.avail_w(), items: Vec::new() };
            } else if name == "section" && css.border.is_some() {
                let box_w = self.avail_w();
                let pad = [
                    css.pad[0].unwrap_or(0.0).min(24.0),
                    css.pad[1].unwrap_or(0.0).min(24.0),
                    css.pad[2].unwrap_or(0.0).min(24.0),
                    css.pad[3].unwrap_or(0.0).min(24.0),
                ];
                let saved = self.begin_buf((box_w - pad[1] - pad[3]).max(40.0));
                kind = FrameKind::Card { saved, box_w, bg: css.bg, border: css.border, radii: css.radii.unwrap_or([0.0; 4]), pad };
            } else {
                match name {
                    "ul" => {
                        self.add_gap(4.0);
                        self.list_stack.push((false, 0, css.list_none.unwrap_or(false)));
                        margin_bottom = Some(4.0);
                    }
                    "ol" => {
                        self.add_gap(4.0);
                        self.list_stack.push((true, 0, css.list_none.unwrap_or(false)));
                        margin_bottom = Some(4.0);
                    }
                    "li" => {
                        let marker = match self.list_stack.last_mut() {
                            Some((_, _, true)) => String::new(),
                            Some((true, n, false)) => {
                                *n += 1;
                                format!("{}. ", *n)
                            }
                            _ => "\u{2022} ".to_string(),
                        };
                        if !marker.is_empty() {
                            self.push_inline(&marker);
                        }
                    }
                    "p" | "blockquote" | "pre" | "table" => {
                        self.add_gap(6.0);
                        margin_bottom = Some(6.0);
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        self.add_gap(10.0);
                        margin_bottom = Some(4.0);
                    }
                    "tr" => self.add_gap(2.0),
                    "td" | "th" => {
                        if !self.line.is_empty() {
                            self.push_inline("   |   ");
                        }
                    }
                    _ => {}
                }
            }
        } else if matches!(name, "ul" | "ol") {
            self.list_stack.push((name == "ol", 0, css.list_none.unwrap_or(false)));
        }

        let mut st = self.cur_style();
        let prev_indent = self.indent;
        let prev_align = self.align;
        match name {
            "h1" => { st.size = 24.0; st.kind = FaceKind::Bold; }
            "h2" => { st.size = 19.0; st.kind = FaceKind::Bold; }
            "h3" => { st.size = 16.0; st.kind = FaceKind::Bold; }
            "h4" => { st.size = 14.0; st.kind = FaceKind::Bold; }
            "h5" | "h6" => { st.size = 12.5; st.kind = FaceKind::Bold; }
            "b" | "strong" | "th" => { st.kind = FaceKind::Bold; }
            "i" | "em" => { if st.kind != FaceKind::Bold { st.kind = FaceKind::Italic; } }
            "u" => { st.underline = true; }
            "s" | "del" | "strike" => { st.strike = true; }
            "code" | "kbd" | "tt" => { st.kind = FaceKind::Mono; st.size = (st.size * 0.92).max(10.0); st.bg = Some(CODE_BG); }
            "pre" => { st.kind = FaceKind::Mono; st.size = 10.8; self.pre_depth += 1; self.indent += 10.0; }
            "blockquote" => { st.color = MUTED_COLOR; self.quote_depth += 1; self.indent += 18.0; }
            "ul" | "ol" => {
                if css.pad[3] != Some(0.0) {
                    self.indent += 18.0;
                }
            }
            "a" => {
                if let Some(href) = href_val {
                    st.color = LINK_COLOR;
                    st.href = Some(href);
                }
            }
            _ => {}
        }
        if self.dashboard {
            apply_css_to_style(&css, &mut st, &mut self.align, !is_block, inline_css.align.is_some());
        } else if let Some(inline) = &style_val {
            apply_inline_css(inline, &mut st, &mut self.align);
        }
        if st.href.is_some() {
            st.color = LINK_COLOR;
        }
        // Empty inline elements with explicit dimensions (e.g. legend swatch `<i>`) render as boxes on close.
        let inline_box = if !is_block {
            if let (Some(CssLen::Px(w)), Some(h)) = (css.width, css.height) {
                if w > 0.0 && h > 0.0 && (css.bg.is_some() || css.border.is_some()) {
                    Some(InlineBox {
                        w: w.min(48.0),
                        h: h.min(48.0),
                        bg: css.bg,
                        border: css.border,
                        radii: css.radii.unwrap_or([0.0; 4]),
                        margin_r: css.margin[1].unwrap_or(0.0).min(24.0),
                    })
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        self.styles.push(st);
        self.tag_stack.push(TagFrame {
            name: name.to_string(),
            classes,
            is_block,
            prev_indent,
            prev_align,
            has_content: false,
            inline_box,
            margin_bottom,
            kind,
        });
    }

    fn close_tag(&mut self, name: &str) {
        let Some(pos) = self.tag_stack.iter().rposition(|f| f.name == name) else { return };
        while self.tag_stack.len() > pos {
            let frame = self.tag_stack.pop().unwrap();
            if self.table.is_some() {
                if !frame.has_content {
                    if let Some(ib) = frame.inline_box {
                        if let Some(tbl) = &mut self.table {
                            if let Some(cell) = &mut tbl.cur_cell {
                                if let Some(bg) = ib.bg {
                                    cell.bar = Some((ib.w, ib.h, bg, ib.radii));
                                }
                            }
                        }
                    }
                }
                if frame.name == "th" || frame.name == "td" {
                    if let Some(tbl) = &mut self.table {
                        if let Some(mut cell) = tbl.cur_cell.take() {
                            cell.spans = std::mem::take(&mut self.line);
                            if let Some(row) = tbl.rows.last_mut() {
                                row.push(cell);
                            }
                        }
                    }
                } else if frame.name == "table" {
                    if let Some(mut tbl) = self.table.take() {
                        if let Some(mut cell) = tbl.cur_cell.take() {
                            cell.spans = std::mem::take(&mut self.line);
                            if let Some(row) = tbl.rows.last_mut() {
                                row.push(cell);
                            }
                        }
                        self.render_table(tbl);
                    }
                }
                self.indent = frame.prev_indent;
                self.align = frame.prev_align;
                if self.styles.len() > 1 {
                    self.styles.pop();
                }
                continue;
            }

            if !frame.has_content {
                if let Some(ib) = frame.inline_box {
                    let style = self.cur_style();
                    self.line.push(Span { text: String::new(), style, inline_box: Some(ib) });
                    for f in &mut self.tag_stack {
                        f.has_content = true;
                    }
                }
            }
            if frame.is_block {
                self.flush_line(false);
            }
            if frame.name == "ul" || frame.name == "ol" {
                self.list_stack.pop();
            }
            if frame.name == "pre" {
                self.pre_depth = self.pre_depth.saturating_sub(1);
            }
            if frame.name == "blockquote" {
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            self.indent = frame.prev_indent;
            self.align = frame.prev_align;
            if self.styles.len() > 1 {
                self.styles.pop();
            }

            match frame.kind {
                FrameKind::Normal => {
                    if frame.is_block {
                        self.flush_pending_heading();
                    }
                    if let Some(mb) = frame.margin_bottom {
                        self.add_gap(mb);
                    }
                }
                FrameKind::Heading { saved, margin_bottom } => {
                    let buf = self.end_buf(saved);
                    if Self::buf_height(&buf) > 0.0 || !buf.anchors.is_empty() {
                        self.pending_heading = Some((buf, 0.0, margin_bottom));
                    }
                }
                FrameKind::HeadingFollow { saved, heading, gap, margin_bottom } => {
                    let p_buf = self.end_buf(saved);
                    let h_h = Self::buf_height(&heading);
                    let p_h = Self::buf_height(&p_buf);
                    if p_buf.pages.len() == 1 && p_h <= 42.0 && h_h + gap + p_h <= PAGE_H as f32 - 2.0 * MARGIN_Y {
                        self.ensure_page(h_h + gap + p_h);
                    } else {
                        self.ensure_page(h_h + 36.0);
                    }
                    self.commit_buffered(heading, 0.0, 0.0, None, [0.0; 4]);
                    self.add_gap(gap);
                    self.commit_buffered(p_buf, 0.0, 0.0, None, [0.0; 4]);
                    self.add_gap(margin_bottom);
                }
                FrameKind::Card { saved, box_w, bg, border, radii, pad } => {
                    let buf = self.end_buf(saved);
                    self.commit_buffered(buf, 0.0, 0.0, Some((box_w, None, bg, border, radii)), pad);
                    if let Some(mb) = frame.margin_bottom {
                        self.add_gap(mb);
                    }
                }
                FrameKind::Grid { cols, gap, col_w, items } => {
                    if cols > 1 {
                        let mut iter = items.into_iter();
                        loop {
                            let row: Vec<GridCell> = iter.by_ref().take(cols).collect();
                            if row.is_empty() {
                                break;
                            }
                            let row_h = row
                                .iter()
                                .map(|c| c.pad[0] + Self::buf_height(&c.buf) + c.pad[2])
                                .fold(0.0f32, f32::max);
                            self.ensure_page(row_h);
                            let row_y = self.y;
                            for (ci, c) in row.into_iter().enumerate() {
                                let dx = ci as f32 * (col_w + gap);
                                self.y = row_y;
                                self.commit_buffered(c.buf, dx, 0.0, Some((col_w, Some(row_h), c.bg, c.border, c.radii)), c.pad);
                            }
                            self.y = row_y + row_h + gap;
                        }
                        if self.y > MARGIN_Y + gap {
                            self.y -= gap;
                        }
                    }
                    if let Some(mb) = frame.margin_bottom {
                        self.add_gap(mb);
                    }
                }
                FrameKind::GridItem { saved, bg, border, radii, pad } => {
                    let buf = self.end_buf(saved);
                    if let Some(FrameKind::Grid { items, .. }) = self.tag_stack.last_mut().map(|f| &mut f.kind) {
                        items.push(GridCell { buf, bg, border, radii, pad });
                    }
                }
                FrameKind::Flex { gap, avail_w, items } => {
                    let total_w: f32 = items.iter().map(|(_, w)| *w).sum::<f32>() + gap * items.len().saturating_sub(1) as f32;
                    let all_one_page = items.iter().all(|(b, _)| b.pages.len() == 1);
                    if items.len() >= 2 && all_one_page && total_w <= avail_w + 1.0 {
                        let max_h = items.iter().map(|(b, _)| Self::buf_height(b)).fold(0.0f32, f32::max);
                        self.ensure_page(max_h);
                        let row_y = self.y;
                        let mut dx = 0.0;
                        for (b, w) in items {
                            let h = Self::buf_height(&b);
                            self.y = row_y + (max_h - h) * 0.5;
                            self.commit_buffered(b, dx, -1.0, None, [0.0; 4]);
                            dx += w + gap;
                        }
                        self.y = row_y + max_h;
                    } else {
                        for (b, _) in items {
                            self.commit_buffered(b, 0.0, 0.0, None, [0.0; 4]);
                        }
                    }
                    if let Some(mb) = frame.margin_bottom {
                        self.add_gap(mb);
                    }
                }
                FrameKind::FlexItem { saved, width } => {
                    let buf = self.end_buf(saved);
                    if let Some(FrameKind::Flex { items, .. }) = self.tag_stack.last_mut().map(|f| &mut f.kind) {
                        items.push((buf, width));
                    }
                }
                FrameKind::Table => {
                    if let Some(mb) = frame.margin_bottom {
                        self.add_gap(mb);
                    }
                }
            }
        }
    }

    fn render_table(&mut self, tbl: TableState) {
        let rows: Vec<Vec<TableCell>> = tbl.rows.into_iter().filter(|r| !r.is_empty()).collect();
        let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if ncols == 0 {
            return;
        }
        let avail = self.avail_w();
        let mut nat_w = vec![0.0f32; ncols];
        let mut is_pct100 = vec![false; ncols];
        for row in &rows {
            for (ci, cell) in row.iter().enumerate() {
                if cell.width_pct.is_some_and(|p| p >= 99.0) {
                    is_pct100[ci] = true;
                }
                let text_w: f32 = cell.spans.iter().map(|sp| self.text_width(sp.style.kind, &sp.text, sp.style.size)).sum();
                let w = text_w + cell.pad[1] + cell.pad[3];
                if w > nat_w[ci] {
                    nat_w[ci] = w;
                }
            }
        }
        let fixed_sum: f32 = (0..ncols).filter(|&c| !is_pct100[c]).map(|c| nat_w[c]).sum();
        let pct_count = is_pct100.iter().filter(|&&b| b).count();
        let mut col_w = vec![0.0f32; ncols];
        if pct_count > 0 {
            let scale = if fixed_sum + 60.0 * pct_count as f32 > avail {
                ((avail - 60.0 * pct_count as f32) / fixed_sum.max(1.0)).clamp(0.25, 1.0)
            } else {
                1.0
            };
            let used_fixed = fixed_sum * scale;
            let bar_w = ((avail - used_fixed) / pct_count as f32).max(40.0);
            for c in 0..ncols {
                col_w[c] = if is_pct100[c] { bar_w } else { nat_w[c] * scale };
            }
        } else if fixed_sum > avail && fixed_sum > 0.0 {
            let scale = avail / fixed_sum;
            for c in 0..ncols {
                col_w[c] = (nat_w[c] * scale).max(24.0);
            }
        } else {
            col_w = nat_w;
        }

        for row in rows {
            let mut row_h = 0.0f32;
            let mut row_texts: Vec<(Vec<Span>, f32, f32)> = Vec::with_capacity(row.len());
            for (ci, cell) in row.iter().enumerate() {
                let max_sz = cell.spans.iter().map(|s| s.style.size).fold(BODY_SIZE, f32::max);
                let text_h = if cell.spans.iter().any(|s| !s.text.trim().is_empty()) { max_sz * 1.35 } else { 0.0 };
                let bar_h = cell.bar.as_ref().map(|b| b.1).unwrap_or(0.0);
                let ch = cell.pad[0] + text_h.max(bar_h) + cell.pad[2];
                if ch > row_h {
                    row_h = ch;
                }
                let tw: f32 = cell.spans.iter().map(|sp| self.text_width(sp.style.kind, &sp.text, sp.style.size)).sum();
                row_texts.push((cell.spans.clone(), tw, max_sz));
                let _ = ci;
            }
            row_h = row_h.max(14.0);
            self.ensure_page(row_h);
            let top = self.y;
            let mut cx = self.start_x();
            for (ci, cell) in row.into_iter().enumerate() {
                let cw = col_w[ci];
                let inner_w = (cw - cell.pad[1] - cell.pad[3]).max(4.0);
                if let Some((pct, bh, bg, radii)) = cell.bar {
                    if pct > 0.0 {
                        let bw = (inner_w * (pct.clamp(0.0, 100.0) / 100.0)).max(1.5);
                        let by = top + ((row_h - bh) * 0.5).max(0.0);
                        if let Some(path) = rounded_rect_path(cx + cell.pad[3], by, bw, bh, radii) {
                            let b = path.bounds();
                            self.pages.last_mut().unwrap().items.push(Item::Path {
                                path,
                                bounds: [b.left(), b.top(), b.right(), b.bottom()],
                                fill: Some(bg),
                                stroke: None,
                            });
                        }
                    }
                }
                let (spans, tw, max_sz) = &row_texts[ci];
                let mut tx = match cell.align {
                    Align::Left => cx + cell.pad[3],
                    Align::Center => cx + cell.pad[3] + ((inner_w - *tw) * 0.5).max(0.0),
                    Align::Right => cx + cell.pad[3] + (inner_w - *tw).max(0.0),
                };
                let baseline = top + cell.pad[0] + max_sz * 1.02;
                let text_top = top + cell.pad[0];
                let text_bot = text_top + max_sz * 1.24;
                for sp in spans {
                    if sp.text.is_empty() {
                        continue;
                    }
                    let sw = self.text_width(sp.style.kind, &sp.text, sp.style.size);
                    let pg = self.pages.last_mut().unwrap();
                    if let Some(href) = &sp.style.href {
                        if let Some(target) = parse_href(href) {
                            pg.links.push(PageLink { rect: [tx, text_top, tx + sw, text_bot], target });
                        }
                    }
                    pg.items.push(Item::Text { x: tx, baseline, top: text_top, bottom: text_bot, width: sw, text: sp.text.clone(), style: sp.style.clone() });
                    tx += sw;
                }
                cx += cw;
            }
            self.y += row_h;
        }
    }

    fn render_svg(&mut self, svg_attrs: &str, svg_classes: &[String], css_w: Option<f32>, body: &str) -> f32 {
        self.flush_line(false);
        self.add_gap(6.0);
        let attrs = parse_attrs(svg_attrs);
        let attr = |k: &str| attrs.iter().find(|(ak, _)| ak == k).map(|(_, v)| v.as_str());
        let parse_len = |s: &str| -> Option<f32> {
            let t = s.trim().trim_end_matches("px").trim_end_matches("pt");
            t.parse::<f32>().ok()
        };
        let vb = attr("viewbox").and_then(|v| {
            let nums: Vec<f32> = v.split(|c: char| c.is_whitespace() || c == ',').filter_map(|x| x.parse::<f32>().ok()).collect();
            (nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0).then(|| (nums[0], nums[1], nums[2], nums[3]))
        });
        let w_attr = attr("width").and_then(parse_len).or(css_w);
        let h_attr = attr("height").and_then(parse_len);
        let (vb_x, vb_y, vb_w, vb_h) = vb.unwrap_or((0.0, 0.0, w_attr.unwrap_or(300.0).max(1.0), h_attr.unwrap_or(160.0).max(1.0)));
        let avail_w = (self.max_x() - self.start_x()).max(60.0);
        let target_w = w_attr.unwrap_or(vb_w).min(avail_w).max(20.0);
        let target_h = (target_w * (vb_h / vb_w.max(1.0))).min(PAGE_H as f32 - MARGIN_Y * 2.0 - 16.0).max(10.0);
        let sc = (target_w / vb_w).min(target_h / vb_h);
        self.ensure_page(target_h + 6.0);
        let ox = self.start_x() - vb_x * sc;
        let oy = self.y - vb_y * sc;
        let xf = Transform::from_row(sc, 0.0, 0.0, sc, ox, oy);

        let text_css = self.resolve_css("text", &[], Some(("svg", svg_classes)));
        let base_font_sz = text_css.font_size_raw.unwrap_or(12.0).clamp(4.0, 72.0);

        #[derive(Clone)]
        struct SvgPaint {
            fill: Option<u32>,
            stroke: Option<u32>,
            sw: f32,
            font_sz: f32,
            xf: Transform,
            dash: Option<Vec<f32>>,
            dash_off: f32,
        }
        let mut stack = vec![SvgPaint {
            fill: Some(0x000000),
            stroke: None,
            sw: 1.0,
            font_sz: base_font_sz,
            xf: Transform::identity(),
            dash: None,
            dash_off: 0.0,
        }];
        let mut items_out: Vec<Item> = Vec::new();
        let mut i = 0;
        let b = body.as_bytes();
        while i < b.len() {
            let Some(lt) = body[i..].find('<') else { break };
            i += lt;
            if body[i..].starts_with("<!--") {
                i = body[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(b.len());
                continue;
            }
            let Some(end) = find_tag_end(&body[i + 1..]) else { break };
            let raw = body[i + 1..i + 1 + end].trim();
            i += 1 + end + 1;
            if raw.is_empty() {
                continue;
            }
            if raw.starts_with('/') {
                let tag = raw[1..].trim().to_ascii_lowercase();
                if tag == "g" && stack.len() > 1 {
                    stack.pop();
                }
                continue;
            }
            let self_close = raw.ends_with('/');
            let (tag, attr_s) = split_tag(raw.trim_end_matches('/').trim());
            let ea = parse_attrs(attr_s);
            let ea_get = |k: &str| ea.iter().find(|(ak, _)| ak == k).map(|(_, v)| v.as_str());
            let mut st = stack.last().unwrap().clone();
            if let Some(f) = ea_get("fill") {
                st.fill = if f.eq_ignore_ascii_case("none") { None } else { parse_css_color(f).or(st.fill) };
            }
            if let Some(s) = ea_get("stroke") {
                st.stroke = if s.eq_ignore_ascii_case("none") { None } else { parse_css_color(s).or(st.stroke) };
            }
            if let Some(sw) = ea_get("stroke-width").and_then(parse_len) {
                st.sw = sw.max(0.25);
            }
            if let Some(da) = ea_get("stroke-dasharray") {
                st.dash = parse_svg_dasharray(da);
            }
            if let Some(off) = ea_get("stroke-dashoffset").and_then(parse_len) {
                st.dash_off = off;
            }
            if let Some(tr) = ea_get("transform") {
                st.xf = st.xf.pre_concat(parse_svg_transform(tr));
            }
            if let Some(fs) = ea_get("font-size").and_then(parse_len) {
                st.font_sz = fs.clamp(4.0, 72.0);
            }
            if let Some(css) = ea_get("style") {
                let mut tmp = Style::default();
                let mut al = Align::Left;
                apply_inline_css(css, &mut tmp, &mut al);
                if tmp.color != TEXT_COLOR {
                    st.fill = Some(tmp.color);
                }
            }
            if tag == "g" {
                if !self_close {
                    stack.push(st);
                }
                continue;
            }
            let num = |k: &str, def: f32| ea_get(k).and_then(parse_len).unwrap_or(def);
            if tag == "text" {
                let tx = num("x", 0.0);
                let ty = num("y", 0.0);
                let content = if !self_close {
                    if let Some(close) = find_ci(&body[i..], "</text>") {
                        let t = decode_entities(&strip_tags(&body[i..i + close]));
                        i += close + 7;
                        t
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };
                let t = content.trim();
                if !t.is_empty() {
                    let sz = (st.font_sz * sc).clamp(6.0, 32.0);
                    let w = self.text_width(FaceKind::Reg, t, sz);
                    let px = match ea_get("text-anchor") {
                        Some("middle") => ox + tx * sc - w * 0.5,
                        Some("end") => ox + tx * sc - w,
                        _ => ox + tx * sc,
                    };
                    let base = oy + ty * sc;
                    let color = st.fill.unwrap_or(TEXT_COLOR);
                    items_out.push(Item::Text {
                        x: px,
                        baseline: base,
                        top: base - sz,
                        bottom: base + sz * 0.3,
                        width: w,
                        text: t.to_string(),
                        style: Style { kind: FaceKind::Reg, size: sz, color, ..Style::default() },
                    });
                }
                continue;
            }
            let mut pb = PathBuilder::new();
            match tag.as_str() {
                "rect" => {
                    if let Some(r) = SkRect::from_xywh(num("x", 0.0), num("y", 0.0), num("width", 0.0), num("height", 0.0)) {
                        pb.push_rect(r);
                    }
                }
                "circle" => {
                    pb.push_circle(num("cx", 0.0), num("cy", 0.0), num("r", 0.0));
                }
                "ellipse" => {
                    let (cx, cy, rx, ry) = (num("cx", 0.0), num("cy", 0.0), num("rx", 0.0), num("ry", 0.0));
                    if let Some(r) = SkRect::from_ltrb(cx - rx, cy - ry, cx + rx, cy + ry) {
                        pb.push_oval(r);
                    }
                }
                "line" => {
                    pb.move_to(num("x1", 0.0), num("y1", 0.0));
                    pb.line_to(num("x2", 0.0), num("y2", 0.0));
                }
                "polyline" | "polygon" => {
                    if let Some(pts) = ea_get("points") {
                        let nums: Vec<f32> = pts.split(|c: char| c.is_whitespace() || c == ',').filter_map(|x| x.parse::<f32>().ok()).collect();
                        for (idx, p) in nums.chunks_exact(2).enumerate() {
                            if idx == 0 { pb.move_to(p[0], p[1]); } else { pb.line_to(p[0], p[1]); }
                        }
                        if tag == "polygon" && nums.len() >= 4 {
                            pb.close();
                        }
                    }
                }
                "path" => {
                    if let Some(d) = ea_get("d") {
                        parse_svg_path(d, &mut pb);
                    }
                }
                _ => {}
            }
            let full_xf = xf.pre_concat(st.xf);
            if let Some(path) = pb.finish().and_then(|p| p.transform(full_xf)) {
                let b = path.bounds();
                let pad = st.sw * sc;
                let bounds = [b.left() - pad, b.top() - pad, b.right() + pad, b.bottom() + pad];
                let fill = if tag == "line" || tag == "polyline" { None } else { st.fill };
                let dash = st.dash.as_ref().map(|arr| (arr.iter().map(|&v| v * sc).collect(), st.dash_off * sc));
                let stroke = st.stroke.map(|c| (c, st.sw * sc, dash));
                if fill.is_some() || stroke.is_some() {
                    items_out.push(Item::Path { path, bounds, fill, stroke });
                }
            }
        }
        let pg = self.pages.last_mut().unwrap();
        pg.items.extend(items_out);
        self.y += target_h + 6.0;
        target_w
    }

    fn resolve_css(&self, tag: &str, classes: &[String], extra_parent: Option<(&str, &[String])>) -> CssDecl {
        let mut matched: Vec<((u16, u16), usize, &CssDecl)> = Vec::new();
        for (idx, rule) in self.css_rules.iter().enumerate() {
            if matches_rule(&rule.parts, tag, classes, &self.tag_stack, extra_parent) {
                matched.push((rule.spec, idx, &rule.decl));
            }
        }
        matched.sort_by_key(|&(spec, idx, _)| (spec, idx));
        let mut out = CssDecl::default();
        for (_, _, decl) in matched {
            out.merge(decl);
        }
        out
    }
}

fn matches_part(part: &SelPart, tag: &str, classes: &[String]) -> bool {
    match part {
        SelPart::Tag(t) => t == tag,
        SelPart::Class(c) => classes.iter().any(|x| x == c),
    }
}

fn matches_rule(parts: &[SelPart], tag: &str, classes: &[String], stack: &[TagFrame], extra_parent: Option<(&str, &[String])>) -> bool {
    let Some(last) = parts.last() else { return false };
    if !matches_part(last, tag, classes) {
        return false;
    }
    let mut pi = parts.len() - 1;
    if pi == 0 {
        return true;
    }
    if let Some((pt, pc)) = extra_parent {
        if matches_part(&parts[pi - 1], pt, pc) {
            pi -= 1;
            if pi == 0 {
                return true;
            }
        }
    }
    for frame in stack.iter().rev() {
        if matches_part(&parts[pi - 1], &frame.name, &frame.classes) {
            pi -= 1;
            if pi == 0 {
                return true;
            }
        }
    }
    false
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radii: [f32; 4]) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let max_r = (w * 0.5).min(h * 0.5);
    let [tl, tr, br, bl] = radii.map(|r| r.clamp(0.0, max_r));
    let mut pb = PathBuilder::new();
    if tl <= 0.1 && tr <= 0.1 && br <= 0.1 && bl <= 0.1 {
        if let Some(r) = SkRect::from_xywh(x, y, w, h) {
            pb.push_rect(r);
        }
        return pb.finish();
    }
    pb.move_to(x + tl, y);
    pb.line_to(x + w - tr, y);
    if tr > 0.1 { pb.quad_to(x + w, y, x + w, y + tr); }
    pb.line_to(x + w, y + h - br);
    if br > 0.1 { pb.quad_to(x + w, y + h, x + w - br, y + h); }
    pb.line_to(x + bl, y + h);
    if bl > 0.1 { pb.quad_to(x, y + h, x, y + h - bl); }
    pb.line_to(x, y + tl);
    if tl > 0.1 { pb.quad_to(x, y, x + tl, y); }
    pb.close();
    pb.finish()
}

fn shift_page_items(pg: &mut HtmlPage, dx: f32, dy: f32) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    shift_items(&mut pg.items, dx, dy);
    for l in &mut pg.links {
        l.rect[0] += dx; l.rect[1] += dy; l.rect[2] += dx; l.rect[3] += dy;
    }
}

fn shift_items(items: &mut [Item], dx: f32, dy: f32) {
    let xf = Transform::from_translate(dx, dy);
    for item in items {
        match item {
            Item::Rect { r, .. } => {
                r[0] += dx; r[1] += dy; r[2] += dx; r[3] += dy;
            }
            Item::Path { path, bounds, .. } => {
                if let Some(p) = path.clone().transform(xf) {
                    *path = p;
                }
                bounds[0] += dx; bounds[1] += dy; bounds[2] += dx; bounds[3] += dy;
            }
            Item::Text { x, baseline, top, bottom, .. } => {
                *x += dx; *baseline += dy; *top += dy; *bottom += dy;
            }
        }
    }
}

// ---------- page packing: a plain little endian byte layout, then deflate ----------

fn pack_items(items: &[Item]) -> Vec<u8> {
    let mut w = Vec::new();
    let f = |w: &mut Vec<u8>, v: f32| w.extend_from_slice(&v.to_le_bytes());
    let u = |w: &mut Vec<u8>, v: u32| w.extend_from_slice(&v.to_le_bytes());
    let opt = |w: &mut Vec<u8>, v: Option<u32>| match v {
        Some(c) => { w.push(1); u(w, c) }
        None => w.push(0),
    };
    let s = |w: &mut Vec<u8>, t: &str| { u(w, t.len() as u32); w.extend_from_slice(t.as_bytes()) };
    for item in items {
        match item {
            Item::Rect { r, color } => {
                w.push(0);
                r.iter().for_each(|&v| f(&mut w, v));
                u(&mut w, *color);
            }
            Item::Path { path, bounds, fill, stroke } => {
                w.push(1);
                bounds.iter().for_each(|&v| f(&mut w, v));
                opt(&mut w, *fill);
                match stroke {
                    Some((c, sw, dash)) => {
                        w.push(1);
                        u(&mut w, *c);
                        f(&mut w, *sw);
                        match dash {
                            Some((arr, off)) => {
                                w.push(1);
                                u(&mut w, arr.len() as u32);
                                arr.iter().for_each(|&v| f(&mut w, v));
                                f(&mut w, *off);
                            }
                            None => w.push(0),
                        }
                    }
                    None => w.push(0),
                }
                let segs: Vec<PathSegment> = path.segments().collect();
                u(&mut w, segs.len() as u32);
                for seg in segs {
                    let pts: &[tiny_skia::Point] = match &seg {
                        PathSegment::MoveTo(p) => { w.push(0); std::slice::from_ref(p) }
                        PathSegment::LineTo(p) => { w.push(1); std::slice::from_ref(p) }
                        PathSegment::QuadTo(a, b) => { w.push(2); f(&mut w, a.x); f(&mut w, a.y); std::slice::from_ref(b) }
                        PathSegment::CubicTo(a, b, c) => {
                            w.push(3);
                            for q in [a, b] { f(&mut w, q.x); f(&mut w, q.y); }
                            std::slice::from_ref(c)
                        }
                        PathSegment::Close => { w.push(4); &[] }
                    };
                    for q in pts { f(&mut w, q.x); f(&mut w, q.y); }
                }
            }
            Item::Text { x, baseline, top, bottom, width, text, style } => {
                w.push(2);
                for v in [*x, *baseline, *top, *bottom, *width, style.size] { f(&mut w, v); }
                w.push(style.kind as u8 | (style.underline as u8) << 4 | (style.strike as u8) << 5);
                u(&mut w, style.color);
                opt(&mut w, style.bg);
                match &style.href {
                    Some(h) => { w.push(1); s(&mut w, h) }
                    None => w.push(0),
                }
                s(&mut w, text);
            }
        }
    }
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    // writing to a Vec cannot fail
    let _ = enc.write_all(&w);
    enc.finish().unwrap_or_default()
}

struct Rd<'a>(&'a [u8]);

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n { return None }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn b(&mut self) -> Option<u8> { self.take(1).map(|a| a[0]) }
    fn u(&mut self) -> Option<u32> { self.take(4).map(|a| u32::from_le_bytes([a[0], a[1], a[2], a[3]])) }
    fn f(&mut self) -> Option<f32> { self.u().map(f32::from_bits) }
    fn f4(&mut self) -> Option<[f32; 4]> { Some([self.f()?, self.f()?, self.f()?, self.f()?]) }
    fn opt(&mut self) -> Option<Option<u32>> { if self.b()? == 1 { Some(Some(self.u()?)) } else { Some(None) } }
    fn s(&mut self) -> Option<String> { let n = self.u()? as usize; Some(String::from_utf8_lossy(self.take(n)?).into_owned()) }
}

/// Inverse of pack_items. A damaged block yields the items read so far, never a panic.
fn unpack_items(packed: &[u8]) -> Vec<Item> {
    let mut raw = Vec::new();
    if flate2::read::DeflateDecoder::new(packed).read_to_end(&mut raw).is_err() {
        return Vec::new();
    }
    let mut r = Rd(&raw);
    let mut out = Vec::new();
    while let Some(tag) = r.b() {
        let item = match tag {
            0 => (|| Some(Item::Rect { r: r.f4()?, color: r.u()? }))(),
            1 => (|| {
                let bounds = r.f4()?;
                let fill = r.opt()?;
                let stroke = if r.b()? == 1 {
                    let (c, sw) = (r.u()?, r.f()?);
                    let dash = if r.b()? == 1 {
                        let n = r.u()? as usize;
                        let arr = (0..n).map(|_| r.f()).collect::<Option<Vec<f32>>>()?;
                        Some((arr, r.f()?))
                    } else {
                        None
                    };
                    Some((c, sw, dash))
                } else {
                    None
                };
                let mut pb = PathBuilder::new();
                for _ in 0..r.u()? {
                    match r.b()? {
                        0 => pb.move_to(r.f()?, r.f()?),
                        1 => pb.line_to(r.f()?, r.f()?),
                        2 => pb.quad_to(r.f()?, r.f()?, r.f()?, r.f()?),
                        3 => pb.cubic_to(r.f()?, r.f()?, r.f()?, r.f()?, r.f()?, r.f()?),
                        _ => pb.close(),
                    }
                }
                Some(Item::Path { path: pb.finish()?, bounds, fill, stroke })
            })(),
            _ => (|| {
                let [x, baseline, top, bottom] = r.f4()?;
                let (width, size) = (r.f()?, r.f()?);
                let flags = r.b()?;
                let kind = [FaceKind::Reg, FaceKind::Bold, FaceKind::Italic, FaceKind::Mono].get((flags & 7) as usize).copied().unwrap_or(FaceKind::Sym);
                let color = r.u()?;
                let bg = r.opt()?;
                let href = if r.b()? == 1 { Some(r.s()?) } else { None };
                let style = Style { kind, size, color, bg, underline: flags & 16 != 0, strike: flags & 32 != 0, href };
                Some(Item::Text { x, baseline, top, bottom, width, text: r.s()?, style })
            })(),
        };
        match item {
            Some(i) => out.push(i),
            None => break,
        }
    }
    out
}

fn parse_svg_transform(s: &str) -> Transform {
    let mut xf = Transform::identity();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let Some(lp) = rest.find('(') else { break };
        let Some(rp) = rest[lp + 1..].find(')') else { break };
        let op = rest[..lp].trim().to_ascii_lowercase();
        let args: Vec<f32> = rest[lp + 1..lp + 1 + rp]
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter_map(|x| x.parse::<f32>().ok())
            .collect();
        let t = match (op.as_str(), args.as_slice()) {
            ("rotate", [deg]) => Transform::from_rotate(*deg),
            ("rotate", [deg, cx, cy, ..]) => Transform::from_rotate_at(*deg, *cx, *cy),
            ("translate", [tx]) => Transform::from_translate(*tx, 0.0),
            ("translate", [tx, ty, ..]) => Transform::from_translate(*tx, *ty),
            ("scale", [sx]) => Transform::from_scale(*sx, *sx),
            ("scale", [sx, sy, ..]) => Transform::from_scale(*sx, *sy),
            _ => Transform::identity(),
        };
        xf = xf.pre_concat(t);
        rest = rest[lp + 1 + rp + 1..].trim_start();
    }
    xf
}

fn parse_svg_dasharray(s: &str) -> Option<Vec<f32>> {
    if s.trim().eq_ignore_ascii_case("none") {
        return None;
    }
    let mut nums: Vec<f32> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|x| x.parse::<f32>().ok())
        .filter(|x| x.is_finite() && *x >= 0.0)
        .collect();
    if nums.is_empty() {
        return None;
    }
    if nums.len() % 2 == 1 {
        let copy = nums.clone();
        nums.extend(copy);
    }
    if nums.iter().all(|&v| v == 0.0) {
        return None;
    }
    Some(nums)
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn parse_svg_path(d: &str, pb: &mut PathBuilder) {
    let mut tokens: Vec<&str> = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
        } else if b.is_ascii_alphabetic() {
            tokens.push(&d[i..i + 1]);
            i += 1;
        } else {
            let start = i;
            if b == b'-' || b == b'+' {
                i += 1;
            }
            let mut dot = false;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || (bytes[i] == b'.' && !dot)) {
                if bytes[i] == b'.' {
                    dot = true;
                }
                i += 1;
            }
            if i > start {
                tokens.push(&d[start..i]);
            } else {
                i += 1;
            }
        }
    }
    let mut ti = 0;
    let mut cmd = b'M';
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let next_f = |ti: &mut usize| -> Option<f32> {
        let t = tokens.get(*ti)?;
        if t.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        *ti += 1;
        t.parse::<f32>().ok()
    };
    while ti < tokens.len() {
        if let Some(b) = tokens[ti].bytes().next().filter(|b| b.is_ascii_alphabetic()) {
            cmd = b;
            ti += 1;
            if cmd == b'Z' || cmd == b'z' {
                pb.close();
                cx = sx;
                cy = sy;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let (Some(x), Some(y)) = (next_f(&mut ti), next_f(&mut ti)) else { break };
                cx = if rel { cx + x } else { x };
                cy = if rel { cy + y } else { y };
                sx = cx;
                sy = cy;
                pb.move_to(cx, cy);
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                let (Some(x), Some(y)) = (next_f(&mut ti), next_f(&mut ti)) else { break };
                cx = if rel { cx + x } else { x };
                cy = if rel { cy + y } else { y };
                pb.line_to(cx, cy);
            }
            b'H' => {
                let Some(x) = next_f(&mut ti) else { break };
                cx = if rel { cx + x } else { x };
                pb.line_to(cx, cy);
            }
            b'V' => {
                let Some(y) = next_f(&mut ti) else { break };
                cy = if rel { cy + y } else { y };
                pb.line_to(cx, cy);
            }
            b'Q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (next_f(&mut ti), next_f(&mut ti), next_f(&mut ti), next_f(&mut ti)) else { break };
                let (ax1, ay1) = if rel { (cx + x1, cy + y1) } else { (x1, y1) };
                cx = if rel { cx + x } else { x };
                cy = if rel { cy + y } else { y };
                pb.quad_to(ax1, ay1, cx, cy);
            }
            b'C' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) =
                    (next_f(&mut ti), next_f(&mut ti), next_f(&mut ti), next_f(&mut ti), next_f(&mut ti), next_f(&mut ti))
                else {
                    break;
                };
                let (ax1, ay1) = if rel { (cx + x1, cy + y1) } else { (x1, y1) };
                let (ax2, ay2) = if rel { (cx + x2, cy + y2) } else { (x2, y2) };
                cx = if rel { cx + x } else { x };
                cy = if rel { cy + y } else { y };
                pb.cubic_to(ax1, ay1, ax2, ay2, cx, cy);
            }
            _ => break,
        }
    }
}

fn split_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        cur.push(ch);
        if ch == ' ' {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub(crate) fn find_ci(hay: &str, needle_lower: &str) -> Option<usize> {
    let nb = needle_lower.as_bytes();
    hay.as_bytes().windows(nb.len()).position(|w| w.eq_ignore_ascii_case(nb))
}

pub(crate) fn find_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, &b) in s.as_bytes().iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

fn split_tag(s: &str) -> (String, &str) {
    let end = s.find(|c: char| c.is_whitespace()).unwrap_or(s.len());
    (s[..end].to_ascii_lowercase(), s[end..].trim())
}

fn parse_attrs(mut s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    while !s.is_empty() {
        s = s.trim_start();
        let Some(eq) = s.find('=') else { break };
        let key = s[..eq].trim().to_ascii_lowercase();
        if key.is_empty() || key.contains(char::is_whitespace) {
            if let Some(sp) = s.find(char::is_whitespace) { s = &s[sp..]; continue; } else { break; }
        }
        s = s[eq + 1..].trim_start();
        let val = if let Some(q) = s.chars().next().filter(|&c| c == '"' || c == '\'') {
            let rest = &s[1..];
            let end = rest.find(q).unwrap_or(rest.len());
            let v = decode_entities(&rest[..end]);
            s = if end < rest.len() { &rest[end + 1..] } else { "" };
            v
        } else {
            let end = s.find(char::is_whitespace).unwrap_or(s.len());
            let v = decode_entities(&s[..end]);
            s = &s[end..];
            v
        };
        out.push((key, val));
    }
    out
}

fn parse_stylesheet(css: &str) -> Vec<CssRule> {
    // Strip /* ... */ comments safely before scanning rules.
    let mut clean = String::with_capacity(css.len());
    let mut i = 0;
    while i < css.len() {
        if css[i..].starts_with("/*") {
            match css[i + 2..].find("*/") {
                Some(end) => {
                    i += 2 + end + 2;
                    clean.push(' ');
                }
                None => break,
            }
        } else {
            let ch = css[i..].chars().next().unwrap();
            clean.push(ch);
            i += ch.len_utf8();
        }
    }

    let mut rules = Vec::new();
    let b = clean.as_bytes();
    let mut p = 0;
    while p < b.len() {
        while p < b.len() && (b[p].is_ascii_whitespace() || b[p] == b';' || b[p] == b'}') {
            p += 1;
        }
        if p >= b.len() {
            break;
        }
        if b[p] == b'@' {
            // Skip @media/@keyframes/@import safely by balancing braces or stopping at `;`.
            let mut depth = 0usize;
            let mut quote: Option<u8> = None;
            while p < b.len() {
                let c = b[p];
                p += 1;
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == b'"' || c == b'\'' => quote = Some(c),
                    None if c == b'{' => depth += 1,
                    None if c == b'}' => {
                        if depth <= 1 {
                            break;
                        }
                        depth -= 1;
                    }
                    None if c == b';' && depth == 0 => break,
                    _ => {}
                }
            }
            continue;
        }
        let sel_start = p;
        let mut quote: Option<u8> = None;
        while p < b.len() {
            let c = b[p];
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if c == b'"' || c == b'\'' => quote = Some(c),
                None if c == b'{' => break,
                _ => {}
            }
            p += 1;
        }
        if p >= b.len() {
            break;
        }
        let sel_str = &clean[sel_start..p];
        p += 1; // skip '{'
        let decl_start = p;
        let mut depth = 1usize;
        let mut quote: Option<u8> = None;
        while p < b.len() && depth > 0 {
            let c = b[p];
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if c == b'"' || c == b'\'' => quote = Some(c),
                None if c == b'{' => depth += 1,
                None if c == b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            p += 1;
        }
        let decl_str = &clean[decl_start..p];
        if p < b.len() && b[p] == b'}' {
            p += 1;
        }
        let decl = parse_css_decls(decl_str);
        if decl.is_empty() {
            continue;
        }
        for alt in sel_str.split(',') {
            if let Some((parts, spec)) = parse_simple_selector(alt) {
                rules.push(CssRule { parts, spec, decl: decl.clone() });
            }
        }
    }
    rules
}

fn parse_simple_selector(sel: &str) -> Option<(Vec<SelPart>, (u16, u16))> {
    let mut parts = Vec::new();
    let mut classes = 0u16;
    let mut tags = 0u16;
    for tok in sel.split_whitespace() {
        let valid_ident = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
        if let Some(cls) = tok.strip_prefix('.') {
            if !valid_ident(cls) {
                return None;
            }
            parts.push(SelPart::Class(cls.to_ascii_lowercase()));
            classes = classes.saturating_add(1);
        } else {
            if !valid_ident(tok) {
                return None;
            }
            parts.push(SelPart::Tag(tok.to_ascii_lowercase()));
            tags = tags.saturating_add(1);
        }
    }
    if parts.is_empty() { None } else { Some((parts, (classes, tags))) }
}

fn parse_css_len(s: &str) -> Option<f32> {
    let t = s.trim().to_ascii_lowercase();
    if t == "0" {
        return Some(0.0);
    }
    if let Some(n) = t.strip_suffix("px").and_then(|x| x.trim().parse::<f32>().ok()) {
        return Some(n);
    }
    if let Some(n) = t.strip_suffix("pt").and_then(|x| x.trim().parse::<f32>().ok()) {
        return Some(n);
    }
    None
}

fn parse_four_lens(v: &str) -> Option<[f32; 4]> {
    let vals: Vec<f32> = v.split_whitespace().filter_map(parse_css_len).collect();
    match vals.as_slice() {
        [a] => Some([*a, *a, *a, *a]),
        [a, b] => Some([*a, *b, *a, *b]),
        [a, b, c] => Some([*a, *b, *c, *b]),
        [a, b, c, d, ..] => Some([*a, *b, *c, *d]),
        _ => None,
    }
}

fn parse_css_decls(css: &str) -> CssDecl {
    let mut d = CssDecl::default();
    for decl in css.split(';') {
        let Some((k, v)) = decl.split_once(':') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim();
        match k.as_str() {
            "color" => if let Some(c) = parse_css_color(v) { d.color = Some(c); }
            "background" | "background-color" => if let Some(c) = parse_css_color(v) { d.bg = Some(c); }
            "font-weight" => {
                if v.eq_ignore_ascii_case("bold") || v.parse::<u32>().is_ok_and(|w| w >= 600) {
                    d.bold = Some(true);
                } else if v.eq_ignore_ascii_case("normal") || v.parse::<u32>().is_ok_and(|w| w < 600) {
                    d.bold = Some(false);
                }
            }
            "font-style" => if v.eq_ignore_ascii_case("italic") { d.italic = Some(true); }
            "text-decoration" => {
                let vl = v.to_ascii_lowercase();
                if vl.contains("underline") { d.underline = Some(true); }
                if vl.contains("line-through") { d.strike = Some(true); }
            }
            "font-size" => {
                let vl = v.to_ascii_lowercase();
                if let Some(px) = vl.strip_suffix("px").and_then(|n| n.trim().parse::<f32>().ok()) {
                    d.font_size_pt = Some((px * 0.75).clamp(7.0, 48.0));
                    d.font_size_raw = Some(px.clamp(4.0, 72.0));
                } else if let Some(pt) = vl.strip_suffix("pt").and_then(|n| n.trim().parse::<f32>().ok()) {
                    d.font_size_pt = Some(pt.clamp(7.0, 48.0));
                    d.font_size_raw = Some(pt.clamp(4.0, 72.0));
                }
            }
            "text-align" => match v.to_ascii_lowercase().as_str() {
                "center" => d.align = Some(Align::Center),
                "right" => d.align = Some(Align::Right),
                "left" => d.align = Some(Align::Left),
                _ => {}
            },
            "display" => match v.to_ascii_lowercase().as_str() {
                "block" => d.display = Some(Display::Block),
                "inline-block" => d.display = Some(Display::InlineBlock),
                "flex" => d.display = Some(Display::Flex),
                "grid" => d.display = Some(Display::Grid),
                _ => {}
            },
            "list-style" | "list-style-type" => if v.eq_ignore_ascii_case("none") { d.list_none = Some(true); }
            "white-space" => if v.eq_ignore_ascii_case("nowrap") { d.nowrap = Some(true); }
            "border" => {
                let parts: Vec<&str> = v.split_whitespace().collect();
                if parts.iter().any(|p| p.eq_ignore_ascii_case("solid")) {
                    let w = parts.iter().find_map(|p| parse_css_len(p)).unwrap_or(1.0).max(0.5);
                    if let Some(c) = parts.iter().rev().find_map(|p| parse_css_color(p)) {
                        d.border = Some((c, w));
                    }
                }
            }
            "border-radius" => if let Some(r) = parse_four_lens(v) { d.radii = Some(r); }
            "padding" => if let Some(p) = parse_four_lens(v) { d.pad = p.map(Some); }
            "padding-top" => if let Some(n) = parse_css_len(v) { d.pad[0] = Some(n); }
            "padding-right" => if let Some(n) = parse_css_len(v) { d.pad[1] = Some(n); }
            "padding-bottom" => if let Some(n) = parse_css_len(v) { d.pad[2] = Some(n); }
            "padding-left" => if let Some(n) = parse_css_len(v) { d.pad[3] = Some(n); }
            "margin" => if let Some(m) = parse_four_lens(v) { d.margin = m.map(Some); }
            "margin-top" => if let Some(n) = parse_css_len(v) { d.margin[0] = Some(n); }
            "margin-right" => if let Some(n) = parse_css_len(v) { d.margin[1] = Some(n); }
            "margin-bottom" => if let Some(n) = parse_css_len(v) { d.margin[2] = Some(n); }
            "margin-left" => if let Some(n) = parse_css_len(v) { d.margin[3] = Some(n); }
            "width" => {
                let vl = v.to_ascii_lowercase();
                if let Some(pct) = vl.strip_suffix('%').and_then(|n| n.trim().parse::<f32>().ok()) {
                    d.width = Some(CssLen::Pct(pct));
                } else if let Some(px) = parse_css_len(v) {
                    d.width = Some(CssLen::Px(px));
                }
            }
            "height" => if let Some(h) = parse_css_len(v) { d.height = Some(h); }
            "gap" => if let Some(g) = parse_css_len(v) { d.gap = Some(g); }
            "grid-template-columns" => {
                let vl = v.to_ascii_lowercase();
                if vl.starts_with("repeat(auto-fit") || vl.starts_with("repeat(auto-fill") {
                    if let Some(idx) = vl.find("minmax(") {
                        let rest = &vl[idx + 7..];
                        let end = rest.find(|c: char| c == ',' || c == ')').unwrap_or(rest.len());
                        if let Some(n) = parse_css_len(&rest[..end]).filter(|&n| n >= 60.0) {
                            d.grid_min_col = Some(n);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    d
}

fn apply_css_to_style(d: &CssDecl, st: &mut Style, align: &mut Align, allow_bg: bool, allow_align: bool) {
    if let Some(c) = d.color {
        let sum = ((c >> 16) & 0xFF) + ((c >> 8) & 0xFF) + (c & 0xFF);
        // Ignore very light text colors (intended for dark backgrounds we don't paint) on a white page.
        if !(sum > 540 && st.bg.is_none() && d.bg.is_none()) {
            st.color = c;
        }
    }
    if allow_bg {
        if let Some(bg) = d.bg { st.bg = Some(bg); }
    }
    if let Some(b) = d.bold {
        st.kind = if b { FaceKind::Bold } else if st.kind == FaceKind::Bold { FaceKind::Reg } else { st.kind };
    }
    if d.italic == Some(true) && st.kind != FaceKind::Bold { st.kind = FaceKind::Italic; }
    if d.underline == Some(true) { st.underline = true; }
    if d.strike == Some(true) { st.strike = true; }
    if let Some(sz) = d.font_size_pt { st.size = sz; }
    if allow_align {
        if let Some(al) = d.align { *align = al; }
    }
}

fn apply_inline_css(css: &str, st: &mut Style, align: &mut Align) {
    for decl in css.split(';') {
        let Some((k, v)) = decl.split_once(':') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim();
        match k.as_str() {
            "color" => if let Some(c) = parse_css_color(v) { st.color = c; }
            "background" | "background-color" => if let Some(c) = parse_css_color(v) { st.bg = Some(c); }
            "font-weight" => if v.eq_ignore_ascii_case("bold") || v.parse::<u32>().is_ok_and(|w| w >= 600) { st.kind = FaceKind::Bold; }
            "font-style" => if v.eq_ignore_ascii_case("italic") && st.kind != FaceKind::Bold { st.kind = FaceKind::Italic; }
            "text-decoration" => {
                let vl = v.to_ascii_lowercase();
                if vl.contains("underline") { st.underline = true; }
                if vl.contains("line-through") { st.strike = true; }
            }
            "font-size" => {
                let vl = v.to_ascii_lowercase();
                if let Some(px) = vl.strip_suffix("px").and_then(|n| n.trim().parse::<f32>().ok()) {
                    st.size = (px * 0.75).clamp(7.0, 48.0);
                } else if let Some(pt) = vl.strip_suffix("pt").and_then(|n| n.trim().parse::<f32>().ok()) {
                    st.size = pt.clamp(7.0, 48.0);
                }
            }
            "text-align" => match v.to_ascii_lowercase().as_str() {
                "center" => *align = Align::Center,
                "right" => *align = Align::Right,
                "left" => *align = Align::Left,
                _ => {}
            },
            _ => {}
        }
    }
}

fn parse_css_color(v: &str) -> Option<u32> {
    let v = v.trim();
    if let Some(hex) = v.strip_prefix('#') {
        if hex.len() == 6 {
            return u32::from_str_radix(hex, 16).ok();
        }
        if hex.len() == 3 {
            let mut full = String::with_capacity(6);
            for ch in hex.chars() {
                full.push(ch);
                full.push(ch);
            }
            return u32::from_str_radix(&full, 16).ok();
        }
    }
    if let Some(inner) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let nums: Vec<u32> = inner.split(',').filter_map(|p| p.trim().parse::<u32>().ok()).collect();
        if nums.len() >= 3 {
            return Some((nums[0].min(255) << 16) | (nums[1].min(255) << 8) | nums[2].min(255));
        }
    }
    match v.to_ascii_lowercase().as_str() {
        "black" => Some(0x000000),
        "white" => Some(0xFFFFFF),
        "red" => Some(0xDC2626),
        "green" => Some(0x16A34A),
        "blue" => Some(0x2563EB),
        "yellow" => Some(0xCA8A04),
        "orange" => Some(0xEA580C),
        "gray" | "grey" => Some(0x6B7280),
        _ => None,
    }
}

pub fn parse_href(href: &str) -> Option<LinkTarget> {
    let h = href.trim();
    if h.is_empty() || h.to_ascii_lowercase().starts_with("javascript:") {
        return None;
    }
    if let Some(frag) = h.strip_prefix('#') {
        return Some(LinkTarget::Anchor(frag.to_string()));
    }
    let lower = h.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:") {
        return Some(LinkTarget::Uri(h.to_string()));
    }
    Some(LinkTarget::File(h.to_string(), None))
}

pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(amp) = s[i..].find('&') {
        out.push_str(&s[i..i + amp]);
        let rest = &s[i + amp + 1..];
        if let Some(semi) = rest.find(';').filter(|&p| p <= 10) {
            let ent = &rest[..semi];
            let ch = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('\u{2013}'),
                "mdash" => Some('\u{2014}'),
                "lsquo" => Some('\u{2018}'),
                "rsquo" => Some('\u{2019}'),
                "ldquo" => Some('\u{201C}'),
                "rdquo" => Some('\u{201D}'),
                "bull" => Some('\u{2022}'),
                "hellip" => Some('\u{2026}'),
                "copy" => Some('\u{00A9}'),
                "reg" => Some('\u{00AE}'),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = ch {
                out.push(c);
                i += amp + 1 + semi + 1;
                continue;
            }
        }
        out.push('&');
        i += amp + 1;
    }
    out.push_str(&s[i..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text;

    #[test]
    fn parses_title_entities_links_anchors_and_skips_scripts() {
        let html = r##"<!doctype html>
        <html>
        <head><title>Azaro &amp; Docs</title><style>body{color:red}</style><script>alert("no")</script></head>
        <body>
            <h1 id="top">Hello &lt;World&gt;</h1>
            <p>Visit <a href="https://azaro.org">Azaro</a> or <a href="#top">Back to top</a>.</p>
        </body>
        </html>"##;
        let doc = HtmlDoc::from_str(html);
        assert_eq!(doc.title, "Azaro & Docs");
        assert!(doc.anchor("top").is_some());
        let g = doc.extract_text(0);
        assert!(!text::find(&g, "hello <world>").is_empty());
        assert!(text::find(&g, "alert").is_empty());
        let links = doc.page_links(0);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].target, LinkTarget::Uri("https://azaro.org".into()));
        assert_eq!(links[1].target, LinkTarget::Anchor("top".into()));
    }

    #[test]
    fn long_text_cut_in_pieces_keeps_every_line() {
        for tag in ["pre", "p"] {
            let mut src = format!("<{tag}>");
            for i in 0..20000 {
                src.push_str(&format!("line{i} &amp; x\n"));
            }
            assert!(src.len() > TEXT_CHUNK * 3);
            let doc = HtmlDoc::from_str(&src);
            let got: String = (0..doc.page_count()).flat_map(|p| doc.extract_text(p)).map(|g| g.ch).filter(|c| !c.is_whitespace()).collect();
            let want: String = (0..20000).map(|i| format!("line{i}&x")).collect();
            assert!(got == want, "{tag}: text was lost or changed");
        }
    }

    #[test]
    fn packed_pages_round_trip_every_item_kind() {
        let src = r#"<blockquote>quote</blockquote><pre>code</pre><p><a href="https://azaro.org">link</a>
            <mark>marked</mark> <u>under</u> <s>struck</s> <b>bold</b> <i>it</i> <code>mono</code></p>
            <svg width="200" height="100"><circle cx="50" cy="50" r="40" fill="red" stroke="blue" stroke-dasharray="4 2"/>
            <path d="M10 10 Q 50 0 90 10 C 100 40 60 90 10 90 Z" fill="green"/><text x="10" y="20">label</text></svg>"#;
        let doc = HtmlDoc::from_str(src);
        let packed = doc.pages[0].packed.as_ref().expect("finished pages are packed");
        let items = unpack_items(packed);
        assert!(items.iter().any(|i| matches!(i, Item::Path { stroke: Some((_, _, Some(_))), .. })));
        assert!(items.iter().any(|i| matches!(i, Item::Text { style, .. } if style.href.is_some())));
        assert!(items.iter().any(|i| matches!(i, Item::Rect { .. })));
        // packing what was unpacked gives the same bytes back, so nothing is lost on the way
        assert_eq!(&pack_items(&items), packed);
    }

    #[test]
    fn renders_non_white_pixels_for_html_text() {
        let doc = HtmlDoc::from_str("<h1>Title</h1><p>Some visible paragraph text.</p>");
        let pm = doc.render_region(0, 1.5, 0, 0, 960, 400).unwrap();
        let dark = pm.pixels().iter().filter(|p| p.red() < 200 || p.green() < 200 || p.blue() < 200).count();
        assert!(dark > 50, "expected rendered text pixels, got {dark}");
    }

    #[test]
    fn renders_static_svg_charts_and_labels() {
        let html = r##"<svg width="200" height="100" viewBox="0 0 200 100">
            <rect x="10" y="20" width="30" height="70" fill="#2563eb"/>
            <polyline points="50,80 100,40 160,60" fill="none" stroke="#dc2626" stroke-width="3"/>
            <text x="10" y="15" font-size="12">Sales</text>
        </svg>"##;
        let doc = HtmlDoc::from_str(html);
        let pm = doc.render_region(0, 1.0, 0, 0, 640, 300).unwrap();
        let blue_px = pm.pixels().iter().filter(|p| p.blue() > 200 && p.red() < 80).count();
        let red_px = pm.pixels().iter().filter(|p| p.red() > 180 && p.blue() < 80).count();
        assert!(blue_px > 50 && red_px > 10, "expected svg rect & polyline pixels, got blue={blue_px}, red={red_px}");
        assert!(!text::find(&doc.extract_text(0), "sales").is_empty());
    }

    #[test]
    fn rotated_dashed_pie_slices_start_at_twelve_and_scale_once_at_two_zooms() {
        // 25% black slice from 12 to 3 o'clock, 75% light-grey slice from 3 to 12 o'clock.
        let circ = 2.0 * std::f32::consts::PI * 25.0;
        let q1 = circ * 0.25;
        let q3 = circ * 0.75;
        let html = format!(
            r#"<title>Zwake metrics</title><style>.pie{{display:flex;gap:16px;align-items:center}}.pie svg{{width:160px}}</style>
            <div class='pie'>
                <svg viewBox='0 0 100 100'>
                    <g transform='rotate(-90 50 50)'>
                        <circle r='25' cx='50' cy='50' fill='none' stroke='#000000' stroke-width='50' stroke-dasharray='{q1:.3} {circ:.3}' stroke-dashoffset='0'/>
                        <circle r='25' cx='50' cy='50' fill='none' stroke='#cccccc' stroke-width='50' stroke-dasharray='{q3:.3} {circ:.3}' stroke-dashoffset='-{q1:.3}'/>
                    </g>
                </svg>
                <ul><li>Legend</li></ul>
            </div>"#
        );
        let doc = HtmlDoc::from_str(&html);
        for zoom in [1.0f64, 2.0f64] {
            let w = (PAGE_W * zoom).ceil() as u32;
            let h = (400.0 * zoom).ceil() as u32;
            let pm = doc.render_region(0, zoom, 0, 0, w, h).unwrap();
            let px = |x_pt: f32, y_pt: f32| {
                let x = (x_pt * zoom as f32).round() as u32;
                let y = (y_pt * zoom as f32).round() as u32;
                pm.pixel(x, y).unwrap()
            };
            // SVG starts at (44, 42), 160x160 pt -> center at (124, 122).
            let center = px(124.0, 122.0);
            assert!(center.red() < 230, "center should not have a white hole at zoom {zoom}");
            // Top-right quadrant (1:30 o'clock): black slice.
            let tr = px(152.0, 94.0);
            assert!(tr.red() < 30 && tr.green() < 30 && tr.blue() < 30, "top-right should be black at zoom {zoom}, got {tr:?}");
            // Top-left quadrant (10:30 o'clock): light-grey slice, not black.
            let tl = px(96.0, 94.0);
            assert!(tl.red() > 160 && tl.red() < 230, "top-left should be grey at zoom {zoom}, got {tl:?}");
            // Gap to the right of the 160px pie (at x=212, y=122) must stay white (no spillover).
            let gap = px(212.0, 122.0);
            assert_eq!((gap.red(), gap.green(), gap.blue()), (255, 255, 255), "pie spilled at zoom {zoom}");
        }
    }

    #[test]
    fn stylesheet_handles_broken_css_at_rules_and_metrics_widgets() {
        let html = r#"<title>Zwake metrics</title><style>
            /* unclosed comment? no, closed */
            @media (max-width: 800px) { .tiles { display: block; } }
            .tiles { display: grid; gap: 16px; grid-template-columns: repeat(auto-fit, minmax(140px, 1fr)); }
            .tiles div, section { border: 1px solid #ccc; border-radius: 8px; padding: 12px; }
            strong { display: block; font-size: 26px; }
            ul { list-style: none; padding: 0; }
            i { display: inline-block; width: 12px; height: 12px; border: 1px solid #000; margin-right: 6px; }
            .bar { width: 100%; }
            .bar b { display: block; height: 12px; background: #000; border-radius: 0 4px 4px 0; }
            svg text { font-size: 11px; }
            a:hover { color: red; }
            input[type=range] { width: 999px; }
            .broken { color: #123456;
        </style>
        <div class='tiles'>
            <div><strong>42</strong>turns</div>
            <div><strong>$1.00</strong>cost</div>
            <div><strong>3</strong>users</div>
        </div>
        <section>
            <h2>Bars</h2>
            <ul><li><i style='background:#0000ff'></i>blue item</li></ul>
            <table><tr><th>alpha</th><td class='bar'><b style='width:50%'></b></td><td>10 s</td></tr></table>
        </section>"#;
        let doc = HtmlDoc::from_str(html);
        let g = doc.extract_text(0);
        // `list-style: none` removes the bullet character.
        assert!(!g.iter().any(|gl| gl.ch == '\u{2022}'), "bullet should be suppressed by list-style:none");
        let pm = doc.render_region(0, 1.0, 0, 0, 640, 450).unwrap();
        // Blue legend square `<i>` should render blue pixels.
        let blue = pm.pixels().iter().filter(|p| p.blue() > 200 && p.red() < 40).count();
        assert!(blue > 50, "expected blue swatch pixels, got {blue}");
        // Tiles should be laid out across columns (3 tiles on same row -> "turns" and "cost" share y).
        let turns_y = text::find(&g, "turns")[0][0][1];
        let cost_y = text::find(&g, "cost")[0][0][1];
        assert!((turns_y - cost_y).abs() < 2.0, "tiles should sit in the same row");

        // Unclosed comment / broken CSS must not hang or panic.
        let broken = HtmlDoc::from_str("<style>/* unterminated comment body{color:red}</style><p>Safe</p>");
        assert!(!text::find(&broken.extract_text(0), "safe").is_empty());
    }

    #[test]
    fn other_pages_ignore_page_styles_and_keep_code_readable() {
        let html = r##"<title>Lecture</title>
            <style>.two{display:grid;grid-template-columns:repeat(auto-fit,minmax(140px,1fr))}.two div{border:1px solid #ccc}p{color:#ffffff}</style>
            <div class="two"><div>left</div><div>right</div></div>
            <table><tr><th>name</th><td>a very long cell that has to wrap inside the page and never run off its right edge, however many words the lecture puts into this one single table cell</td></tr></table>
            <pre style="background:#111111;color:#ffffff">let x = 1;</pre>"##;
        let doc = HtmlDoc::from_str(html);
        let g = doc.extract_text(0);
        assert!(text::find(&g, "right")[0][0][1] > text::find(&g, "left")[0][0][1], "no columns from page styles");
        assert!(g.iter().all(|gl| gl.r[2] <= PAGE_W as f32 - MARGIN_X + 8.0), "table text stays on the page");
        let code = text::find(&g, "let x")[0][0];
        let pm = doc.render_region(0, 1.0, 0, 0, 640, 842).unwrap();
        let behind = pm.pixel(code[2] as u32 + 120, (code[1] + code[3]) as u32 / 2).unwrap();
        assert!(behind.red() < 60 || pm.pixels().iter().any(|p| p.red() == 0x11 && p.green() == 0x11), "white code keeps its dark background");
    }

    #[test]
    fn keeps_chart_titles_with_charts_and_splits_tall_blocks() {
        let mut filler = String::new();
        for i in 0..38 {
            filler.push_str(&format!("<p>Filler line {i} pushing down toward page bottom.</p>"));
        }
        // Bare h2 + svg (new format) and section-wrapped h2 + svg (old format) near page boundary.
        let html = format!(
            "<title>Zwake metrics</title>{filler}
            <h2 id='c1'>Chart One</h2>
            <svg width='400' viewBox='0 0 400 180'><rect x='0' y='0' width='400' height='180' fill='#000'/></svg>
            <section><h2 id='c2'>Chart Two</h2><p><a href='#c1'>Back</a></p><svg width='400' viewBox='0 0 400 180'><rect x='0' y='0' width='400' height='180' fill='#555'/></svg></section>"
        );
        let doc = HtmlDoc::from_str(&html);
        let (p1, _) = doc.anchor("c1").expect("anchor c1");
        let g_p1 = doc.extract_text(p1);
        assert!(!text::find(&g_p1, "chart one").is_empty(), "heading c1 must be on its anchor page");
        // Verify SVG rect is on the SAME page as "Chart One" (not orphaned on p1 - 1).
        let pm = doc.render_region(p1, 1.0, 0, 0, 640, 842).unwrap();
        let black_rect_px = pm.pixels().iter().filter(|p| p.red() == 0 && p.green() == 0 && p.blue() == 0).count();
        assert!(black_rect_px > 5000, "chart one svg must move onto page {p1} with its heading");

        // Block taller than a single page must split across pages without looping or blank pages.
        let mut tall = String::from("<title>Zwake metrics</title><section style='border:1px solid #ccc;padding:12px'><h2>Tall Section</h2>");
        for i in 0..70 {
            tall.push_str(&format!("<p>Tall paragraph line {i} inside a multi-page section.</p>"));
        }
        tall.push_str("</section>");
        let tall_doc = HtmlDoc::from_str(&tall);
        assert!(tall_doc.page_count() >= 2);
        for p in 0..tall_doc.page_count() {
            assert!(!tall_doc.extract_text(p).is_empty(), "page {p} must not be blank");
        }
    }
}
