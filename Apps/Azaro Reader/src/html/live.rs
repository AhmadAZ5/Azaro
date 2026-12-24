//! Lays out the element tree of a page with scripts: blocks, lines, flex, grid, tables, form
//! controls and drawings on one long canvas, which is then cut into pages between lines.
//! Lengths are points; a CSS pixel is 0.75 pt.

use super::{Align, FaceKind, Fonts, HtmlDoc, HtmlPage, Item, LIVE_W, PAGE_H, Style, parse_css_color, parse_svg_dasharray, parse_svg_path, parse_svg_transform, rounded_rect_path, shift_items, unit_adv};
use crate::script::dom::{DOC, Dom, Id, MAX_DEPTH, split_top};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use tiny_skia::{PathBuilder, Rect as SkRect, Transform};
use ttf_parser::Face;

const PX: f32 = 0.75;
const MARGIN: f32 = 24.0;
/// Pages above this number are packed, so a long page stays small in memory.
const OPEN_PAGES: usize = 40;

/// A place on the page that belongs to an element. The last one under the pointer is the
/// innermost element there.
#[derive(Clone, Debug)]
pub struct Hit {
    pub rect: [f32; 4],
    pub node: Id,
    /// a click does something here, so the pointer is a hand and no text gets selected
    pub active: bool,
    /// the track of a slider, from where it starts to where it ends
    pub track: Option<(f32, f32)>,
}

/// State of the page that is not in the tree.
#[derive(Default, Clone, Copy)]
pub struct View {
    pub focus: Option<Id>,
    /// in characters
    pub caret: usize,
    /// the select whose list is showing
    pub open: Option<Id>,
}

pub struct Shown {
    pub doc: HtmlDoc,
    /// where every element is, in CSS pixels from the top of the first page
    pub rects: HashMap<Id, [f32; 4]>,
    cuts: Vec<f32>,
}

impl Shown {
    /// Page and place on it of a height in CSS pixels.
    pub fn place(&self, y: f32) -> (usize, f64) {
        let y = y * PX;
        let p = self.cuts.partition_point(|&c| c <= y + 0.5).saturating_sub(1);
        (p, ((y - self.cuts[p] + MARGIN) / PAGE_H as f32).clamp(0.0, 0.999) as f64)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Disp { None, Inline, Block, InlineBlock, Flex, Grid, Table, Contents }

#[derive(Clone, Copy, PartialEq)]
enum White { Normal, Nowrap, Pre, PreWrap }

/// A share of the space around plus a fixed part.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Len { pct: f32, pt: f32 }

impl Len {
    fn of(self, base: f32) -> f32 {
        self.pct * base + self.pt
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Side { w: f32, color: Option<u32>, dash: bool, on: bool }

#[derive(Clone)]
struct Css {
    // inherited
    size: f32,
    mono: bool,
    bold: bool,
    italic: bool,
    color: u32,
    /// times the font size, or a fixed length
    line: Result<f32, f32>,
    align: Align,
    white: White,
    upper: bool,
    underline: bool,
    strike: bool,
    bullets: bool,
    active: bool,
    hidden: bool,
    accent: u32,
    // own
    disp: Disp,
    inline_flex: bool,
    bg: Option<u32>,
    border: [Side; 4],
    radius: [f32; 4],
    pad: [Len; 4],
    /// None is auto
    margin: [Option<Len>; 4],
    width: Option<Len>,
    min_w: Option<Len>,
    max_w: Option<Len>,
    height: Option<Len>,
    min_h: f32,
    border_box: bool,
    gap: [f32; 2],
    column: bool,
    wrap: bool,
    justify: u8,
    items: u8,
    self_align: Option<u8>,
    grow: f32,
    basis: Option<Len>,
    tracks: Vec<Track>,
    fit: bool,
    span: usize,
    collapse: bool,
    middle: bool,
    opacity: f32,
    /// how far above the line, for sup and sub
    raise: f32,
}

#[derive(Clone, Copy, Debug)]
struct Track { min: Option<Len>, max: Option<Len>, fr: f32, auto_fill: bool }

impl Css {
    fn root() -> Css {
        Css {
            size: 12.0,
            mono: false,
            bold: false,
            italic: false,
            color: 0,
            line: Ok(1.35),
            align: Align::Left,
            white: White::Normal,
            upper: false,
            underline: false,
            strike: false,
            bullets: true,
            active: false,
            hidden: false,
            accent: 0x1A73E8,
            disp: Disp::Block,
            inline_flex: false,
            bg: None,
            border: [Side::default(); 4],
            radius: [0.0; 4],
            pad: [Len::default(); 4],
            margin: [Some(Len::default()); 4],
            width: None,
            min_w: None,
            max_w: None,
            height: None,
            min_h: 0.0,
            border_box: false,
            gap: [0.0; 2],
            column: false,
            wrap: false,
            justify: b's',
            items: b'x',
            self_align: None,
            grow: 0.0,
            basis: None,
            tracks: Vec::new(),
            fit: false,
            span: 1,
            collapse: false,
            middle: false,
            opacity: 1.0,
            raise: 0.0,
        }
    }

    /// What a child starts from.
    fn inherit(&self) -> Css {
        Css {
            size: self.size,
            mono: self.mono,
            bold: self.bold,
            italic: self.italic,
            color: self.color,
            line: self.line,
            align: self.align,
            white: self.white,
            upper: self.upper,
            underline: self.underline,
            strike: self.strike,
            bullets: self.bullets,
            active: self.active,
            hidden: self.hidden,
            accent: self.accent,
            collapse: self.collapse,
            opacity: self.opacity,
            raise: self.raise,
            disp: Disp::Inline,
            ..Css::root()
        }
    }

    fn kind(&self) -> FaceKind {
        match (self.mono, self.bold, self.italic) {
            (true, ..) => FaceKind::Mono,
            (_, true, _) => FaceKind::Bold,
            (_, _, true) => FaceKind::Italic,
            _ => FaceKind::Reg,
        }
    }
    fn line_h(&self) -> f32 {
        self.line.map_or_else(|f| f, |m| m * self.size).max(1.0)
    }
    /// Border and padding: top, right, bottom, left.
    fn edges(&self, base: f32) -> [f32; 4] {
        std::array::from_fn(|i| self.border[i].w + self.pad[i].of(base).max(0.0))
    }
    fn boxed(&self) -> bool {
        self.bg.is_some() || self.border.iter().any(|b| b.w > 0.0)
    }
    fn is_block(&self) -> bool {
        matches!(self.disp, Disp::Block | Disp::Flex | Disp::Grid | Disp::Table) && !self.inline_flex
    }
    fn style(&self) -> Style {
        Style { kind: self.kind(), size: self.size, color: fade(self.color, self.opacity), bg: None, underline: self.underline, strike: self.strike, href: None }
    }
    fn margin(&self, i: usize, base: f32) -> f32 {
        self.margin[i].map_or(0.0, |m| m.of(base))
    }
}

/// Colours have no transparency here, so a faint one is mixed with the white page.
fn fade(c: u32, a: f32) -> u32 {
    if a >= 0.999 {
        return c;
    }
    let m = |sh: u32| (((c >> sh & 255) as f32 * a + 255.0 * (1.0 - a)).round() as u32) << sh;
    m(16) | m(8) | m(0)
}

/// None when this is not a colour, Some(None) when it is fully transparent.
fn color(v: &str, current: u32) -> Option<Option<u32>> {
    let v = v.trim().to_ascii_lowercase();
    match &*v {
        "transparent" | "none" => return Some(None),
        "currentcolor" => return Some(Some(current)),
        _ => {}
    }
    if let Some(hex) = v.strip_prefix('#') {
        let long: String = match hex.len() {
            4 => hex.chars().flat_map(|c| [c, c]).collect(),
            8 => hex.to_string(),
            _ => return parse_css_color(&v).map(Some),
        };
        let n = u32::from_str_radix(&long, 16).ok()?;
        let a = (n & 255) as f32 / 255.0;
        return Some((a > 0.02).then(|| fade(n >> 8, a)));
    }
    if let Some((f, args)) = v.split_once('(') {
        let n: Vec<f32> = args
            .trim_end_matches(')')
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .filter_map(|s| match s.strip_suffix('%') {
                Some(p) => p.parse::<f32>().ok().map(|p| p / 100.0),
                None => s.trim_end_matches("deg").parse().ok(),
            })
            .collect();
        let a = n.get(3).copied().unwrap_or(1.0);
        let &[x, y, z, ..] = n.as_slice() else { return None };
        let rgb = match f {
            "rgb" | "rgba" => [x, y, z],
            "hsl" | "hsla" => {
                let c = (1.0 - (2.0 * z - 1.0).abs()) * y;
                let h = x.rem_euclid(360.0) / 60.0;
                let k = c * (1.0 - (h % 2.0 - 1.0).abs());
                let m = z - c / 2.0;
                let t = match h as u32 { 0 => [c, k, 0.0], 1 => [k, c, 0.0], 2 => [0.0, c, k], 3 => [0.0, k, c], 4 => [k, 0.0, c], _ => [c, 0.0, k] };
                t.map(|v| (v + m) * 255.0)
            }
            _ => return None,
        };
        let c = rgb.iter().fold(0, |n, v| n << 8 | v.round().clamp(0.0, 255.0) as u32);
        return Some((a > 0.02).then(|| fade(c, a)));
    }
    let named = match &*v {
        "red" => 0xFF0000,
        "green" => 0x008000,
        "blue" => 0x0000FF,
        "yellow" => 0xFFFF00,
        "orange" => 0xFFA500,
        "gray" | "grey" => 0x808080,
        "silver" => 0xC0C0C0,
        "lightgray" | "lightgrey" => 0xD3D3D3,
        "darkgray" | "darkgrey" => 0xA9A9A9,
        "whitesmoke" => 0xF5F5F5,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "navy" => 0x000080,
        "maroon" => 0x800000,
        "pink" => 0xFFC0CB,
        "brown" => 0xA52A2A,
        "crimson" => 0xDC143C,
        "tomato" => 0xFF6347,
        "gold" => 0xFFD700,
        "steelblue" => 0x4682B4,
        "cyan" | "aqua" => 0x00FFFF,
        "magenta" | "fuchsia" => 0xFF00FF,
        "lime" => 0x00FF00,
        _ => return parse_css_color(&v).map(Some),
    };
    Some(Some(named))
}

// ---------- lengths ----------

/// Reads `12px`, `50%`, `calc(100% - 2em)`, `clamp(...)` and the like.
struct Calc<'a> { s: &'a [u8], i: usize, em: f32 }

impl Calc<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        let hit = self.s.get(self.i) == Some(&c);
        self.i += hit as usize;
        hit
    }
    /// The bool says the value is a plain number.
    fn sum(&mut self, depth: usize) -> Option<(Len, bool)> {
        let mut a = self.product(depth)?;
        loop {
            let sign = if self.eat(b'+') { 1.0 } else if self.eat(b'-') { -1.0 } else { return Some(a) };
            let b = self.product(depth)?;
            a.0.pct += sign * b.0.pct;
            a.0.pt += sign * b.0.pt;
        }
    }
    fn product(&mut self, depth: usize) -> Option<(Len, bool)> {
        let mut a = self.atom(depth)?;
        loop {
            let k = if self.eat(b'*') {
                let b = self.atom(depth)?;
                if a.1 {
                    return Some((Len { pct: b.0.pct * a.0.pt, pt: b.0.pt * a.0.pt }, b.1));
                }
                b.0.pt
            } else if self.eat(b'/') {
                1.0 / self.atom(depth)?.0.pt
            } else {
                return Some(a);
            };
            a.0.pct *= k;
            a.0.pt *= k;
        }
    }
    fn atom(&mut self, depth: usize) -> Option<(Len, bool)> {
        if depth > 10 {
            return None;
        }
        self.ws();
        if self.eat(b'(') {
            let v = self.sum(depth + 1)?;
            self.eat(b')');
            return Some(v);
        }
        let from = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'-') && !self.s[self.i].is_ascii_digit() {
            if self.s[self.i] == b'-' && self.s.get(self.i + 1).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                break;
            }
            self.i += 1;
        }
        if self.i > from {
            let name = self.s[from..self.i].to_vec();
            if !self.eat(b'(') {
                return None;
            }
            let mut args = Vec::new();
            loop {
                args.push(self.sum(depth + 1)?);
                if !self.eat(b',') {
                    break;
                }
            }
            self.eat(b')');
            // a share compared with a fixed length needs a size: the page width is the best guess
            let v = |l: &(Len, bool)| l.0.of(LIVE_W as f32);
            let pick = |less: bool| args.iter().copied().reduce(|a, b| if (v(&b) < v(&a)) == less { b } else { a });
            return match &*name {
                b"calc" => args.first().copied(),
                b"min" => pick(true),
                b"max" => pick(false),
                b"clamp" if args.len() == 3 => Some(if v(&args[1]) < v(&args[0]) { args[0] } else if v(&args[1]) > v(&args[2]) { args[2] } else { args[1] }),
                _ => None,
            };
        }
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
            self.i += 1;
        }
        let n: f32 = std::str::from_utf8(&self.s[from..self.i]).ok()?.parse().ok()?;
        let u = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'%') {
            self.i += 1;
        }
        let pt = match &self.s[u..self.i] {
            b"" => return Some((Len { pct: 0.0, pt: n }, true)),
            b"%" => return Some((Len { pct: n / 100.0, pt: 0.0 }, false)),
            b"px" => n * PX,
            b"pt" => n,
            b"em" => n * self.em,
            b"rem" => n * 12.0,
            b"ch" | b"ex" => n * self.em * 0.54,
            b"vw" => n * LIVE_W as f32 / 100.0,
            b"vh" => n * PAGE_H as f32 / 100.0,
            b"cm" => n * 28.35,
            b"mm" => n * 2.835,
            b"in" => n * 72.0,
            _ => return None,
        };
        Some((Len { pct: 0.0, pt }, false))
    }
}

fn len(s: &str, em: f32) -> Option<Len> {
    let mut c = Calc { s: s.trim().as_bytes(), i: 0, em };
    let (l, num) = c.sum(0)?;
    c.ws();
    let ok = c.i == c.s.len() && (!num || l.pt == 0.0) && l.pct.is_finite() && l.pt.is_finite();
    ok.then_some(Len { pct: l.pct.clamp(-100.0, 100.0), pt: l.pt.clamp(-1e5, 1e5) })
}

/// The pieces of a value, split at spaces outside brackets.
fn words(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0, None);
    for (i, c) in s.char_indices() {
        match c {
            c if c.is_whitespace() && depth == 0 => {
                if let Some(f) = from.take() {
                    out.push(&s[f..i]);
                }
                continue;
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        from.get_or_insert(i);
    }
    out.extend(from.map(|f| &s[f..]));
    out
}

fn four<T: Copy>(v: &[T]) -> Option<[T; 4]> {
    Some(match *v {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return None,
    })
}

fn tracks(v: &str, em: f32) -> (Vec<Track>, bool) {
    let one = |s: &str| -> Track {
        let side = |s: &str| (s.trim().strip_suffix("fr").and_then(|n| n.trim().parse::<f32>().ok()), len(s, em));
        if let Some(a) = s.strip_prefix("minmax(").and_then(|a| a.strip_suffix(')')) {
            let mut p = split_top(a, b',');
            let (lo, hi) = (side(p.next().unwrap_or("")), side(p.next().unwrap_or("")));
            return Track { min: lo.1, max: hi.1, fr: hi.0.unwrap_or(0.0), auto_fill: false };
        }
        let (fr, l) = side(s);
        Track { min: l, max: l, fr: fr.unwrap_or(0.0), auto_fill: false }
    };
    let mut fit = false;
    let mut out = Vec::new();
    for w in words(v) {
        if let Some(a) = w.strip_prefix("repeat(").and_then(|a| a.strip_suffix(')')) {
            let Some((n, list)) = a.split_once(',') else { continue };
            let list: Vec<Track> = words(list).into_iter().map(one).collect();
            match n.trim() {
                "auto-fill" | "auto-fit" => {
                    fit = n.trim() == "auto-fit";
                    out.extend(list.into_iter().map(|t| Track { auto_fill: true, ..t }));
                }
                n => (0..n.parse::<usize>().unwrap_or(1).min(50)).for_each(|_| out.extend(&list)),
            }
        } else if !matches!(w, "none" | "subgrid") {
            out.push(one(w));
        }
    }
    out.truncate(60);
    (out, fit)
}

// ---------- layout ----------

/// Something drawn, with its size, before it has its final place.
#[derive(Default)]
struct Frag {
    items: Vec<Item>,
    hits: Vec<Hit>,
    /// heights that must stay on one page; false for those that only should
    solid: Vec<(f32, f32, bool)>,
    /// baseline of the first line
    base: Option<f32>,
    w: f32,
    h: f32,
}

impl Frag {
    fn shift(&mut self, dx: f32, dy: f32) {
        shift_items(&mut self.items, dx, dy);
        for h in &mut self.hits {
            h.rect = [h.rect[0] + dx, h.rect[1] + dy, h.rect[2] + dx, h.rect[3] + dy];
            if let Some(t) = &mut h.track {
                *t = (t.0 + dx, t.1 + dx);
            }
        }
        self.solid.iter_mut().for_each(|s| *s = (s.0 + dy, s.1 + dy, s.2));
    }
    fn add(&mut self, mut f: Frag, dx: f32, dy: f32) {
        f.shift(dx, dy);
        if self.base.is_none() {
            self.base = f.base.map(|b| b + dy);
        }
        self.items.append(&mut f.items);
        self.hits.append(&mut f.hits);
        self.solid.append(&mut f.solid);
    }
    fn rect(&mut self, r: [f32; 4], color: u32) {
        if r[2] > r[0] && r[3] > r[1] {
            self.items.push(Item::Rect { r, color });
        }
    }
    fn path(&mut self, path: Option<tiny_skia::Path>, fill: Option<u32>, stroke: Option<(u32, f32, Option<(Vec<f32>, f32)>)>) {
        if let Some(i) = path_item(path, fill, stroke) {
            self.items.push(i);
        }
    }
}

type Stroke = Option<(u32, f32, Option<(Vec<f32>, f32)>)>;

fn path_item(path: Option<tiny_skia::Path>, fill: Option<u32>, stroke: Stroke) -> Option<Item> {
    let path = path?;
    if fill.is_none() && stroke.is_none() {
        return None;
    }
    let b = path.bounds();
    let p = stroke.as_ref().map_or(0.0, |s| s.1 / 2.0);
    Some(Item::Path { bounds: [b.left() - p, b.top() - p, b.right() + p, b.bottom() + p], path, fill, stroke })
}

enum Piece {
    Text { text: String, css: Rc<Css>, node: Option<Id> },
    /// margins: top, right, bottom, left
    Box { frag: Frag, margin: [f32; 4] },
    Break,
}

/// A child of a flex or grid box: an element, or loose text between elements.
enum Part { El(Id, Rc<Css>), Loose(Vec<Piece>) }

struct Run<'a> {
    dom: &'a Dom,
    view: View,
    fonts: Fonts,
    adv: HashMap<(FaceKind, char), (FaceKind, f32)>,
    css: HashMap<Id, Rc<Css>>,
    widths: HashMap<Id, (f32, f32)>,
    out: Frag,
    depth: usize,
    /// height of the box around, when it is set
    around_h: Option<f32>,
    /// the next block is at least this high, to fill its row
    fill_h: f32,
}

/// Lays out the whole page. `fonts` grows by the symbol font when a character needs it.
pub fn layout(dom: &Dom, view: View, fonts: &mut Fonts) -> Shown {
    let mut r = Run {
        dom,
        view,
        fonts: fonts.clone(),
        adv: HashMap::new(),
        css: HashMap::new(),
        widths: HashMap::new(),
        out: Frag::default(),
        depth: 0,
        around_h: None,
        fill_h: 0.0,
    };
    let root = Rc::new(Css::root());
    let mut h = 0.0;
    if let Some(html) = dom.find_tag("html") {
        let mut css = (*r.css_of(html, &root)).clone();
        // a page colour would cover the paper, and most are nearly white
        css.bg = None;
        let css = Rc::new(css);
        for k in dom.elements(html) {
            let mut c = (*r.css_of(k, &css)).clone();
            c.bg = c.bg.filter(|&b| (b >> 16 & 255) + (b >> 8 & 255) + (b & 255) < 690);
            let c = Rc::new(c);
            r.css.insert(k, c.clone());
            if c.disp != Disp::None {
                h += r.block(k, &c, 0.0, h, LIVE_W as f32);
            }
        }
    }
    *fonts = r.fonts.clone();
    let f = std::mem::take(&mut r.out);
    paginate(dom, f, h, fonts.clone())
}

fn paginate(dom: &Dom, f: Frag, height: f32, fonts: Fonts) -> Shown {
    const ROOM: f32 = PAGE_H as f32 - 2.0 * MARGIN;
    let end = f.items.iter().map(|i| bounds(i)[3]).fold(height, f32::max);
    let mut solid: Vec<_> = f.solid.into_iter().filter(|s| s.1 - s.0 < ROOM && s.1 > s.0 + 1.0).collect();
    solid.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cuts = vec![0.0f32];
    while cuts.len() < 2000 {
        let start = *cuts.last().unwrap_or(&0.0);
        let limit = start + ROOM;
        if limit >= end {
            break;
        }
        // a box that fits on a page stays whole, up to `tallest`; lines and pictures always do
        let find = |tallest: f32| {
            let mut cut = limit;
            // the list is sorted by start, so going back once settles every overlap
            let upto = solid.partition_point(|s| s.0 < limit);
            for s in solid[..upto].iter().rev().filter(|s| s.2 || s.1 - s.0 < tallest) {
                if s.0 < cut - 0.1 && s.1 > cut + 0.1 {
                    cut = s.0;
                }
            }
            cut
        };
        // boxes can chain all the way up: then smaller ones count, and at last lines alone
        let cut = [ROOM, ROOM * 0.4]
            .into_iter()
            .map(&find)
            .find(|c| *c >= start + ROOM * 0.35)
            .unwrap_or_else(|| find(0.0));
        cuts.push(if cut < start + 20.0 { limit } else { cut });
    }
    let n = cuts.len();
    let page_of = |y: f32| cuts.partition_point(|&c| c <= y).saturating_sub(1);
    let mut pages: Vec<HtmlPage> = (0..n).map(|_| HtmlPage::default()).collect();
    for item in f.items {
        let b = bounds(&item);
        let (a, z) = match &item {
            Item::Text { top, bottom, .. } => {
                let p = page_of((top + bottom) / 2.0);
                (p, p)
            }
            // an edge that only touches the next page does not go there
            _ => {
                let a = page_of(b[1] + (b[3] - b[1]).min(2.0) / 2.0);
                (a, page_of(b[3] - (b[3] - b[1]).min(2.0) / 2.0).max(a))
            }
        };
        for p in a..=z {
            let mut one = vec![item.clone()];
            shift_items(&mut one, 0.0, MARGIN - cuts[p]);
            pages[p].items.append(&mut one);
        }
    }
    let mut rects: HashMap<Id, [f32; 4]> = HashMap::new();
    for h in f.hits {
        let r = h.rect;
        let e = rects.entry(h.node).or_insert(r);
        *e = [e[0].min(r[0]), e[1].min(r[1]), e[2].max(r[2]), e[3].max(r[3])];
        let (a, z) = (page_of(r[1] + 0.5), page_of((r[3] - 0.5).max(r[1])));
        for p in a..=z {
            let d = MARGIN - cuts[p];
            let hi = cuts.get(p + 1).map_or(f32::MAX, |c| c + d);
            pages[p].hits.push(Hit { rect: [r[0], (r[1] + d).max(MARGIN), r[2], (r[3] + d).min(hi)], ..h.clone() });
        }
    }
    if n > OPEN_PAGES {
        pages.iter_mut().for_each(HtmlPage::seal);
    }
    rects.values_mut().for_each(|r| *r = [r[0] / PX, r[1] / PX, (r[2] - r[0]) / PX, (r[3] - r[1]) / PX]);
    let mut s = Shown { doc: HtmlDoc { title: String::new(), width: LIVE_W, pages, anchors: HashMap::new(), fonts }, rects, cuts };
    for n in dom.all(DOC) {
        if let (Some(id), Some(r)) = (dom.n(n).attr("id"), s.rects.get(&n)) {
            let at = s.place(r[1]);
            s.doc.anchors.entry(id.to_string()).or_insert(at);
        }
    }
    s
}

fn bounds(i: &Item) -> [f32; 4] {
    match i {
        Item::Rect { r, .. } => *r,
        Item::Path { bounds, .. } => *bounds,
        Item::Text { x, top, bottom, width, .. } => [*x, *top, x + width, *bottom],
    }
}

impl Run<'_> {
    // ---------- styles ----------

    fn css_of(&mut self, id: Id, parent: &Rc<Css>) -> Rc<Css> {
        if let Some(c) = self.css.get(&id) {
            return c.clone();
        }
        let mut c = parent.inherit();
        self.defaults(id, &mut c);
        let decls = self.dom.cascade(id, None);
        self.apply(&decls, &mut c, parent);
        let n = self.dom.n(id);
        // svg has its own meaning of these, and hidden beats display
        if n.attr("hidden").is_some() {
            c.disp = Disp::None;
        }
        let listens = !matches!(&*n.tag, "body" | "html") && (n.attr("onclick").is_some() || n.listeners.iter().any(|l| l.kind == "click"));
        let control = matches!(&*n.tag, "button" | "input" | "select" | "textarea" | "label" | "summary") || (&*n.tag == "a" && n.attr("href").is_some());
        c.active = (c.active || listens || control) && !(control && n.attr("disabled").is_some());
        let c = Rc::new(c);
        self.css.insert(id, c.clone());
        c
    }

    fn defaults(&self, id: Id, c: &mut Css) {
        use Disp::*;
        let n = self.dom.n(id);
        let em = |v: f32| Some(Len { pct: 0.0, pt: v });
        let mut margin = |c: &mut Css, v: f32| {
            c.margin[0] = em(v);
            c.margin[2] = em(v);
        };
        match &*n.tag {
            "head" | "script" | "style" | "title" | "meta" | "link" | "template" | "noscript" | "canvas" | "iframe" | "object" | "video" | "audio" | "source"
            | "datalist" | "option" | "optgroup" | "param" | "base" | "col" | "colgroup" => c.disp = None,
            "html" | "div" | "section" | "article" | "main" | "nav" | "aside" | "header" | "footer" | "figure" | "form" | "fieldset" | "address" | "details"
            | "summary" | "dl" | "dt" | "figcaption" | "legend" | "hgroup" | "search" | "caption" | "dialog" | "menu" => {
                c.disp = if &*n.tag == "dialog" && n.attr("open").is_none() { None } else { Block };
            }
            "body" => {
                c.disp = Block;
                c.margin = [em(8.0 * PX); 4];
            }
            "p" => {
                c.disp = Block;
                margin(c, c.size);
            }
            "blockquote" => {
                c.disp = Block;
                margin(c, c.size);
                c.margin[1] = em(30.0);
                c.margin[3] = em(30.0);
            }
            "dd" => {
                c.disp = Block;
                c.margin[3] = em(30.0);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let (k, m) = [(2.0, 0.67), (1.5, 0.83), (1.17, 1.0), (1.0, 1.33), (0.83, 1.67), (0.67, 2.33)][(n.tag.as_bytes()[1] - b'1') as usize];
                c.disp = Block;
                c.size *= k;
                c.bold = true;
                margin(c, c.size * m);
            }
            "ul" | "ol" => {
                c.disp = Block;
                margin(c, c.size);
                c.pad[3] = Len { pct: 0.0, pt: 30.0 };
                c.bullets = true;
            }
            "li" => c.disp = Block,
            "pre" | "listing" => {
                c.disp = Block;
                c.mono = true;
                c.size *= 0.82;
                c.white = White::Pre;
                margin(c, c.size);
            }
            "hr" => {
                c.disp = Block;
                margin(c, 6.0);
                c.border[0] = Side { w: 0.75, color: Some(0x999999), dash: false, on: true };
            }
            "b" | "strong" => c.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => c.italic = true,
            "u" | "ins" => c.underline = true,
            "s" | "del" | "strike" => c.strike = true,
            "code" | "kbd" | "samp" | "tt" => {
                c.mono = true;
                c.size *= 0.92;
            }
            "small" => c.size *= 0.83,
            "sub" | "sup" => {
                c.raise += c.size * if &*n.tag == "sup" { 0.36 } else { -0.18 };
                c.size *= 0.8;
                c.line = Err(1.0);
            }
            "mark" => c.bg = Some(0xFFFF00),
            "center" => {
                c.disp = Block;
                c.align = Align::Center;
            }
            "a" if n.attr("href").is_some() => {
                c.color = super::LINK_COLOR;
                c.underline = true;
            }
            "table" => {
                c.disp = Table;
                c.white = White::Normal;
            }
            "thead" | "tbody" | "tfoot" | "tr" => c.disp = Block,
            "td" | "th" => {
                c.disp = Block;
                c.pad = [Len { pct: 0.0, pt: PX }; 4];
                c.middle = true;
                if &*n.tag == "th" {
                    c.bold = true;
                    c.align = Align::Center;
                }
            }
            "button" => {
                c.disp = InlineBlock;
                c.align = Align::Center;
                c.size = 10.0;
                c.bold = false;
                c.mono = false;
                c.color = 0;
                c.bg = Some(0xEFEFEF);
                c.border = [Side { w: PX, color: Some(0x767676), dash: false, on: true }; 4];
                c.radius = [2.0; 4];
                c.pad = [1.0, 4.5, 1.0, 4.5].map(|pt| Len { pct: 0.0, pt });
                c.border_box = true;
                c.white = White::Normal;
                c.upper = false;
            }
            "input" | "select" | "textarea" => {
                c.disp = InlineBlock;
                c.size = 10.0;
                c.bold = false;
                c.mono = &*n.tag == "textarea";
                c.color = 0;
                c.white = White::Pre;
                c.upper = false;
                c.align = Align::Left;
                if matches!(n.attr("type"), Some("checkbox" | "radio")) {
                    c.margin = [2.0, 2.0, 2.0, 3.0].map(em);
                } else if n.attr("type") != Some("range") {
                    c.bg = Some(0xFFFFFF);
                    c.border = [Side { w: PX, color: Some(0x767676), dash: false, on: true }; 4];
                    c.pad = [1.5; 4].map(|pt| Len { pct: 0.0, pt });
                }
                if n.attr("type") == Some("hidden") {
                    c.disp = None;
                }
            }
            "svg" | "img" | "progress" | "meter" => c.disp = InlineBlock,
            _ => {}
        }
    }

    fn apply(&self, decls: &[(&str, &str)], c: &mut Css, parent: &Css) {
        // font size first: em lengths of the others count from it
        let resolve = |v: &str| if v.contains("var(") { self.dom.css.resolve(v) } else { v.to_string() };
        let size = |v: &str| match v {
            "small" => Some(10.0),
            "medium" => Some(12.0),
            "large" => Some(13.5),
            "smaller" => Some(parent.size * 0.83),
            "larger" => Some(parent.size * 1.2),
            _ => len(v, parent.size).map(|l| l.of(parent.size)),
        };
        let weight = |v: &str| match v {
            "bold" | "bolder" => Some(true),
            "normal" | "lighter" => Some(false),
            _ => v.parse::<u32>().ok().map(|w| w >= 600),
        };
        let mono = |v: &str| ["mono", "consol", "courier", "menlo"].iter().any(|m| v.to_ascii_lowercase().contains(m));
        let line = |v: &str, size: f32| match v {
            "normal" => Some(Ok(1.35)),
            _ => v.parse::<f32>().ok().map(Ok).or_else(|| len(v, size).map(|l| Err(l.of(size)))),
        };
        for (k, v) in decls {
            match *k {
                "font-size" => {
                    if let Some(s) = size(&resolve(v)) {
                        c.size = s.clamp(1.0, 200.0);
                    }
                }
                "font" => {
                    let v = resolve(v);
                    if v.trim() == "inherit" {
                        (c.size, c.mono, c.bold, c.italic, c.line) = (parent.size, parent.mono, parent.bold, parent.italic, parent.line);
                        continue;
                    }
                    let w = words(&v);
                    let Some(i) = w.iter().position(|w| size(w.split('/').next().unwrap_or("")).is_some()) else { continue };
                    let (s, l) = w[i].split_once('/').unwrap_or((w[i], "normal"));
                    c.size = size(s).unwrap_or(c.size).clamp(1.0, 200.0);
                    c.line = line(l, c.size).unwrap_or(Ok(1.35));
                    c.bold = w[..i].iter().any(|w| weight(w) == Some(true));
                    c.italic = w[..i].contains(&"italic");
                    c.mono = w[i + 1..].iter().any(|w| mono(w));
                }
                "font-weight" => c.bold = weight(&resolve(v)).unwrap_or(c.bold),
                "font-family" => c.mono = if *v == "inherit" { parent.mono } else { mono(&resolve(v)) },
                _ => {}
            }
        }
        for (k, v) in decls {
            let v = resolve(v);
            let v = v.trim();
            let em = c.size;
            let sides = |v: &str| four(&words(v).into_iter().map(|w| len(w, em)).collect::<Option<Vec<_>>>()?);
            let side = |k: &str| ["top", "right", "bottom", "left"].iter().position(|s| k.contains(s));
            let l = || len(v, em);
            match *k {
                "display" => {
                    c.inline_flex = v.starts_with("inline-") && v != "inline-block";
                    c.disp = match v.trim_start_matches("inline-") {
                        "none" => Disp::None,
                        "inline" => Disp::Inline,
                        "block" if v != "block" => Disp::InlineBlock,
                        "flex" => Disp::Flex,
                        "grid" => Disp::Grid,
                        "table" => Disp::Table,
                        "contents" => Disp::Contents,
                        _ => Disp::Block,
                    };
                }
                "color" => {
                    if v == "inherit" {
                        c.color = parent.color;
                    } else if let Some(Some(x)) = color(v, parent.color) {
                        c.color = x;
                    }
                }
                "background" | "background-color" => {
                    if let Some(x) = words(v).into_iter().find_map(|w| color(w, c.color)) {
                        c.bg = x;
                    }
                }
                "accent-color" => c.accent = color(v, c.color).flatten().unwrap_or(c.accent),
                "font-style" => c.italic = v == "italic" || v == "oblique",
                "line-height" => c.line = line(v, em).unwrap_or(c.line),
                "text-align" => {
                    c.align = match v {
                        "center" => Align::Center,
                        "right" | "end" => Align::Right,
                        "inherit" => parent.align,
                        _ => Align::Left,
                    }
                }
                "vertical-align" => c.middle = v == "middle",
                "text-decoration" | "text-decoration-line" => {
                    c.underline = v.contains("underline");
                    c.strike = v.contains("line-through");
                }
                "text-transform" => c.upper = v == "uppercase",
                "white-space" => {
                    c.white = match v {
                        "nowrap" => White::Nowrap,
                        "pre" => White::Pre,
                        "pre-wrap" | "break-spaces" | "pre-line" => White::PreWrap,
                        _ => White::Normal,
                    }
                }
                "list-style" | "list-style-type" => c.bullets = !v.contains("none"),
                "visibility" => c.hidden = v == "hidden" || v == "collapse",
                "opacity" => c.opacity = parent.opacity * v.parse::<f32>().unwrap_or(1.0).clamp(0.0, 1.0),
                "cursor" => c.active |= v == "pointer",
                "width" => c.width = l(),
                "min-width" => c.min_w = l(),
                "max-width" => c.max_w = l(),
                "height" => c.height = l(),
                "min-height" => c.min_h = l().filter(|l| l.pct == 0.0).map_or(0.0, |l| l.pt).min(600.0),
                "box-sizing" => c.border_box = v == "border-box",
                "padding" => c.pad = sides(v).unwrap_or(c.pad),
                "margin" => {
                    if let Some(m) = four(&words(v).into_iter().map(|w| len(w, em)).collect::<Vec<_>>()) {
                        c.margin = m;
                    }
                }
                "border-radius" => c.radius = sides(v.split('/').next().unwrap_or("")).map_or(c.radius, |r| r.map(|l| l.of(100.0).min(400.0))),
                "gap" | "grid-gap" | "row-gap" | "column-gap" => {
                    let w: Vec<f32> = words(v).into_iter().filter_map(|w| len(w, em)).map(|l| l.of(100.0)).collect();
                    if let [a, ..] = w[..] {
                        let b = w.get(1).copied().unwrap_or(a);
                        match *k {
                            "row-gap" => c.gap[0] = a,
                            "column-gap" => c.gap[1] = a,
                            _ => c.gap = [a, b],
                        }
                    }
                }
                "flex-direction" => c.column = v.starts_with("column"),
                "flex-wrap" => c.wrap = v.starts_with("wrap"),
                "flex-flow" => (c.column, c.wrap) = (v.contains("column"), v.contains("wrap") && !v.contains("nowrap")),
                "flex-grow" => c.grow = v.parse().unwrap_or(0.0),
                "flex-basis" => c.basis = l(),
                "flex" => {
                    let w = words(v);
                    c.grow = match v {
                        "none" | "initial" => 0.0,
                        "auto" => 1.0,
                        _ => w.first().and_then(|w| w.parse().ok()).unwrap_or(1.0),
                    };
                    c.basis = w.iter().skip(1).rev().find_map(|w| len(w, em).filter(|_| w.ends_with(|c: char| c.is_alphabetic() || c == '%')));
                    if c.basis.is_none() && w.len() == 1 && v.parse::<f32>().is_ok() {
                        c.basis = Some(Len::default());
                    }
                }
                "justify-content" | "justify-items" => {
                    c.justify = match v {
                        "center" => b'c',
                        "flex-end" | "end" | "right" => b'e',
                        "space-between" => b'b',
                        "space-around" | "space-evenly" => b'a',
                        _ => b's',
                    }
                }
                "align-items" | "align-self" => {
                    let a = match v {
                        "center" => b'c',
                        "flex-end" | "end" => b'e',
                        "flex-start" | "start" => b's',
                        "baseline" => b'b',
                        _ => b'x',
                    };
                    if *k == "align-items" { c.items = a } else { c.self_align = Some(a) }
                }
                "grid-template-columns" => (c.tracks, c.fit) = tracks(v, em),
                "grid-column" => {
                    c.span = if let Some(n) = v.rsplit("span").next().filter(|_| v.contains("span")) {
                        n.trim().parse().unwrap_or(1)
                    } else if v.ends_with("-1") {
                        100
                    } else {
                        let n: Vec<usize> = v.split('/').filter_map(|p| p.trim().parse().ok()).collect();
                        if n.len() == 2 { n[1].saturating_sub(n[0]).max(1) } else { 1 }
                    }
                }
                "border-collapse" => c.collapse = v == "collapse",
                k if k.starts_with("border") => {
                    let which: Vec<usize> = side(k).map_or(vec![0, 1, 2, 3], |i| vec![i]);
                    let four_of = |v: &str| words(v).into_iter().map(str::to_string).collect::<Vec<_>>();
                    let vals = four_of(v);
                    let pick = |i: usize| four(&vals.iter().collect::<Vec<_>>()).map(|f| f[i].as_str()).unwrap_or(v);
                    for i in which {
                        let s = &mut c.border[i];
                        let width = |w: &str| match w {
                            "thin" => Some(PX),
                            "medium" => Some(2.25),
                            "thick" => Some(3.75),
                            _ => len(w, em).map(|l| l.pt.clamp(0.0, 100.0)),
                        };
                        if k.ends_with("color") {
                            s.color = color(pick(i), c.color).unwrap_or(s.color);
                        } else if k.ends_with("width") {
                            s.w = width(pick(i)).unwrap_or(s.w);
                        } else if k.ends_with("style") {
                            s.on = !matches!(pick(i), "none" | "hidden");
                            s.dash = matches!(pick(i), "dashed" | "dotted");
                            if s.on && s.w == 0.0 {
                                s.w = 2.25;
                            }
                        } else if !k.ends_with("radius") && !k.ends_with("spacing") && !k.ends_with("image") {
                            *s = Side { w: 2.25, color: Some(c.color), dash: false, on: false };
                            for w in &vals {
                                match &**w {
                                    "none" | "hidden" | "0" => *s = Side::default(),
                                    "solid" | "double" | "groove" | "ridge" | "inset" | "outset" => s.on = true,
                                    "dashed" | "dotted" => (s.on, s.dash) = (true, true),
                                    w => {
                                        if let Some(x) = width(w) {
                                            s.w = x;
                                        } else if let Some(x) = color(w, c.color) {
                                            s.color = x;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {
                    if let (Some(i), true) = (side(k), k.starts_with("padding-") || k.starts_with("margin-")) {
                        if k.starts_with('p') {
                            c.pad[i] = l().unwrap_or(c.pad[i]);
                        } else if v == "auto" {
                            c.margin[i] = None;
                        } else {
                            c.margin[i] = l().or(c.margin[i]);
                        }
                    }
                }
            }
        }
        for s in &mut c.border {
            if !s.on || s.color.is_none() {
                s.w = 0.0;
            }
        }
        if c.opacity < 0.999 {
            c.bg = c.bg.map(|b| fade(b, c.opacity));
            c.border.iter_mut().for_each(|s| s.color = s.color.map(|b| fade(b, c.opacity)));
        }
    }

    /// Text from `::before` or `::after`.
    fn pseudo(&self, id: Id, css: &Css, before: bool) -> Option<(String, Rc<Css>)> {
        let decls = self.dom.cascade(id, Some(before));
        let v = decls.iter().rev().find(|d| d.0 == "content")?.1.trim().to_string();
        let mut text = String::new();
        for w in words(&v) {
            if let Some(k) = w.strip_prefix("attr(").and_then(|a| a.strip_suffix(')')) {
                text.push_str(self.dom.n(id).attr(k.trim()).unwrap_or(""));
            }
        }
        if let Some(q) = v.strip_prefix(['"', '\'']).and_then(|s| s.strip_suffix(['"', '\''])) {
            // "\201C" is a character by its number
            let mut it = q.chars().peekable();
            while let Some(c) = it.next() {
                if c != '\\' {
                    text.push(c);
                    continue;
                }
                let mut hex = String::new();
                while hex.len() < 6 && it.peek().is_some_and(char::is_ascii_hexdigit) {
                    hex.extend(it.next());
                }
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(c) => {
                        text.push(c);
                        it.next_if_eq(&' ');
                    }
                    None => text.extend(it.next()),
                }
            }
        }
        if text.is_empty() {
            return None;
        }
        let mut c = css.inherit();
        self.apply(&decls, &mut c, css);
        (c.disp != Disp::None).then(|| (text, Rc::new(c)))
    }

    // ---------- text ----------

    /// The font that has `ch`, and how wide it is for a size of 1.
    fn glyph(&mut self, kind: FaceKind, ch: char) -> (FaceKind, f32) {
        if let Some(g) = self.adv.get(&(kind, ch)) {
            return *g;
        }
        let find = |fonts: &Fonts, k: FaceKind| {
            let f = Face::parse(fonts[k as usize].as_deref()?, 0).ok()?;
            f.glyph_index(ch).map(|_| (k, unit_adv(Some(&f), ch)))
        };
        let mut g = find(&self.fonts, kind).or_else(|| find(&self.fonts, FaceKind::Reg));
        if g.is_none() && ch as u32 > 0x7f && !ch.is_whitespace() {
            if self.fonts[FaceKind::Sym as usize].is_none() {
                if let Some(f) = crate::platform::symbol_font() {
                    let mut all = (*self.fonts).clone();
                    all[FaceKind::Sym as usize] = Some(f);
                    self.fonts = Arc::new(all);
                }
            }
            g = find(&self.fonts, FaceKind::Sym);
        }
        let g = g.unwrap_or_else(|| {
            let f = self.fonts[kind as usize].as_deref().and_then(|d| Face::parse(d, 0).ok());
            (kind, unit_adv(f.as_ref(), ch))
        });
        self.adv.insert((kind, ch), g);
        g
    }

    fn text_w(&mut self, s: &str, css: &Css) -> f32 {
        let k = css.kind();
        s.chars().map(|c| self.glyph(k, c).1).sum::<f32>() * css.size
    }

    /// Draws `s` from `x`, one item for each font it needs.
    fn draw(&mut self, s: &str, css: &Css, x: f32, baseline: f32) -> f32 {
        let mut x = x;
        let style = css.style();
        let mut run = String::new();
        let (mut kind, mut w) = (style.kind, 0.0);
        let mut put = |out: &mut Frag, run: &mut String, x: &mut f32, kind: FaceKind, w: &mut f32| {
            if !run.is_empty() {
                let text = std::mem::take(run);
                if !css.hidden {
                    out.items.push(Item::Text { x: *x, baseline, top: baseline - css.size * 0.95, bottom: baseline + css.size * 0.28, width: *w, text, style: Style { kind, ..style.clone() } });
                }
                *x += *w;
                *w = 0.0;
            }
        };
        for ch in s.chars() {
            let (k, a) = self.glyph(css.kind(), ch);
            if k != kind {
                put(&mut self.out, &mut run, &mut x, kind, &mut w);
                kind = k;
            }
            run.push(ch);
            w += a * css.size;
        }
        put(&mut self.out, &mut run, &mut x, kind, &mut w);
        x
    }

    /// Where the baseline sits below the top of a line this high.
    fn base(css: &Css, line_h: f32) -> f32 {
        (line_h - css.size * 1.2) / 2.0 + css.size * 0.95
    }

    /// Collects the text and boxes of inline children.
    fn inline(&mut self, id: Id, css: &Rc<Css>, node: Option<Id>, avail: f32, out: &mut Vec<Piece>) {
        self.depth += 1;
        if let Some((text, c)) = self.pseudo(id, css, true) {
            self.generated(text, c, avail, out);
        }
        if self.depth < MAX_DEPTH {
            for k in self.dom.n(id).kids.clone() {
                self.inline_one(k, css, node, avail, out);
            }
        }
        if let Some((text, c)) = self.pseudo(id, css, false) {
            self.generated(text, c, avail, out);
        }
        self.depth -= 1;
    }

    fn generated(&mut self, text: String, c: Rc<Css>, avail: f32, out: &mut Vec<Piece>) {
        let e = c.edges(avail);
        if !c.boxed() && e.iter().all(|e| *e == 0.0) {
            return out.push(Piece::Text { text, css: c, node: None });
        }
        let w = self.text_w(&text, &c);
        let frag = self.detached(|r| {
            let h = r.lines(vec![Piece::Text { text, css: c.clone(), node: None }], &c, e[3], e[0], w + 0.5);
            let (bw, bh) = (w + e[1] + e[3], h + e[0] + e[2]);
            r.frame(&c, 0, [0.0, 0.0, bw, bh]);
            (bw, bh)
        });
        let margin = std::array::from_fn(|i| c.margin(i, avail));
        out.push(Piece::Box { frag, margin });
    }

    fn inline_one(&mut self, k: Id, css: &Rc<Css>, node: Option<Id>, avail: f32, out: &mut Vec<Piece>) {
        let n = self.dom.n(k);
        if n.is_text() {
            return out.push(Piece::Text { text: n.text.clone(), css: css.clone(), node });
        }
        if &*n.tag == "br" {
            return out.push(Piece::Break);
        }
        let c = self.css_of(k, css);
        match c.disp {
            Disp::None => {}
            Disp::Contents => self.inline(k, &c, Some(k), avail, out),
            // a label with a background or a border is drawn as one box, unless it has to wrap
            Disp::Inline if !(c.boxed() && self.width_of(k, &c).1 <= avail) => {
                let (ml, mr) = (c.margin(3, avail) + c.edges(avail)[3], c.margin(1, avail) + c.edges(avail)[1]);
                let space = |w: f32| Piece::Box { frag: Frag { w, ..Default::default() }, margin: [0.0; 4] };
                if ml > 0.0 {
                    out.push(space(ml));
                }
                self.inline(k, &c, Some(k), avail, out);
                if mr > 0.0 {
                    out.push(space(mr));
                }
            }
            _ => {
                let e = c.edges(avail);
                let w = match c.width {
                    Some(l) if l.pct != 0.0 => l.of(avail) + if c.border_box { 0.0 } else { e[1] + e[3] },
                    _ => self.width_of(k, &c).1,
                }
                .min(avail - c.margin(1, avail) - c.margin(3, avail));
                let frag = self.item(k, &c, w.max(1.0), avail);
                out.push(Piece::Box { frag, margin: std::array::from_fn(|i| c.margin(i, avail)) });
            }
        }
    }

    /// Draws into a piece of its own.
    fn detached(&mut self, f: impl FnOnce(&mut Self) -> (f32, f32)) -> Frag {
        let outer = std::mem::take(&mut self.out);
        let (w, h) = f(self);
        let mut frag = std::mem::replace(&mut self.out, outer);
        (frag.w, frag.h) = (w, h);
        frag
    }

    /// An element as a box of exactly `w`, without its margins. `around` is what shares count from.
    fn item(&mut self, id: Id, css: &Rc<Css>, w: f32, around: f32) -> Frag {
        let mut c = (**css).clone();
        c.margin = [Some(Len::default()); 4];
        let e = c.edges(around);
        c.pad = std::array::from_fn(|i| Len { pct: 0.0, pt: e[i] - c.border[i].w });
        c.width = Some(Len { pct: 0.0, pt: w });
        c.border_box = true;
        (c.min_w, c.max_w) = (None, None);
        if c.disp == Disp::Inline {
            c.disp = Disp::InlineBlock;
        }
        let c = Rc::new(c);
        self.detached(|r| (w, r.block(id, &c, 0.0, 0.0, w)))
    }

    /// Breaks pieces into lines `w` wide and draws them; gives the height.
    fn lines(&mut self, pieces: Vec<Piece>, css: &Rc<Css>, x: f32, y: f32, w: f32) -> f32 {
        enum T { Word(String, Rc<Css>, Option<Id>), Space(Rc<Css>, Option<Id>), Box(Frag, [f32; 4]), Break }
        let mut toks: Vec<(T, f32)> = Vec::new();
        let mut spaced = true;
        for p in pieces {
            match p {
                Piece::Break => {
                    toks.push((T::Break, 0.0));
                    spaced = true;
                }
                Piece::Box { frag, margin } => {
                    let w = frag.w + margin[1] + margin[3];
                    // an empty box is only distance, which does not end a run of spaces
                    if frag.h > 0.0 || !frag.items.is_empty() {
                        spaced = false;
                    }
                    toks.push((T::Box(frag, margin), w));
                }
                Piece::Text { text, css, node } => {
                    let text = if css.upper { text.to_uppercase() } else { text };
                    let mut word = |r: &mut Self, s: &str, toks: &mut Vec<(T, f32)>| {
                        if !s.is_empty() {
                            let w = r.text_w(s, &css);
                            toks.push((T::Word(s.to_string(), css.clone(), node), w));
                        }
                    };
                    match css.white {
                        White::Pre | White::PreWrap => {
                            for (i, l) in text.split('\n').enumerate() {
                                if i > 0 {
                                    toks.push((T::Break, 0.0));
                                }
                                let l = l.replace('\t', "    ").replace('\r', "");
                                // paper does not scroll sideways, so a line too long for it wraps
                                if css.white == White::Pre && self.text_w(&l, &css) <= w {
                                    word(self, &l, &mut toks);
                                } else {
                                    l.split_inclusive(' ').for_each(|s| word(self, s, &mut toks));
                                }
                            }
                            spaced = false;
                        }
                        White::Normal | White::Nowrap => {
                            let mut from = 0;
                            let space = |c: char| c.is_ascii_whitespace();
                            while from < text.len() {
                                let rest = &text[from..];
                                if rest.starts_with(space) {
                                    if !spaced {
                                        let w = self.text_w(" ", &css);
                                        if css.white == White::Nowrap {
                                            toks.push((T::Word(" ".into(), css.clone(), node), w));
                                        } else {
                                            toks.push((T::Space(css.clone(), node), w));
                                        }
                                        spaced = true;
                                    }
                                    from += rest.len() - rest.trim_start_matches(space).len();
                                } else {
                                    let end = rest.find(space).unwrap_or(rest.len());
                                    word(self, &rest[..end], &mut toks);
                                    spaced = false;
                                    from += end;
                                }
                            }
                        }
                    }
                }
            }
        }
        // cut into lines: words without a space between them stay together
        let mut lines: Vec<Vec<(T, f32)>> = vec![Vec::new()];
        let mut cur = 0.0;
        let mut it = toks.into_iter().peekable();
        while let Some((t, tw)) = it.next() {
            match t {
                T::Break => {
                    lines.push(Vec::new());
                    cur = 0.0;
                }
                T::Space(..) => {
                    if lines.last().is_some_and(|l| !l.is_empty()) {
                        lines.last_mut().unwrap_or(&mut Vec::new()).push((t, tw));
                        cur += tw;
                    }
                }
                t => {
                    let mut unit = vec![(t, tw)];
                    let mut uw = tw;
                    while matches!(unit.last(), Some((T::Word(..), _))) && matches!(it.peek(), Some((T::Word(a, c, _), _)) if !(matches!(c.white, White::Pre | White::PreWrap) && a.trim().is_empty())) {
                        if matches!(unit.last(), Some((T::Word(a, c, _), _)) if matches!(c.white, White::Pre | White::PreWrap) && a.ends_with(' ')) {
                            break;
                        }
                        let Some(n) = it.next() else { break };
                        uw += n.1;
                        unit.push(n);
                    }
                    if cur > 0.0 && cur + uw > w + 0.1 {
                        lines.push(Vec::new());
                        cur = 0.0;
                    }
                    for (t, tw) in unit {
                        match t {
                            T::Word(s, c, n) if cur + tw > w + 0.1 && tw > w * 0.5 => {
                                // longer than a line: cut anywhere
                                let mut part = String::new();
                                let mut pw = 0.0;
                                for ch in s.chars() {
                                    let a = self.glyph(c.kind(), ch).1 * c.size;
                                    if cur + pw + a > w && cur + pw > 0.0 {
                                        if let Some(l) = lines.last_mut() {
                                            l.push((T::Word(std::mem::take(&mut part), c.clone(), n), pw));
                                        }
                                        lines.push(Vec::new());
                                        (cur, pw) = (0.0, 0.0);
                                    }
                                    part.push(ch);
                                    pw += a;
                                }
                                if let Some(l) = lines.last_mut() {
                                    l.push((T::Word(part, c, n), pw));
                                }
                                cur += pw;
                            }
                            t => {
                                if let Some(l) = lines.last_mut() {
                                    l.push((t, tw));
                                }
                                cur += tw;
                            }
                        }
                    }
                }
            }
        }
        // a break at the very end does not start another line
        if lines.len() > 1 && lines.last().is_some_and(Vec::is_empty) {
            lines.pop();
        }
        if lines.len() == 1 && lines[0].iter().all(|t| matches!(&t.0, T::Space(..)) || matches!(&t.0, T::Box(f, _) if f.items.is_empty() && f.h == 0.0)) {
            return 0.0;
        }
        let mut at = y;
        for mut line in lines {
            while matches!(line.last(), Some((T::Space(..), _))) {
                line.pop();
            }
            // height above and below the baseline
            let strut = css.line_h();
            let mut up = Self::base(css, strut);
            let mut down = strut - up;
            for (t, _) in &line {
                let (a, b) = match t {
                    T::Word(_, c, _) | T::Space(c, _) => {
                        let h = c.line_h();
                        (Self::base(c, h), h - Self::base(c, h))
                    }
                    T::Box(f, m) if f.h > 0.0 => {
                        let b = f.base.unwrap_or(f.h);
                        (b + m[0], f.h - b + m[2])
                    }
                    _ => continue,
                };
                up = up.max(a);
                down = down.max(b);
            }
            let total: f32 = line.iter().map(|t| t.1).sum();
            let mut cx = x + match css.align {
                Align::Left => 0.0,
                Align::Center => ((w - total) / 2.0).max(0.0),
                Align::Right => (w - total).max(0.0),
            };
            let baseline = at + up;
            if self.out.base.is_none() {
                self.out.base = Some(baseline);
            }
            let mut i = 0;
            while i < line.len() {
                // neighbours with the same style are one piece of text
                let (first, rest) = line[i..].split_at(1);
                match &first[0].0 {
                    T::Word(_, c, n) | T::Space(c, n) => {
                        let same = rest.iter().take_while(|t| matches!(&t.0, T::Word(_, d, m) | T::Space(d, m) if Rc::ptr_eq(c, d) && n == m)).count();
                        let mut s = String::new();
                        let mut tw = 0.0;
                        for (t, w) in &line[i..=i + same] {
                            s.push_str(if let T::Word(s, ..) = t { s } else { " " });
                            tw += w;
                        }
                        let (c, n) = (c.clone(), *n);
                        if let Some(bg) = c.bg.filter(|_| n.is_some()) {
                            self.out.rect([cx - 1.0, baseline - c.size, cx + tw + 1.0, baseline + c.size * 0.3], bg);
                        }
                        self.draw(&s, &c, cx, baseline - c.raise);
                        if let Some(n) = n {
                            self.out.hits.push(Hit { rect: [cx, at, cx + tw, at + up + down], node: n, active: c.active, track: None });
                        }
                        cx += tw;
                        i += same + 1;
                    }
                    T::Box(..) => {
                        let (t, w) = std::mem::replace(&mut line[i], (T::Break, 0.0));
                        if let T::Box(f, m) = t {
                            let b = f.base.unwrap_or(f.h);
                            self.out.add(f, cx + m[3], baseline - b);
                        }
                        cx += w;
                        i += 1;
                    }
                    T::Break => i += 1,
                }
            }
            let h = (up + down).max(0.0);
            self.out.solid.push((at, at + h, true));
            at += h;
        }
        at - y
    }

    // ---------- widths ----------

    /// The narrowest and the widest an element wants to be, with border and padding.
    fn width_of(&mut self, id: Id, css: &Rc<Css>) -> (f32, f32) {
        if let Some(w) = self.widths.get(&id) {
            return *w;
        }
        self.depth += 1;
        let e = css.edges(0.0);
        let edges = e[1] + e[3];
        let tag = self.dom.n(id).tag.clone();
        let (mut lo, mut hi) = if self.depth > MAX_DEPTH {
            (0.0, 0.0)
        } else if let Some((w, _)) = self.control_size(id, css) {
            (w, w)
        } else if &*tag == "svg" {
            let (w, _) = self.svg_size(id);
            (w.min(60.0), w)
        } else {
            match css.disp {
                Disp::Flex | Disp::Grid => {
                    let parts = self.parts(id, css, 1e5);
                    let gap = css.gap[1];
                    let mut sizes = Vec::new();
                    for p in &parts {
                        sizes.push(match p {
                            Part::El(k, c) => {
                                let w = self.width_of(*k, c);
                                let m = c.margin(1, 0.0) + c.margin(3, 0.0);
                                (w.0 + m, w.1 + m)
                            }
                            Part::Loose(p) => self.pieces_width(p),
                        });
                    }
                    let lo = sizes.iter().map(|s| s.0).fold(0.0, f32::max);
                    let hi = sizes.iter().map(|s| s.1).fold(0.0, f32::max);
                    if css.disp == Disp::Grid {
                        let n = if css.tracks.iter().any(|t| t.auto_fill) { 1 } else { css.tracks.len().max(1) };
                        let sum = |auto: f32| (0..n).map(|i| css.tracks.get(i).and_then(|t| t.min).filter(|m| m.pct == 0.0 && m.pt > 0.0).map_or(auto, |m| m.pt)).sum::<f32>() + gap * (n - 1) as f32;
                        (sum(lo), sum(hi))
                    } else if css.column {
                        (lo, hi)
                    } else {
                        let gaps = gap * sizes.len().saturating_sub(1) as f32;
                        let sum = |f: fn(&(f32, f32)) -> f32| sizes.iter().map(f).sum::<f32>() + gaps;
                        (if css.wrap { lo } else { sum(|s| s.0) }, sum(|s| s.1))
                    }
                }
                Disp::Table => {
                    let t = self.table(id, css);
                    let lap = if css.collapse { t.line } else { -1.5 };
                    let sum = |f: fn(&(f32, f32)) -> f32| t.cols.iter().map(f).sum::<f32>() - lap * t.cols.len().saturating_sub(1) as f32;
                    (sum(|c| c.0), sum(|c| c.1))
                }
                _ => {
                    let (mut lo, mut hi) = (0.0f32, 0.0f32);
                    let mut run = Vec::new();
                    self.block_parts(id, css, 1e5, &mut |r, p| match p {
                        Part::El(k, c) => {
                            let w = r.width_of(k, &c);
                            let m = c.margin(1, 0.0) + c.margin(3, 0.0);
                            lo = lo.max(w.0 + m);
                            hi = hi.max(w.1 + m);
                        }
                        Part::Loose(p) => run.push(p),
                    });
                    for p in run {
                        let w = self.pieces_width(&p);
                        lo = lo.max(w.0);
                        hi = hi.max(w.1);
                    }
                    (lo, hi)
                }
            }
        };
        if self.control_size(id, css).is_none() {
            lo += edges;
            hi += edges;
        }
        let fixed = |l: Option<Len>| l.filter(|l| l.pct == 0.0).map(|l| l.pt + if css.border_box { 0.0 } else { edges });
        if let Some(w) = fixed(css.width) {
            (lo, hi) = (w, w);
        }
        if let Some(m) = fixed(css.max_w) {
            (lo, hi) = (lo.min(m), hi.min(m));
        }
        if let Some(m) = fixed(css.min_w) {
            (lo, hi) = (lo.max(m), hi.max(m));
        }
        self.depth -= 1;
        // rounding must not push the last word to a new line
        let r = (lo, (hi + 0.2).max(lo));
        self.widths.insert(id, r);
        r
    }

    fn pieces_width(&mut self, pieces: &[Piece]) -> (f32, f32) {
        let (mut lo, mut hi, mut line, mut word) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut spaced = true;
        for p in pieces {
            match p {
                Piece::Break => {
                    hi = hi.max(line);
                    (line, word, spaced) = (0.0, 0.0, true);
                }
                Piece::Box { frag, margin } => {
                    let w = frag.w + margin[1] + margin[3];
                    line += w;
                    lo = lo.max(w);
                    word = 0.0;
                    spaced = false;
                }
                Piece::Text { text, css, .. } => {
                    let text = if css.upper { text.to_uppercase() } else { text.clone() };
                    let pre = matches!(css.white, White::Pre | White::PreWrap);
                    for ch in text.chars() {
                        if pre && ch == '\n' {
                            hi = hi.max(line);
                            (line, word) = (0.0, 0.0);
                            continue;
                        }
                        let space = ch.is_ascii_whitespace();
                        if space && !pre {
                            if spaced {
                                continue;
                            }
                            spaced = true;
                        } else {
                            spaced = false;
                        }
                        let a = self.glyph(css.kind(), if space { ' ' } else { ch }).1 * css.size;
                        line += a;
                        if space && matches!(css.white, White::Normal | White::PreWrap) {
                            word = 0.0;
                        } else {
                            word += a;
                            lo = lo.max(word);
                        }
                    }
                }
            }
        }
        (lo.min(hi.max(line)), hi.max(line))
    }

    // ---------- blocks ----------

    /// Children of a flex or grid box.
    fn parts(&mut self, id: Id, css: &Rc<Css>, avail: f32) -> Vec<Part> {
        let mut out = Vec::new();
        let loose = |r: &mut Self, p: Option<(String, Rc<Css>)>, out: &mut Vec<Part>| {
            if let Some((t, c)) = p {
                let mut v = Vec::new();
                r.generated(t, c, avail, &mut v);
                out.push(Part::Loose(v));
            }
        };
        let p = self.pseudo(id, css, true);
        loose(self, p, &mut out);
        self.part_list(id, css, &mut out, 0);
        let p = self.pseudo(id, css, false);
        loose(self, p, &mut out);
        out
    }

    fn part_list(&mut self, id: Id, css: &Rc<Css>, out: &mut Vec<Part>, depth: usize) {
        for k in self.dom.n(id).kids.clone() {
            let n = self.dom.n(k);
            if n.is_text() {
                if !n.text.trim().is_empty() {
                    out.push(Part::Loose(vec![Piece::Text { text: n.text.clone(), css: css.clone(), node: None }]));
                }
                continue;
            }
            let c = self.css_of(k, css);
            match c.disp {
                Disp::None => {}
                Disp::Contents if depth < 20 => self.part_list(k, &c, out, depth + 1),
                _ => out.push(Part::El(k, c)),
            }
        }
    }

    /// Children of a normal block: blocks one by one, the text between them in runs.
    fn block_parts(&mut self, id: Id, css: &Rc<Css>, avail: f32, f: &mut dyn FnMut(&mut Self, Part)) {
        let mut run: Vec<Piece> = Vec::new();
        if let Some((t, c)) = self.pseudo(id, css, true) {
            self.generated(t, c, avail, &mut run);
        }
        let closed = &*self.dom.n(id).tag == "details" && self.dom.n(id).attr("open").is_none();
        for k in self.dom.n(id).kids.clone() {
            let n = self.dom.n(k);
            if closed && &*n.tag != "summary" {
                continue;
            }
            if n.is_element() && &*n.tag != "br" {
                let c = self.css_of(k, css);
                // a block inside a span would be lost in a line, so such a span counts as a block
                if c.is_block() || (c.disp == Disp::Inline && self.holds_block(k, &c, 0)) {
                    if !run.is_empty() {
                        f(self, Part::Loose(std::mem::take(&mut run)));
                    }
                    f(self, Part::El(k, c));
                    continue;
                }
            }
            self.inline_one(k, css, None, avail, &mut run);
        }
        if let Some((t, c)) = self.pseudo(id, css, false) {
            self.generated(t, c, avail, &mut run);
        }
        if !run.is_empty() {
            f(self, Part::Loose(run));
        }
    }

    fn holds_block(&mut self, id: Id, css: &Rc<Css>, depth: usize) -> bool {
        depth < 8
            && self.dom.elements(id).into_iter().any(|k| {
                let c = self.css_of(k, css);
                c.is_block() || (c.disp == Disp::Inline && self.holds_block(k, &c, depth + 1))
            })
    }

    fn children(&mut self, id: Id, css: &Rc<Css>, x: f32, y: f32, w: f32) -> f32 {
        let mut at = y;
        let mut below = 0.0f32;
        let list = matches!(&*self.dom.n(id).tag, "ul" | "ol" | "menu");
        let mut number = self.dom.n(id).attr("start").and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
        self.block_parts(id, css, w, &mut |r, p| match p {
            Part::Loose(p) => {
                let h = r.lines(p, css, x, at + below, w);
                if h > 0.0 {
                    at += below + h;
                    below = 0.0;
                }
            }
            Part::El(k, c) => {
                let (mt, mb) = (c.margin(0, w), c.margin(2, w));
                // margins between blocks overlap, they do not add up
                at += if mt < 0.0 || below < 0.0 { mt + below } else { mt.max(below) };
                let (items, solids) = (r.out.items.len(), r.out.solid.len());
                let h = r.block(k, &c, x, at, w);
                let tag = r.dom.n(k).tag.clone();
                if list && &*tag == "li" {
                    if c.bullets {
                        let ordered = &*r.dom.n(id).tag == "ol";
                        number = r.dom.n(k).attr("value").and_then(|v| v.parse().ok()).unwrap_or(number);
                        r.marker(&c, if ordered { Some(number) } else { None }, x, items, at);
                    }
                    number += 1;
                }
                // a heading stays with what comes after it
                if tag.len() == 2 && tag.starts_with('h') && h < 150.0 {
                    r.out.solid.truncate(solids.max(0));
                    r.out.solid.push((at, at + h + mb + 34.0, true));
                }
                at += h;
                below = mb;
            }
        });
        (at + below.max(0.0) - y).max(0.0)
    }

    fn marker(&mut self, c: &Rc<Css>, number: Option<i64>, x: f32, from: usize, top: f32) {
        let first = self.out.items[from..].iter().find_map(|i| if let Item::Text { baseline, .. } = i { Some(*baseline) } else { None });
        let base = first.filter(|b| *b < top + c.line_h() * 3.0).unwrap_or(top + Self::base(c, c.line_h()));
        match number {
            Some(n) => {
                let s = format!("{n}.");
                let w = self.text_w(&s, c);
                self.draw(&s, c, x - w - 4.0, base);
            }
            None => {
                let r = c.size * 0.17;
                self.out.path(PathBuilder::from_circle(x - c.size * 0.75, base - c.size * 0.32, r), Some(c.color), None);
            }
        }
    }

    /// Background and border, put under everything drawn from item `from` on.
    fn frame(&mut self, c: &Css, from: usize, r: [f32; 4]) {
        if c.hidden || !c.boxed() || r[2] <= r[0] || r[3] <= r[1] {
            return;
        }
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        let mut under = Vec::new();
        let b = &c.border;
        if b.iter().all(|s| *s == b[0]) {
            let t = b[0].w;
            let stroke = (t > 0.0).then(|| (b[0].color.unwrap_or(0), t, b[0].dash.then(|| (vec![t * 3.0, t * 2.0], 0.0))));
            let rad = c.radius.map(|r| (r - t / 2.0).max(0.0));
            under.extend(path_item(rounded_rect_path(r[0] + t / 2.0, r[1] + t / 2.0, w - t, h - t, rad), c.bg, stroke));
        } else {
            if let Some(bg) = c.bg {
                under.extend(path_item(rounded_rect_path(r[0], r[1], w, h, c.radius), Some(bg), None));
            }
            let t = b.map(|s| s.w);
            let lines = [[r[0], r[1], r[2], r[1] + t[0]], [r[2] - t[1], r[1], r[2], r[3]], [r[0], r[3] - t[2], r[2], r[3]], [r[0], r[1], r[0] + t[3], r[3]]];
            for (i, l) in lines.into_iter().enumerate().filter(|(i, _)| t[*i] > 0.0) {
                let col = b[i].color.unwrap_or(0);
                if !b[i].dash {
                    under.push(Item::Rect { r: l, color: col });
                    continue;
                }
                let mut pb = PathBuilder::new();
                let m = t[i] / 2.0;
                if i % 2 == 0 {
                    pb.move_to(l[0], l[1] + m);
                    pb.line_to(l[2], l[1] + m);
                } else {
                    pb.move_to(l[0] + m, l[1]);
                    pb.line_to(l[0] + m, l[3]);
                }
                under.extend(path_item(pb.finish(), None, Some((col, t[i], Some((vec![t[i] * 3.0, t[i] * 2.0], 0.0))))));
            }
        }
        self.out.items.splice(from..from, under);
    }

    /// Draws an element as a block at `x`, `y` in a space `w` wide; gives its height without margins.
    fn block(&mut self, id: Id, css: &Rc<Css>, x: f32, y: f32, w: f32) -> f32 {
        self.depth += 1;
        let fill_h = std::mem::take(&mut self.fill_h);
        let around_h = self.around_h.take();
        let h = if self.depth < MAX_DEPTH { self.block_in(id, css, x, y, w, fill_h, around_h) } else { 0.0 };
        self.around_h = around_h;
        self.depth -= 1;
        h
    }

    #[allow(clippy::too_many_arguments)]
    fn block_in(&mut self, id: Id, css: &Rc<Css>, x: f32, y: f32, w: f32, fill_h: f32, around_h: Option<f32>) -> f32 {
        let c = &**css;
        let e = c.edges(w);
        let edges = e[1] + e[3];
        let (ml, mr) = (c.margin(3, w), c.margin(1, w));
        let grow = if c.border_box { 0.0 } else { edges };
        let tag = self.dom.n(id).tag.clone();
        let control = self.control_size(id, css);
        let shrink = matches!(c.disp, Disp::Table | Disp::InlineBlock) || c.inline_flex || control.is_some() || &*tag == "svg";
        let mut bw = match c.width {
            Some(l) => l.of(w) + grow,
            None if shrink => self.width_of(id, css).1.min(w - ml - mr),
            None => w - ml - mr,
        };
        if let Some(m) = c.max_w {
            bw = bw.min(m.of(w) + grow);
        }
        if let Some(m) = c.min_w {
            bw = bw.max(m.of(w) + grow);
        }
        bw = bw.max(edges).max(0.0);
        let spare = (w - bw - ml - mr).max(0.0);
        let x = x + ml + match (c.margin[3].is_none(), c.margin[1].is_none()) {
            (true, true) => spare / 2.0,
            (true, false) => spare,
            _ => 0.0,
        };
        let (items, hits) = (self.out.items.len(), self.out.hits.len());
        let set_h = c.height.and_then(|l| if l.pct == 0.0 { Some(l.pt) } else { around_h.map(|h| l.of(h)) }).map(|h| (h - if c.border_box { e[0] + e[2] } else { 0.0 }).max(0.0));
        let (cx, cy, cw) = (x + e[3], y + e[0], (bw - edges).max(0.0));
        let mut track = None;
        let inner = if control.is_some() {
            let (h, t) = self.control(id, css, cx, cy, cw);
            track = t;
            h
        } else if &*tag == "svg" {
            self.svg(id, css, cx, cy, cw)
        } else {
            self.around_h = set_h;
            match c.disp {
                Disp::Flex if !c.column => self.flex(id, css, cx, cy, cw),
                Disp::Flex => {
                    let mut at = cy;
                    for (i, p) in self.parts(id, css, cw).into_iter().enumerate() {
                        at += if i > 0 { c.gap[0] } else { 0.0 };
                        match p {
                            Part::Loose(p) => at += self.lines(p, css, cx, at, cw),
                            Part::El(k, kc) => {
                                let (a, b) = (kc.margin(0, cw), kc.margin(2, cw));
                                let room = cw - kc.margin(1, cw) - kc.margin(3, cw);
                                let side = kc.self_align.unwrap_or(c.items);
                                let iw = match kc.width {
                                    Some(l) => l.of(cw) + if kc.border_box { 0.0 } else { kc.edges(cw)[1] + kc.edges(cw)[3] },
                                    None if side == b'x' => room,
                                    None => self.width_of(k, &kc).1.min(room),
                                };
                                let f = self.item(k, &kc, iw, cw);
                                let dx = match side { b'c' => (room - iw) / 2.0, b'e' => room - iw, _ => 0.0 };
                                let h = f.h;
                                self.out.add(f, cx + kc.margin(3, cw) + dx, at + a);
                                at += a + h + b;
                            }
                        }
                    }
                    at - cy
                }
                Disp::Grid => self.grid(id, css, cx, cy, cw),
                Disp::Table => self.draw_table(id, css, cx, cy, cw),
                _ => self.children(id, css, cx, cy, cw),
            }
        };
        let mut h = set_h.unwrap_or(0.0).max(if set_h.is_some() && inner > 0.0 && control.is_none() { inner } else if set_h.is_some() { 0.0 } else { inner });
        h = h.max((c.min_h - if c.border_box { e[0] + e[2] } else { 0.0 }).max(0.0));
        let bh = (h + e[0] + e[2]).max(fill_h);
        let r = [x, y, x + bw, y + bh];
        self.frame(c, items, r);
        if self.view.focus == Some(id) && self.dom.n(id).is_element() {
            self.out.path(rounded_rect_path(x - 1.5, y - 1.5, bw + 3.0, bh + 3.0, [1.0; 4]), None, Some((c.accent, 1.5, None)));
        }
        self.out.hits.insert(hits, Hit { rect: r, node: id, active: c.active, track });
        if c.boxed() {
            self.out.solid.push((y, y + bh, false));
        }
        bh
    }

    fn flex(&mut self, id: Id, css: &Rc<Css>, x: f32, y: f32, w: f32) -> f32 {
        struct It { part: Part, lo: f32, w: f32, grow: f32, m: [f32; 4], auto: [bool; 2] }
        let mut rows: Vec<Vec<It>> = vec![Vec::new()];
        let mut used = 0.0;
        for p in self.parts(id, css, w) {
            let it = match p {
                Part::El(k, c) => {
                    let (lo, hi) = self.width_of(k, &c);
                    let e = c.edges(w);
                    let grow = if c.border_box { 0.0 } else { e[1] + e[3] };
                    let mut want = c.basis.or(c.width).map_or(hi, |l| (l.of(w) + grow).max(if c.basis.is_some() { lo } else { 0.0 }));
                    if let Some(m) = c.max_w {
                        want = want.min(m.of(w) + grow);
                    }
                    if let Some(m) = c.min_w {
                        want = want.max(m.of(w) + grow);
                    }
                    It { lo: lo.min(want), w: want, grow: c.grow, m: std::array::from_fn(|i| c.margin(i, w)), auto: [c.margin[3].is_none(), c.margin[1].is_none()], part: Part::El(k, c) }
                }
                Part::Loose(p) => {
                    let (lo, hi) = self.pieces_width(&p);
                    It { lo, w: hi + 0.2, grow: 0.0, m: [0.0; 4], auto: [false; 2], part: Part::Loose(p) }
                }
            };
            let iw = it.w + it.m[1] + it.m[3];
            let row = rows.len() - 1;
            if css.wrap && !rows[row].is_empty() && used + css.gap[1] + iw > w + 0.1 {
                rows.push(vec![it]);
                used = iw;
            } else {
                used += iw + if rows[row].is_empty() { 0.0 } else { css.gap[1] };
                rows[row].push(it);
            }
        }
        let mut at = y;
        for (i, mut row) in rows.into_iter().enumerate() {
            if row.is_empty() {
                continue;
            }
            if i > 0 {
                at += css.gap[0];
            }
            let n = row.len() as f32;
            let gaps = css.gap[1] * (n - 1.0);
            let sum = |r: &[It]| r.iter().map(|i| i.w + i.m[1] + i.m[3]).sum::<f32>() + gaps;
            let over = sum(&row) - w;
            if over > 0.0 {
                let room: f32 = row.iter().map(|i| i.w - i.lo).sum();
                let k = if room > 0.0 { (over / room).min(1.0) } else { 0.0 };
                row.iter_mut().for_each(|i| i.w -= (i.w - i.lo) * k);
                // still too wide, so even the narrowest have to give way
                let left = sum(&row) - w;
                let all: f32 = row.iter().map(|i| i.w).sum();
                if left > 0.5 && all > 0.0 {
                    row.iter_mut().for_each(|i| i.w = (i.w - left * i.w / all).max(1.0));
                }
            } else {
                let g: f32 = row.iter().map(|i| i.grow).sum();
                if g > 0.0 {
                    row.iter_mut().for_each(|i| i.w += -over * i.grow / g.max(1.0));
                }
            }
            let mut spare = (w - sum(&row)).max(0.0);
            let autos = row.iter().map(|i| i.auto[0] as u8 + i.auto[1] as u8).sum::<u8>() as f32;
            let push = if autos > 0.0 { std::mem::take(&mut spare) / autos } else { 0.0 };
            let (mut cx, between) = match css.justify {
                b'c' => (spare / 2.0, 0.0),
                b'e' => (spare, 0.0),
                b'b' if n > 1.0 => (0.0, spare / (n - 1.0)),
                b'a' => (spare / n / 2.0, spare / n),
                _ => (0.0, 0.0),
            };
            cx += x;
            let mut frags = Vec::new();
            for it in row {
                let (f, side, refill) = match it.part {
                    Part::El(k, c) => {
                        let f = self.item(k, &c, it.w, w);
                        let side = c.self_align.unwrap_or(css.items);
                        (f, side, (side == b'x' && c.boxed() && c.height.is_none()).then_some((k, c)))
                    }
                    Part::Loose(p) => {
                        let f = self.detached(|r| (it.w, r.lines(p, css, 0.0, 0.0, it.w)));
                        (f, css.items, None)
                    }
                };
                frags.push((f, side, refill, it.w, it.m, it.auto));
            }
            let base = frags.iter().filter(|f| f.1 == b'b').map(|f| f.0.base.unwrap_or(f.0.h) + f.4[0]).fold(0.0, f32::max);
            let mut rh = frags.iter().map(|f| f.0.h + f.4[0] + f.4[2] + if f.1 == b'b' { base - f.0.base.unwrap_or(f.0.h) - f.4[0] } else { 0.0 }).fold(0.0, f32::max);
            if let Some(h) = self.around_h.filter(|_| !css.wrap) {
                rh = rh.max(h);
            }
            for (mut f, side, refill, iw, m, auto) in frags {
                if let Some((k, c)) = refill.filter(|_| f.h + m[0] + m[2] < rh - 0.5 && self.depth < 30) {
                    self.fill_h = rh - m[0] - m[2];
                    f = self.item(k, &c, iw, w);
                }
                let room = rh - f.h - m[0] - m[2];
                let dy = match side {
                    b'c' => room / 2.0,
                    b'e' => room,
                    b'b' => base - f.base.unwrap_or(f.h) - m[0],
                    _ => 0.0,
                };
                cx += m[3] + if auto[0] { push } else { 0.0 };
                self.out.add(f, cx, at + m[0] + dy);
                cx += iw + m[1] + if auto[1] { push } else { 0.0 } + css.gap[1] + between;
            }
            at += rh;
        }
        at - y
    }

    fn grid(&mut self, id: Id, css: &Rc<Css>, x: f32, y: f32, w: f32) -> f32 {
        let parts = self.parts(id, css, w);
        let gap = css.gap[1];
        let mut cols: Vec<Track> = css.tracks.iter().filter(|t| !t.auto_fill).copied().collect();
        let auto: Vec<Track> = css.tracks.iter().filter(|t| t.auto_fill).copied().collect();
        if !auto.is_empty() {
            let fixed = |t: &Track| t.min.or(t.max).map_or(60.0, |l| l.of(w)).max(1.0) + gap;
            let room = w + gap - cols.iter().map(fixed).sum::<f32>();
            let mut n = ((room / auto.iter().map(fixed).sum::<f32>() + 0.001) as usize).clamp(1, 50);
            if css.fit {
                n = n.min(parts.len().div_ceil(auto.len())).max(1);
            }
            (0..n).for_each(|_| cols.extend(&auto));
        }
        if cols.is_empty() {
            cols.push(Track { min: None, max: None, fr: 1.0, auto_fill: false });
        }
        let n = cols.len();
        // where everything goes
        let mut cells = Vec::new();
        let (mut row, mut col) = (0, 0);
        for p in parts {
            let span = if let Part::El(_, c) = &p { c.span.clamp(1, n) } else { 1 };
            if col + span > n {
                (row, col) = (row + 1, 0);
            }
            cells.push((p, row, col, span));
            col += span;
        }
        // column widths: fixed ones, then those as wide as their content, then shares of the rest
        let mut ws: Vec<(f32, f32)> = cols.iter().map(|t| (t.min.map_or(0.0, |l| l.of(w)), t.max.map_or(0.0, |l| l.of(w)))).collect();
        for (p, _, c, _) in cells.iter().filter(|c| c.3 == 1) {
            let t = cols[*c];
            if t.max.is_some() || (t.fr > 0.0 && t.min.is_some()) {
                continue;
            }
            let (lo, hi) = match p {
                Part::El(k, kc) => {
                    let m = kc.margin(1, w) + kc.margin(3, w);
                    let s = self.width_of(*k, kc);
                    (s.0 + m, s.1 + m)
                }
                Part::Loose(p) => self.pieces_width(p),
            };
            ws[*c] = (ws[*c].0.max(lo), ws[*c].1.max(hi));
        }
        let gaps = gap * (n - 1) as f32;
        let mut size: Vec<f32> = (0..n).map(|i| if cols[i].fr > 0.0 { 0.0 } else { ws[i].1.max(ws[i].0) }).collect();
        let fr: f32 = cols.iter().map(|t| t.fr).sum();
        let mut left = w - gaps - size.iter().sum::<f32>();
        if left < 0.0 {
            // shrink the content sized columns
            let room: f32 = (0..n).filter(|&i| cols[i].max.is_none() && cols[i].fr == 0.0).map(|i| ws[i].1 - ws[i].0).sum();
            if room > 0.0 {
                let k = (-left / room).min(1.0);
                (0..n).filter(|&i| cols[i].max.is_none() && cols[i].fr == 0.0).for_each(|i| size[i] -= (ws[i].1 - ws[i].0) * k);
            }
            left = 0.0;
        }
        if fr > 0.0 {
            // a share never goes below its smallest size
            let mut taken = vec![false; n];
            loop {
                let free: f32 = (0..n).filter(|&i| cols[i].fr > 0.0 && !taken[i]).map(|i| cols[i].fr).sum();
                let rest = left - (0..n).filter(|&i| taken[i]).map(|i| ws[i].0).sum::<f32>();
                let Some(i) = (0..n).find(|&i| cols[i].fr > 0.0 && !taken[i] && (rest / free * cols[i].fr) < ws[i].0) else {
                    (0..n).filter(|&i| cols[i].fr > 0.0).for_each(|i| size[i] = if taken[i] { ws[i].0 } else { (rest / free * cols[i].fr).max(1.0) });
                    break;
                };
                taken[i] = true;
            }
        } else if cols.iter().all(|t| t.max.is_none()) {
            (0..n).for_each(|i| size[i] += left.max(0.0) / n as f32);
        }
        let xs: Vec<f32> = (0..n).map(|i| x + size[..i].iter().sum::<f32>() + gap * i as f32).collect();
        let mut at = y;
        let mut cells = cells.into_iter().peekable();
        while let Some(&(_, row, ..)) = cells.peek() {
            let mut frags = Vec::new();
            while let Some((p, _, col, span)) = cells.next_if(|c| c.1 == row) {
                let cw = size[col..col + span].iter().sum::<f32>() + gap * (span - 1) as f32;
                match p {
                    Part::El(k, c) => {
                        let m: [f32; 4] = std::array::from_fn(|i| c.margin(i, cw));
                        let room = cw - m[1] - m[3];
                        let side = c.self_align.unwrap_or(css.items);
                        let e = c.edges(cw);
                        let iw = c.width.map_or(if matches!(&*self.dom.n(k).tag, "input" | "select" | "button" | "svg") { self.width_of(k, &c).1.min(room) } else { room }, |l| (l.of(cw) + if c.border_box { 0.0 } else { e[1] + e[3] }).min(room));
                        let f = self.item(k, &c, iw, cw);
                        frags.push((f, xs[col] + m[3], m, side, (side == b'x' && c.boxed()).then_some((k, c, iw, cw))));
                    }
                    Part::Loose(p) => {
                        let f = self.detached(|r| (cw, r.lines(p, css, 0.0, 0.0, cw)));
                        frags.push((f, xs[col], [0.0; 4], css.items, None));
                    }
                }
            }
            let rh = frags.iter().map(|f| f.0.h + f.2[0] + f.2[2]).fold(0.0, f32::max);
            for (mut f, fx, m, side, refill) in frags {
                if let Some((k, c, iw, cw)) = refill.filter(|_| f.h + m[0] + m[2] < rh - 0.5 && self.depth < 30) {
                    self.fill_h = rh - m[0] - m[2];
                    f = self.item(k, &c, iw, cw);
                }
                let room = rh - f.h - m[0] - m[2];
                let dy = match side { b'c' => room / 2.0, b'e' => room, _ => 0.0 };
                self.out.add(f, fx, at + m[0] + dy);
            }
            at += rh + css.gap[0];
        }
        (at - css.gap[0] - y).max(0.0)
    }

    // ---------- tables ----------

    fn table(&mut self, id: Id, css: &Rc<Css>) -> Table {
        let mut t = Table { rows: Vec::new(), captions: Vec::new(), cols: Vec::new(), line: 0.0 };
        self.table_rows(id, css, &mut t, 0);
        // a cell over several rows keeps its columns in the rows below
        let mut taken: Vec<usize> = Vec::new();
        for r in &mut t.rows {
            let mut col = 0;
            for c in &mut r.1 {
                while taken.get(col).is_some_and(|&n| n > 0) {
                    col += 1;
                }
                c.col = col;
                taken.resize(taken.len().max(col + c.span), 0);
                taken[col..col + c.span].iter_mut().for_each(|n| *n = c.rows);
                col += c.span;
            }
            taken.iter_mut().for_each(|n| *n = n.saturating_sub(1));
        }
        t.cols = vec![(0.0, 0.0); taken.len()];
        for pass in 0..2 {
            for r in 0..t.rows.len() {
                for i in 0..t.rows[r].1.len() {
                    let (k, c, col, span) = {
                        let c = &t.rows[r].1[i];
                        (c.id, c.css.clone(), c.col, c.span)
                    };
                    t.line = t.line.max(c.border[3].w);
                    if (span > 1) != (pass == 1) {
                        continue;
                    }
                    let (lo, hi) = self.width_of(k, &c);
                    let part = &mut t.cols[col..col + span];
                    let have = part.iter().fold((0.0, 0.0), |a, c| (a.0 + c.0, a.1 + c.1));
                    part.iter_mut().for_each(|p| *p = (p.0 + (lo - have.0).max(0.0) / span as f32, p.1 + (hi - have.1).max(0.0) / span as f32));
                }
            }
        }
        t
    }

    fn table_rows(&mut self, id: Id, css: &Rc<Css>, t: &mut Table, depth: usize) {
        for k in self.dom.elements(id) {
            let c = self.css_of(k, css);
            if c.disp == Disp::None {
                continue;
            }
            match &*self.dom.n(k).tag {
                "tr" => {
                    let mut cells = Vec::new();
                    for d in self.dom.elements(k) {
                        let dc = self.css_of(d, &c);
                        if dc.disp != Disp::None {
                            let num = |a: &str| self.dom.n(d).attr(a).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 100);
                            cells.push(Cell { id: d, css: dc, col: 0, span: num("colspan"), rows: num("rowspan") });
                        }
                    }
                    t.rows.push((k, cells, c));
                }
                "caption" => t.captions.push((k, c)),
                "thead" | "tbody" | "tfoot" if depth < 3 => self.table_rows(k, &c, t, depth + 1),
                _ => {}
            }
        }
    }

    fn draw_table(&mut self, id: Id, css: &Rc<Css>, x: f32, y: f32, w: f32) -> f32 {
        let t = self.table(id, css);
        let mut at = y;
        for (k, c) in &t.captions {
            at += self.block(*k, c, x, at, w);
        }
        let n = t.cols.len();
        if n == 0 {
            return at - y;
        }
        // lines shared by two cells, or the space between them
        let lap = if css.collapse { t.line } else { -1.5 };
        let room = w + lap * (n - 1) as f32;
        let (lo, hi) = t.cols.iter().fold((0.0, 0.0), |a, c| (a.0 + c.0, a.1 + c.1));
        let size: Vec<f32> = if hi <= room {
            // spare width goes to the wide columns first
            t.cols.iter().map(|c| c.1 + (room - hi) * if hi > 0.0 { c.1 / hi } else { 1.0 / n as f32 }).collect()
        } else if lo < room {
            t.cols.iter().map(|c| c.0 + (c.1 - c.0) * (room - lo) / (hi - lo)).collect()
        } else {
            t.cols.iter().map(|c| c.0 * room / lo).collect()
        };
        let xs: Vec<f32> = (0..n).map(|i| x + size[..i].iter().sum::<f32>() - lap * i as f32).collect();
        // heights first, then everything in place
        let mut frags = Vec::new();
        let mut high = vec![0.0f32; t.rows.len()];
        for (r, (_, cells, rc)) in t.rows.iter().enumerate() {
            high[r] = rc.height.filter(|h| h.pct == 0.0).map_or(0.0, |h| h.pt);
            for c in cells {
                let cw = size[c.col..c.col + c.span].iter().sum::<f32>() - lap * (c.span - 1) as f32;
                let f = self.item(c.id, &c.css, cw, cw);
                if c.rows == 1 {
                    high[r] = high[r].max(f.h);
                }
                frags.push((r, c, f, cw));
            }
        }
        for (r, c, f, _) in &frags {
            let last = (r + c.rows).min(high.len());
            let have: f32 = high[*r..last].iter().sum::<f32>() - lap * (last - r - 1) as f32;
            if f.h > have {
                high[last - 1] += f.h - have;
            }
        }
        let tops: Vec<f32> = (0..high.len()).map(|i| at + high[..i].iter().sum::<f32>() - lap * i as f32).collect();
        for (i, (k, _, rc)) in t.rows.iter().enumerate() {
            let r = [x, tops[i], xs[n - 1] + size[n - 1], tops[i] + high[i]];
            if let Some(bg) = rc.bg {
                self.out.rect(r, bg);
            }
            self.out.hits.push(Hit { rect: r, node: *k, active: rc.active, track: None });
            self.out.solid.push((r[1], r[3], false));
        }
        for (r, c, mut f, cw) in frags {
            let last = (r + c.rows).min(high.len());
            let h = tops[last - 1] + high[last - 1] - tops[r];
            let dy = if c.css.middle { ((h - f.h) / 2.0).max(0.0) } else { 0.0 };
            if f.h < h - 0.5 {
                if c.css.boxed() {
                    self.fill_h = h;
                    let inner = dy;
                    f = self.item(c.id, &c.css, cw, cw);
                    // the frame and its hit stay, the content moves to the middle
                    let skip = f.items.len().min(1);
                    shift_items(&mut f.items[skip..], 0.0, inner);
                    f.hits.iter_mut().skip(1).for_each(|h| (h.rect[1], h.rect[3]) = (h.rect[1] + inner, h.rect[3] + inner));
                    self.out.add(f, xs[c.col], tops[r]);
                    continue;
                }
                self.out.add(f, xs[c.col], tops[r] + dy);
                continue;
            }
            self.out.add(f, xs[c.col], tops[r]);
        }
        at = tops.last().copied().unwrap_or(at) + high.last().copied().unwrap_or(0.0);
        at - y
    }

    // ---------- form controls ----------

    /// Width with border and padding, and height without them, of what is drawn by hand here.
    fn control_size(&mut self, id: Id, css: &Rc<Css>) -> Option<(f32, f32)> {
        let n = self.dom.n(id);
        let e = css.edges(0.0);
        let edges = e[1] + e[3];
        let line = css.size * 1.35;
        Some(match &*n.tag {
            "input" => match n.attr("type").unwrap_or("text") {
                "checkbox" | "radio" => (10.0, 10.0),
                "range" => (97.0, 13.0),
                "color" => (36.0 + edges, 16.0),
                "button" | "submit" | "reset" => {
                    let v = self.button_text(id);
                    (self.text_w(&v, css) + edges + 8.0, line)
                }
                _ => {
                    let size = n.attr("size").and_then(|s| s.parse::<f32>().ok()).unwrap_or(20.0);
                    ((size * css.size * 0.55).min(400.0) + edges, line)
                }
            },
            "textarea" => {
                let num = |k: &str, d: f32| n.attr(k).and_then(|s| s.parse::<f32>().ok()).unwrap_or(d).clamp(1.0, 60.0);
                (num("cols", 20.0) * css.size * 0.55 + edges, num("rows", 2.0) * css.line_h())
            }
            "select" => {
                let mut w = 20.0f32;
                for o in self.dom.options(id) {
                    let t = self.option_text(o);
                    w = w.max(self.text_w(&t, css));
                }
                (w + edges + 15.0, line)
            }
            "progress" | "meter" => (120.0, 12.0),
            "img" => {
                let t = n.attr("alt").unwrap_or("").to_string();
                (if t.is_empty() { 0.0 } else { self.text_w(&t, css) + 8.0 }, if t.is_empty() { 0.0 } else { line })
            }
            _ => return None,
        })
    }

    fn button_text(&self, id: Id) -> String {
        let n = self.dom.n(id);
        n.attr("value").map(str::to_string).unwrap_or_else(|| if n.attr("type") == Some("reset") { "Reset".into() } else { "Submit".into() })
    }

    fn option_text(&self, o: Id) -> String {
        self.dom.text_content(o).split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Draws a control into its box; gives the height and, for a slider, its track.
    fn control(&mut self, id: Id, css: &Rc<Css>, x: f32, y: f32, w: f32) -> (f32, Option<(f32, f32)>) {
        let h = self.control_size(id, css).map_or(0.0, |s| s.1);
        let n = self.dom.n(id);
        let (tag, kind) = (n.tag.clone(), n.attr("type").unwrap_or("text").to_string());
        let off = n.attr("disabled").is_some();
        let accent = if off { 0xB0B0B0 } else { css.accent };
        let baseline = y + css.size * 1.02;
        self.out.solid.push((y - 4.0, y + h + 4.0, true));
        match (&*tag, &*kind) {
            ("input", "checkbox" | "radio") => {
                let on = self.dom.checked(id);
                let r = if kind == "radio" { 5.0 } else { 1.5 };
                let ring = if on { accent } else { 0x767676 };
                let fill = if on && kind == "checkbox" { accent } else { 0xFFFFFF };
                self.out.path(rounded_rect_path(x + 0.5, y + 0.5, 9.0, 9.0, [r; 4]), Some(fill), Some((ring, 1.0, None)));
                if on && kind == "radio" {
                    self.out.path(PathBuilder::from_circle(x + 5.0, y + 5.0, 2.6), Some(accent), None);
                } else if on {
                    let mut pb = PathBuilder::new();
                    pb.move_to(x + 2.5, y + 5.2);
                    pb.line_to(x + 4.3, y + 7.0);
                    pb.line_to(x + 7.6, y + 3.2);
                    self.out.path(pb.finish(), None, Some((0xFFFFFF, 1.3, None)));
                }
                self.out.base = Some(y + 9.0);
                return (h, None);
            }
            ("input", "range") => {
                let (lo, hi, _) = self.dom.range(id);
                let v: f64 = self.dom.value(id).parse().unwrap_or(lo);
                let k = if hi > lo { ((v - lo) / (hi - lo)) as f32 } else { 0.0 };
                let (a, b, my) = (x + 5.5, x + w - 5.5, y + h / 2.0);
                let at = a + (b - a) * k.clamp(0.0, 1.0);
                self.out.path(rounded_rect_path(x, my - 2.0, w, 4.0, [2.0; 4]), Some(0xE2E2E2), Some((0xB5B5B5, 0.5, None)));
                self.out.path(rounded_rect_path(x, my - 2.0, at - x, 4.0, [2.0; 4]), Some(accent), None);
                self.out.path(PathBuilder::from_circle(at, my, 5.5), Some(accent), None);
                self.out.base = Some(my + 4.0);
                return (h, Some((a, b)));
            }
            ("input", "color") => self.out.rect([x, y, x + w, y + h], color(&self.dom.value(id), 0).flatten().unwrap_or(0)),
            ("input", "button" | "submit" | "reset") => {
                let t = self.button_text(id);
                let tw = self.text_w(&t, css);
                self.draw(&t, css, x + (w - tw) / 2.0, baseline);
            }
            ("progress" | "meter", _) => {
                let num = |k: &str, d: f32| self.dom.n(id).attr(k).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(d);
                let k = (num("value", 0.0) / num("max", 1.0).max(1e-6)).clamp(0.0, 1.0);
                self.out.path(rounded_rect_path(x, y + 2.0, w, 8.0, [4.0; 4]), Some(0xE2E2E2), None);
                self.out.path(rounded_rect_path(x, y + 2.0, w * k, 8.0, [4.0; 4]), Some(accent), None);
            }
            ("img", _) => {
                let t = self.dom.n(id).attr("alt").unwrap_or("").to_string();
                if !t.is_empty() {
                    self.out.path(rounded_rect_path(x, y, w, h, [2.0; 4]), None, Some((0xB0B0B0, 0.75, None)));
                    self.draw(&t, css, x + 4.0, baseline);
                }
            }
            ("select", _) => {
                let opts = self.dom.options(id);
                let sel = self.dom.selected(id);
                let t = sel.and_then(|i| opts.get(i)).map(|&o| self.option_text(o)).unwrap_or_default();
                self.clipped(&t, css, x + 1.0, baseline, w - 13.0);
                let mut pb = PathBuilder::new();
                let (ax, ay) = (x + w - 9.0, y + h / 2.0 - 1.5);
                pb.move_to(ax, ay);
                pb.line_to(ax + 3.5, ay + 3.5);
                pb.line_to(ax + 7.0, ay);
                self.out.path(pb.finish(), None, Some((css.color, 1.2, None)));
                if self.view.open == Some(id) {
                    // the list opens in place, pushing down what is below
                    let mut at = y + h + 4.0;
                    self.out.rect([x - 2.0, at - 2.0, x + w + 2.0, at - 1.5], 0xB0B0B0);
                    for (i, &o) in opts.iter().enumerate() {
                        let mut c = (**css).clone();
                        if sel == Some(i) {
                            self.out.rect([x - 2.0, at, x + w + 2.0, at + h + 3.0], accent);
                            c.color = 0xFFFFFF;
                        }
                        let t = self.option_text(o);
                        self.clipped(&t, &c, x + 1.0, at + css.size * 1.02 + 1.5, w);
                        self.out.hits.push(Hit { rect: [x - 2.0, at, x + w + 2.0, at + h + 3.0], node: o, active: true, track: None });
                        self.out.solid.push((at, at + h + 3.0, true));
                        at += h + 3.0;
                    }
                    self.out.base = Some(baseline);
                    return (at - y, None);
                }
            }
            _ => {
                let v = self.dom.value(id);
                let focus = self.view.focus == Some(id);
                let caret = self.view.caret.min(v.chars().count());
                let area = &*tag == "textarea";
                let shown = if v.is_empty() {
                    let mut c = (**css).clone();
                    c.color = 0x757575;
                    if area {
                        c.white = White::PreWrap;
                    }
                    let c = Rc::new(c);
                    let t = self.dom.n(id).attr("placeholder").unwrap_or("").to_string();
                    if area {
                        self.lines(vec![Piece::Text { text: t, css: c.clone(), node: None }], &c, x, y, w)
                    } else {
                        self.clipped(&t, &c, x, baseline, w);
                        0.0
                    }
                } else {
                    0.0
                };
                let v = if kind == "password" { "\u{2022}".repeat(v.chars().count()) } else { v };
                if !area {
                    // keep the caret in view when the text is longer than the field
                    let before: String = v.chars().take(caret).collect();
                    let bw = self.text_w(&before, css);
                    let total = self.text_w(&v, css);
                    let (mut skip, mut gone) = (0, 0.0);
                    if focus && bw > w - 4.0 {
                        for ch in v.chars() {
                            if bw - gone <= w - 4.0 {
                                break;
                            }
                            gone += self.glyph(css.kind(), ch).1 * css.size;
                            skip += 1;
                        }
                    }
                    let rest: String = v.chars().skip(skip).collect();
                    let dx = match css.align {
                        Align::Center if total < w => (w - total) / 2.0,
                        Align::Right if total < w => w - total,
                        _ => 0.0,
                    };
                    self.clipped(&rest, css, x + dx, baseline, w - dx);
                    if focus {
                        let cx = x + dx + bw - gone;
                        self.out.rect([cx, y, cx + 1.0, y + h], css.color);
                    }
                } else {
                    let lh = css.line_h();
                    let mut at = y;
                    let mut seen = 0;
                    for (line, hard) in self.wrap_text(&v, css, w) {
                        let k = line.chars().count();
                        self.draw(line.trim_end_matches('\n'), css, x, at + Self::base(css, lh));
                        if focus && caret >= seen && (caret < seen + k || (caret == seen + k && !hard)) {
                            let before: String = line.chars().take(caret - seen).collect();
                            let cx = x + self.text_w(&before, css);
                            self.out.rect([cx, at + 1.0, cx + 1.0, at + lh - 1.0], css.color);
                        }
                        self.out.solid.push((at, at + lh, true));
                        seen += k;
                        at += lh;
                    }
                    self.out.base = Some(y + Self::base(css, lh));
                    return (h.max(at - y).max(shown), None);
                }
            }
        }
        self.out.base = Some(baseline);
        (h, None)
    }

    /// Lines of a text box. The flag says the line ends with a line break, which it still holds.
    fn wrap_text(&mut self, s: &str, css: &Css, w: f32) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        for para in s.split_inclusive('\n') {
            let mut line = String::new();
            let mut lw = 0.0;
            for word in para.split_inclusive(' ') {
                let ww = self.text_w(word.trim_end(), css);
                if lw > 0.0 && lw + ww > w {
                    out.push((std::mem::take(&mut line), false));
                    lw = 0.0;
                }
                for ch in word.chars() {
                    let a = if ch == '\n' { 0.0 } else { self.glyph(css.kind(), ch).1 * css.size };
                    if lw + a > w && lw > 0.0 && ch != ' ' {
                        out.push((std::mem::take(&mut line), false));
                        lw = 0.0;
                    }
                    line.push(ch);
                    lw += a;
                }
            }
            let hard = line.ends_with('\n');
            out.push((line, hard));
        }
        if s.is_empty() || s.ends_with('\n') {
            out.push((String::new(), false));
        }
        out
    }

    /// Draws as much of `s` as fits.
    fn clipped(&mut self, s: &str, css: &Css, x: f32, baseline: f32, w: f32) {
        let mut end = s.len();
        let mut used = 0.0;
        for (i, ch) in s.char_indices() {
            used += self.glyph(css.kind(), ch).1 * css.size;
            if used > w + 0.5 {
                end = i;
                break;
            }
        }
        self.draw(&s[..end], css, x, baseline);
    }

    // ---------- drawings ----------

    /// Wanted width and height over width.
    fn svg_size(&self, id: Id) -> (f32, f32) {
        let num = |k: &str| self.dom.n(id).attr(k).and_then(|v| len(v, 12.0).map(|l| l.pt).filter(|p| *p > 0.0).or_else(|| v.trim().parse::<f32>().ok().map(|n| n * PX)));
        let vb = self.view_box(id);
        let w = num("width").or(vb.map(|b| b[2] * PX)).unwrap_or(225.0).clamp(1.0, 4000.0);
        let ratio = vb.map_or_else(|| num("height").unwrap_or(112.0) / w, |b| b[3] / b[2]);
        (w, ratio.clamp(0.001, 1000.0))
    }

    fn view_box(&self, id: Id) -> Option<[f32; 4]> {
        let n: Vec<f32> = self.dom.n(id).attr("viewbox")?.split(|c: char| c.is_whitespace() || c == ',').filter_map(|x| x.parse().ok()).collect();
        <[f32; 4]>::try_from(n).ok().filter(|b| b[2] > 0.0 && b[3] > 0.0)
    }

    fn svg(&mut self, id: Id, css: &Rc<Css>, x: f32, y: f32, w: f32) -> f32 {
        let (_, ratio) = self.svg_size(id);
        let room = PAGE_H as f32 - 2.0 * MARGIN - 20.0;
        let w = w.min(room / ratio);
        let h = w * ratio;
        let vb = self.view_box(id).unwrap_or([0.0, 0.0, w / PX, h / PX]);
        let sc = w / vb[2];
        let xf = Transform::from_row(sc, 0.0, 0.0, sc, x - vb[0] * sc, y - vb[1] * sc);
        let ink = Ink { fill: Some(0), stroke: None, width: 1.0, dash: None, off: 0.0, anchor: 0, opacity: css.opacity, head: None };
        self.out.solid.push((y, y + h, true));
        self.draw_kids(id, css, &ink, xf, 0);
        h
    }

    fn draw_kids(&mut self, id: Id, css: &Rc<Css>, ink: &Ink, xf: Transform, depth: usize) {
        if depth < 40 {
            for k in self.dom.elements(id) {
                self.draw_shape(k, css, ink, xf, depth + 1);
            }
        }
    }

    fn draw_shape(&mut self, id: Id, parent: &Rc<Css>, ink: &Ink, xf: Transform, depth: usize) {
        let n = self.dom.n(id);
        let tag = n.tag.clone();
        if matches!(&*tag, "defs" | "marker" | "clippath" | "title" | "desc" | "style" | "mask" | "pattern" | "symbol" | "lineargradient" | "radialgradient" | "filter") {
            return;
        }
        // attributes are the weakest rules, then the style sheet, then the style attribute
        let mut decls: Vec<(String, String)> = Vec::new();
        for k in ["fill", "stroke", "stroke-width", "stroke-dasharray", "stroke-dashoffset", "font-size", "font-weight", "font-family", "font-style", "text-anchor", "opacity", "fill-opacity", "stroke-opacity", "display", "visibility", "color"] {
            if let Some(v) = n.attr(k) {
                // plain numbers are lengths of the drawing
                let v = if k == "font-size" && v.parse::<f32>().is_ok() { format!("{v}px") } else { v.to_string() };
                decls.push((k.to_string(), v));
            }
        }
        decls.extend(self.dom.cascade(id, None).into_iter().map(|(k, v)| (k.to_string(), self.dom.css.resolve(v))));
        let refs: Vec<(&str, &str)> = decls.iter().map(|d| (d.0.as_str(), d.1.as_str())).collect();
        let mut c = parent.inherit();
        self.apply(&refs, &mut c, parent);
        if c.disp == Disp::None || c.hidden || n.attr("hidden").is_some() {
            return;
        }
        c.opacity = 1.0;
        let listens = n.attr("onclick").is_some() || n.listeners.iter().any(|l| l.kind == "click");
        c.active |= listens;
        let num = |v: &str| len(v, 12.0).map(|l| l.pt / PX).filter(|p| *p != 0.0).or_else(|| v.trim().parse::<f32>().ok());
        let mut ink = ink.clone();
        let (mut fa, mut sa) = (1.0, 1.0);
        for (k, v) in &decls {
            match &**k {
                "fill" => ink.fill = color(v, c.color).unwrap_or(ink.fill),
                "stroke" => ink.stroke = color(v, c.color).unwrap_or(ink.stroke),
                "stroke-width" => ink.width = num(v).unwrap_or(ink.width).max(0.0),
                "stroke-dasharray" => ink.dash = parse_svg_dasharray(v),
                "stroke-dashoffset" => ink.off = num(v).unwrap_or(0.0),
                "text-anchor" => ink.anchor = match &**v { "middle" => 1, "end" => 2, _ => 0 },
                "opacity" => ink.opacity *= v.trim().parse::<f32>().unwrap_or(1.0).clamp(0.0, 1.0),
                "fill-opacity" => fa = v.trim().parse().unwrap_or(1.0),
                "stroke-opacity" => sa = v.trim().parse().unwrap_or(1.0),
                _ => {}
            }
        }
        if let Some(m) = n.attr("marker-end").and_then(|m| m.split('#').nth(1)).map(|m| m.trim_end_matches([')', '"', '\'']).to_string()) {
            let inner = self.dom.by_id(&m).and_then(|m| self.dom.elements(m).first().copied());
            ink.head = inner.map(|p| self.dom.n(p).attr("fill").and_then(|f| color(f, c.color)).flatten().unwrap_or(0));
        }
        let xf = n.attr("transform").map_or(xf, |t| xf.pre_concat(parse_svg_transform(t)));
        let sc = (xf.sx * xf.sy - xf.kx * xf.ky).abs().sqrt();
        let c = Rc::new(c);
        let at = |k: &str| self.dom.n(id).attr(k).and_then(num).unwrap_or(0.0);
        let mut pb = PathBuilder::new();
        let mut closed = true;
        match &*tag {
            "g" | "svg" | "a" | "switch" => return self.draw_kids(id, &c, &ink, xf, depth),
            "text" => return self.svg_text(id, &c, &ink, xf, sc),
            "rect" => {
                let (w, h) = (at("width"), at("height"));
                let r = at("rx").max(at("ry"));
                if let Some(p) = rounded_rect_path(at("x"), at("y"), w, h, [r; 4]) {
                    pb.push_path(&p);
                }
            }
            "circle" => pb.push_circle(at("cx"), at("cy"), at("r").max(0.0)),
            "ellipse" => {
                let (cx, cy, rx, ry) = (at("cx"), at("cy"), at("rx"), at("ry"));
                if let Some(r) = SkRect::from_ltrb(cx - rx, cy - ry, cx + rx, cy + ry) {
                    pb.push_oval(r);
                }
            }
            "line" => {
                closed = false;
                pb.move_to(at("x1"), at("y1"));
                pb.line_to(at("x2"), at("y2"));
            }
            "polyline" | "polygon" => {
                let pts: Vec<f32> = n.attr("points").unwrap_or("").split(|c: char| c.is_whitespace() || c == ',').filter_map(|x| x.parse().ok()).collect();
                for (i, p) in pts.chunks_exact(2).enumerate() {
                    if i == 0 { pb.move_to(p[0], p[1]) } else { pb.line_to(p[0], p[1]) }
                }
                if &*tag == "polygon" && pts.len() >= 4 {
                    pb.close();
                }
            }
            "path" => parse_svg_path(n.attr("d").unwrap_or(""), &mut pb),
            _ => return self.draw_kids(id, &c, &ink, xf, depth),
        }
        let Some(path) = pb.finish() else { return };
        if let Some(col) = ink.head {
            self.arrow_head(&path, xf, ink.width * sc, fade(col, ink.opacity));
        }
        let Some(path) = path.transform(xf) else { return };
        let b = path.bounds();
        let fill = ink.fill.filter(|_| closed).map(|f| fade(f, ink.opacity * fa));
        let stroke = ink.stroke.filter(|_| ink.width > 0.0).map(|s| (fade(s, ink.opacity * sa), ink.width * sc, ink.dash.clone().map(|d| (d.iter().map(|v| v * sc).collect(), ink.off * sc))));
        self.out.path(Some(path), fill, stroke);
        let p = if c.active { 3.0 } else { 0.0 };
        self.out.hits.push(Hit { rect: [b.left() - p, b.top() - p, b.right() + p, b.bottom() + p], node: id, active: c.active, track: None });
    }

    /// The point of an arrow at the end of a line, in the direction the line arrives.
    fn arrow_head(&mut self, path: &tiny_skia::Path, xf: Transform, width: f32, col: u32) {
        let mut pts: Vec<tiny_skia::Point> = path.points().to_vec();
        xf.map_points(&mut pts);
        let Some((&e, rest)) = pts.split_last() else { return };
        let Some(s) = rest.iter().rev().find(|p| (p.x - e.x).hypot(p.y - e.y) > 0.1) else { return };
        let l = (e.x - s.x).hypot(e.y - s.y);
        let (dx, dy) = ((e.x - s.x) / l, (e.y - s.y) / l);
        let k = (width * 3.2).clamp(4.0, 12.0);
        let mut pb = PathBuilder::new();
        pb.move_to(e.x + dx, e.y + dy);
        pb.line_to(e.x - dx * k - dy * k * 0.5, e.y - dy * k + dx * k * 0.5);
        pb.line_to(e.x - dx * k + dy * k * 0.5, e.y - dy * k - dx * k * 0.5);
        pb.close();
        self.out.path(pb.finish(), Some(col), None);
    }

    fn svg_text(&mut self, id: Id, css: &Rc<Css>, ink: &Ink, xf: Transform, sc: f32) {
        // pieces: the text itself and each tspan with its own place and look
        let mut parts: Vec<(String, Rc<Css>, Ink, Option<f32>, Option<f32>, f32)> = Vec::new();
        for k in self.dom.n(id).kids.clone() {
            let n = self.dom.n(k);
            if n.is_text() {
                let t: String = n.text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
                parts.push((t, css.clone(), ink.clone(), None, None, 0.0));
            } else if &*n.tag == "tspan" {
                let mut c = css.inherit();
                let mut decls: Vec<(&str, &str)> = ["font-size", "font-weight", "font-family", "font-style"].iter().filter_map(|k| n.attr(k).map(|v| (*k, v))).collect();
                decls.extend(self.dom.cascade(k, None));
                self.apply(&decls, &mut c, css);
                let mut i = ink.clone();
                if let Some(f) = decls.iter().rev().find(|d| d.0 == "fill").map(|d| d.1).or(n.attr("fill")) {
                    i.fill = color(&self.dom.css.resolve(f), c.color).unwrap_or(i.fill);
                }
                let em = c.size;
                let num = |k: &str| n.attr(k).and_then(|v| v.trim_end_matches("px").trim_end_matches("em").trim().parse::<f32>().ok().map(|x| if v.ends_with("em") { x * em / PX } else { x }));
                parts.push((self.dom.text_content(k), Rc::new(c), i, num("x"), num("y"), num("dy").unwrap_or(0.0)));
            }
        }
        let num = |k: &str| self.dom.n(id).attr(k).and_then(|v| v.split_whitespace().next()).and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).unwrap_or(0.0);
        let (mut x, mut y) = (num("x") + num("dx"), num("y") + num("dy"));
        let middle = self.dom.n(id).attr("dominant-baseline").is_some_and(|v| v == "middle" || v == "central");
        // sizes are CSS pixels of the drawing
        let size = |c: &Css| c.size / PX * sc;
        let mut i = 0;
        while i < parts.len() {
            let end = parts[i + 1..].iter().position(|p| p.3.is_some()).map_or(parts.len(), |p| i + 1 + p);
            x = parts[i].3.unwrap_or(x);
            let first = parts[i..end].iter().map(|p| p.0.as_str()).collect::<String>();
            if first.trim().is_empty() {
                i = end;
                continue;
            }
            parts[i].0 = parts[i].0.trim_start().to_string();
            parts[end - 1].0 = parts[end - 1].0.trim_end().to_string();
            let mut total = 0.0;
            for p in &parts[i..end] {
                total += self.text_w(&p.0, &p.1) / p.1.size * size(&p.1);
            }
            let mut p = [tiny_skia::Point::from_xy(x, y)];
            xf.map_points(&mut p);
            let mut px = p[0].x - total * ink.anchor as f32 / 2.0;
            let from = px;
            let mut h = 0.0f32;
            for (t, c, ink, _, py, dy) in &parts[i..end] {
                y = py.unwrap_or(y) + dy;
                let mut q = [tiny_skia::Point::from_xy(x, y)];
                xf.map_points(&mut q);
                let mut c = (**c).clone();
                c.size = size(&c).clamp(1.0, 200.0);
                c.underline = false;
                c.opacity = 1.0;
                h = h.max(c.size);
                if let Some(f) = ink.fill {
                    c.color = fade(f, ink.opacity);
                    px = self.draw(t, &c, px, q[0].y + if middle { c.size * 0.35 } else { 0.0 });
                }
            }
            self.out.hits.push(Hit { rect: [from, p[0].y - h, px, p[0].y + h * 0.3], node: id, active: css.active, track: None });
            i = end;
        }
    }
}

#[derive(Clone)]
struct Ink {
    fill: Option<u32>,
    stroke: Option<u32>,
    width: f32,
    dash: Option<Vec<f32>>,
    off: f32,
    /// 0 start, 1 middle, 2 end
    anchor: u8,
    opacity: f32,
    head: Option<u32>,
}

struct Cell { id: Id, css: Rc<Css>, col: usize, span: usize, rows: usize }

struct Table {
    rows: Vec<(Id, Vec<Cell>, Rc<Css>)>,
    captions: Vec<(Id, Rc<Css>)>,
    cols: Vec<(f32, f32)>,
    /// the widest line between cells
    line: f32,
}
