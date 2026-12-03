//! Lightweight HTML viewer engine built from scratch (no JS, no browser engine).
//! Parses HTML into styled blocks/runs, paginates cleanly into 640x842 pt pages,
//! and supports band rendering, text extraction for search/copy, links, and anchors.

use crate::platform;
use crate::text::{Glyph, LinkTarget, PageLink};
use std::collections::HashMap;
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Rect as SkRect, Stroke, Transform};
use ttf_parser::{Face, OutlineBuilder};

pub const PAGE_W: f64 = 640.0;
pub const PAGE_H: f64 = 842.0;
const MARGIN_X: f32 = 44.0;
const MARGIN_Y: f32 = 42.0;
const BODY_SIZE: f32 = 12.0;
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
    Path { path: Path, bounds: [f32; 4], fill: Option<u32>, stroke: Option<(u32, f32)> },
    Text { x: f32, baseline: f32, top: f32, bottom: f32, width: f32, text: String, style: Style },
}

#[derive(Default)]
struct HtmlPage {
    items: Vec<Item>,
    glyphs: Vec<Glyph>,
    links: Vec<PageLink>,
}

pub struct HtmlDoc {
    pub title: String,
    pages: Vec<HtmlPage>,
    anchors: HashMap<String, (usize, f64)>,
    fonts: [Option<Vec<u8>>; 4],
}

impl HtmlDoc {
    pub fn open(path: &str) -> Result<HtmlDoc, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let src = match std::str::from_utf8(&bytes) {
            Ok(s) => s.to_string(),
            Err(_) => bytes.iter().map(|&b| b as char).collect(),
        };
        Ok(Self::from_str(&src))
    }

    pub fn from_str(src: &str) -> HtmlDoc {
        let (reg, bold, ital, mono) = platform::doc_fonts();
        let mut lay = Layout::new([reg, bold, ital, mono]);
        lay.parse_and_layout(src);
        lay.finish()
    }

    pub fn page_count(&self) -> usize {
        self.pages.len().max(1)
    }

    pub fn anchor(&self, id: &str) -> Option<(usize, f64)> {
        self.anchors.get(id).copied()
    }

    pub fn extract_text(&self, page: usize) -> Vec<Glyph> {
        self.pages.get(page).map(|p| p.glyphs.clone()).unwrap_or_default()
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
        let faces: [Option<Face<'_>>; 4] = [
            self.face_for(FaceKind::Reg),
            self.face_for(FaceKind::Bold),
            self.face_for(FaceKind::Italic),
            self.face_for(FaceKind::Mono),
        ];

        let xf = Transform::from_row(sc, 0.0, 0.0, sc, -(x0 as f32), -(y0 as f32));
        for item in &pg.items {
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
                    if let Some((c, sw)) = stroke {
                        let st = Stroke { width: (*sw * sc).max(0.75), ..Default::default() };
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

#[derive(Clone)]
struct Span {
    text: String,
    style: Style,
}

struct Layout {
    fonts: [Option<Vec<u8>>; 4],
    adv_cache: HashMap<(FaceKind, char), f32>,
    pages: Vec<HtmlPage>,
    anchors: HashMap<String, (usize, f64)>,
    title: String,
    y: f32,
    indent: f32,
    pre_depth: usize,
    quote_depth: usize,
    list_stack: Vec<(bool, usize)>,
    align: Align,
    line: Vec<Span>,
    styles: Vec<Style>,
    tag_stack: Vec<(String, f32, Align)>,
}

impl Layout {
    fn new(fonts: [Option<Vec<u8>>; 4]) -> Self {
        Self {
            fonts,
            adv_cache: HashMap::new(),
            pages: vec![HtmlPage::default()],
            anchors: HashMap::new(),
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
        }
    }

    fn finish(mut self) -> HtmlDoc {
        self.flush_line(false);
        HtmlDoc { title: self.title, pages: self.pages, anchors: self.anchors, fonts: self.fonts }
    }

    fn cur_style(&self) -> Style {
        self.styles.last().cloned().unwrap_or_default()
    }

    fn char_adv(&mut self, kind: FaceKind, ch: char, size: f32) -> f32 {
        let unit = if let Some(&u) = self.adv_cache.get(&(kind, ch)) {
            u
        } else {
            let data = self.fonts[kind as usize].as_deref().or(self.fonts[0].as_deref());
            let u = data
                .and_then(|d| Face::parse(d, 0).ok())
                .and_then(|f| {
                    let upem = f.units_per_em().max(1) as f32;
                    let g = f.glyph_index(ch).or_else(|| f.glyph_index('?'))?;
                    Some(f.glyph_hor_advance(g).unwrap_or(0) as f32 / upem)
                })
                .unwrap_or(0.5);
            self.adv_cache.insert((kind, ch), u);
            u
        };
        unit * size
    }

    fn text_width(&mut self, kind: FaceKind, s: &str, size: f32) -> f32 {
        s.chars().map(|ch| self.char_adv(kind, ch, size)).sum()
    }

    fn max_x(&self) -> f32 {
        PAGE_W as f32 - MARGIN_X
    }

    fn start_x(&self) -> f32 {
        (MARGIN_X + self.indent).min(self.max_x() - 40.0)
    }

    fn ensure_page(&mut self, needed_h: f32) {
        if self.y + needed_h > PAGE_H as f32 - MARGIN_Y && self.y > MARGIN_Y + 4.0 {
            self.pages.push(HtmlPage::default());
            self.y = MARGIN_Y;
        }
    }

    fn add_gap(&mut self, gap: f32) {
        if self.y > MARGIN_Y + 1.0 {
            self.y += gap;
            if self.y > PAGE_H as f32 - MARGIN_Y {
                self.pages.push(HtmlPage::default());
                self.y = MARGIN_Y;
            }
        }
    }

    fn record_anchor(&mut self, id: &str) {
        let id = id.trim();
        if !id.is_empty() && !self.anchors.contains_key(id) {
            let page = self.pages.len().saturating_sub(1);
            let frac = (self.y / PAGE_H as f32).clamp(0.0, 0.999) as f64;
            self.anchors.insert(id.to_string(), (page, frac));
        }
    }

    fn push_text(&mut self, raw: &str) {
        if self.pre_depth > 0 {
            for (li, part) in raw.split('\n').enumerate() {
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
            self.push_inline(&s);
        }
    }

    fn push_inline(&mut self, s: &str) {
        let style = self.cur_style();
        if let Some(last) = self.line.last_mut() {
            if last.style.same(&style) {
                last.text.push_str(s);
                return;
            }
        }
        self.line.push(Span { text: s.to_string(), style });
    }

    fn flush_line(&mut self, keep_empty: bool) {
        let spans = std::mem::take(&mut self.line);
        let has_content = spans.iter().any(|s| !s.text.trim().is_empty());
        if !has_content && !keep_empty {
            return;
        }
        let x0 = self.start_x();
        let avail = (self.max_x() - x0).max(40.0);
        // Split spans into wrapped visual lines.
        let mut wrapped: Vec<Vec<(String, Style, f32)>> = vec![Vec::new()];
        let mut cur_w = 0.0f32;
        for sp in spans {
            if self.pre_depth > 0 {
                let w = self.text_width(sp.style.kind, &sp.text, sp.style.size);
                wrapped.last_mut().unwrap().push((sp.text, sp.style, w));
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
                        wrapped.last_mut().unwrap().push((trimmed.to_string(), sp.style.clone(), w));
                        cur_w += w;
                    }
                    continue;
                }
                if cur_w == 0.0 && tok.trim().is_empty() {
                    continue;
                }
                wrapped.last_mut().unwrap().push((tok, sp.style.clone(), tw));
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
            let max_sz = line.iter().map(|(_, s, _)| s.size).fold(BODY_SIZE, f32::max);
            let line_h = max_sz * 1.42;
            self.ensure_page(line_h);
            let total_w: f32 = line.iter().map(|(_, _, w)| *w).sum();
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
            let mut merged: Vec<(String, Style, f32)> = Vec::new();
            for (text, style, w) in line {
                if let Some(last) = merged.last_mut().filter(|(_, s, _)| s.same(&style)) {
                    last.0.push_str(&text);
                    last.2 += w;
                } else {
                    merged.push((text, style, w));
                }
            }
            for (text, style, w) in merged {
                let mut cx = x;
                let mut glyphs = Vec::with_capacity(text.len());
                for ch in text.chars() {
                    let adv = self.char_adv(style.kind, ch, style.size);
                    glyphs.push(Glyph { ch, r: [cx, baseline - style.size * 0.85, cx + adv, baseline + style.size * 0.25] });
                    cx += adv;
                }
                let pg = self.pages.last_mut().unwrap();
                pg.glyphs.extend(glyphs);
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
        while i < b.len() {
            if let Some(end_tag) = skip_until {
                if let Some(pos) = find_ci(&src[i..], end_tag) {
                    if in_title {
                        self.title = decode_entities(&src[i..i + pos]).trim().to_string();
                        in_title = false;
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
                        "style" => { skip_until = Some("</style>"); continue; }
                        "svg" => {
                            if !self_closing {
                                if let Some(end_svg) = find_ci(&src[i..], "</svg>") {
                                    self.render_svg(attrs, &src[i..i + end_svg]);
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
                let next = src[i..].find('<').unwrap_or(src.len() - i);
                let txt = decode_entities(&src[i..i + next]);
                self.push_text(&txt);
                i += next;
            }
        }
    }

    fn open_tag(&mut self, name: &str, attrs: &str, self_closing: bool) {
        let mut id_val = None;
        let mut href_val = None;
        let mut style_val = None;
        let mut alt_val = None;
        for (k, v) in parse_attrs(attrs) {
            match k.as_str() {
                "id" | "name" if id_val.is_none() => id_val = Some(v),
                "href" => href_val = Some(v),
                "style" => style_val = Some(v),
                "alt" => alt_val = Some(v),
                _ => {}
            }
        }
        let is_block = matches!(
            name,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section" | "article" | "header" | "footer" | "main"
                | "nav" | "blockquote" | "pre" | "ul" | "ol" | "li" | "hr" | "table" | "tr" | "figure" | "figcaption"
        );
        if is_block {
            self.flush_line(false);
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
            "ul" => {
                self.add_gap(4.0);
                self.list_stack.push((false, 0));
            }
            "ol" => {
                self.add_gap(4.0);
                self.list_stack.push((true, 0));
            }
            "li" => {
                let marker = match self.list_stack.last_mut() {
                    Some((true, n)) => {
                        *n += 1;
                        format!("{}. ", *n)
                    }
                    Some((false, _)) => "\u{2022} ".to_string(),
                    None => "\u{2022} ".to_string(),
                };
                self.push_inline(&marker);
            }
            "tr" => {
                self.add_gap(2.0);
            }
            "td" | "th" => {
                if !self.line.is_empty() {
                    self.push_inline("   |   ");
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.add_gap(10.0),
            "p" | "blockquote" | "pre" | "table" => self.add_gap(6.0),
            _ => {}
        }
        if self_closing || matches!(name, "meta" | "link" | "input" | "area" | "base" | "col" | "embed" | "param" | "source" | "track" | "wbr") {
            return;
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
            "ul" | "ol" => { self.indent += 18.0; }
            "a" => {
                if let Some(href) = href_val {
                    st.color = LINK_COLOR;
                    st.href = Some(href);
                }
            }
            _ => {}
        }
        if let Some(css) = style_val {
            apply_inline_css(&css, &mut st, &mut self.align);
        }
        if st.href.is_some() {
            st.color = LINK_COLOR;
        }
        self.styles.push(st);
        self.tag_stack.push((name.to_string(), prev_indent, prev_align));
    }

    fn close_tag(&mut self, name: &str) {
        let Some(pos) = self.tag_stack.iter().rposition(|(t, _, _)| t == name) else { return };
        while self.tag_stack.len() > pos {
            let (t, prev_indent, prev_align) = self.tag_stack.pop().unwrap();
            let is_block = matches!(
                t.as_str(),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section" | "article" | "header" | "footer" | "main"
                    | "nav" | "blockquote" | "pre" | "ul" | "ol" | "li" | "table" | "tr" | "figure" | "figcaption"
            );
            if is_block {
                self.flush_line(false);
            }
            match t.as_str() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.add_gap(4.0),
                "p" | "blockquote" | "pre" | "table" => self.add_gap(6.0),
                "ul" | "ol" => {
                    self.list_stack.pop();
                    self.add_gap(4.0);
                }
                _ => {}
            }
            if t == "pre" {
                self.pre_depth = self.pre_depth.saturating_sub(1);
            }
            if t == "blockquote" {
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            self.indent = prev_indent;
            self.align = prev_align;
            if self.styles.len() > 1 {
                self.styles.pop();
            }
        }
    }

    fn render_svg(&mut self, svg_attrs: &str, body: &str) {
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
        let w_attr = attr("width").and_then(parse_len);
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

        #[derive(Clone)]
        struct SvgPaint {
            fill: Option<u32>,
            stroke: Option<u32>,
            sw: f32,
            font_sz: f32,
        }
        let mut stack = vec![SvgPaint { fill: Some(0x000000), stroke: None, sw: 1.0, font_sz: 12.0 }];
        let mut items_out: Vec<Item> = Vec::new();
        let mut glyphs_out: Vec<Glyph> = Vec::new();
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
                    let mut cx = px;
                    for ch in t.chars() {
                        let adv = self.char_adv(FaceKind::Reg, ch, sz);
                        glyphs_out.push(Glyph { ch, r: [cx, base - sz * 0.85, cx + adv, base + sz * 0.25] });
                        cx += adv;
                    }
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
            if let Some(path) = pb.finish().and_then(|p| p.transform(xf)) {
                let b = path.bounds();
                let pad = st.sw * sc;
                let bounds = [b.left() - pad, b.top() - pad, b.right() + pad, b.bottom() + pad];
                let fill = if tag == "line" || tag == "polyline" { None } else { st.fill };
                let stroke = st.stroke.map(|c| (c, st.sw * sc));
                if fill.is_some() || stroke.is_some() {
                    items_out.push(Item::Path { path, bounds, fill, stroke });
                }
            }
        }
        let pg = self.pages.last_mut().unwrap();
        pg.items.extend(items_out);
        pg.glyphs.extend(glyphs_out);
        self.y += target_h + 6.0;
    }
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

fn find_ci(hay: &str, needle_lower: &str) -> Option<usize> {
    let nb = needle_lower.as_bytes();
    hay.as_bytes().windows(nb.len()).position(|w| w.eq_ignore_ascii_case(nb))
}

fn find_tag_end(s: &str) -> Option<usize> {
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

fn parse_href(href: &str) -> Option<LinkTarget> {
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

fn decode_entities(s: &str) -> String {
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
}
