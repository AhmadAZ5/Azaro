//! Content stream interpreter and vector renderer (paths, colours, clips,
//! transparency constants, blend modes, form XObjects), text, images and
//! annotation appearances. A text-only mode records glyph boxes for search.

use crate::document::{Document, Page};
use crate::object::{Dict, Obj, Parser, Stream};
use crate::font::Font;
use crate::text::{Glyph, LinkTarget, PageLink};
use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, StrokeDash, Transform,
};

pub type M = [f64; 6]; // PDF matrix: x' = a x + c y + e, y' = b x + d y + f

pub const IDENT: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// An annotation appearance to draw on top of a page: a form XObject placed on `rect`.
pub struct Appearance {
    pub data: Vec<u8>,
    pub res: Dict,
    pub bbox: [f64; 4],
    pub matrix: M,
    pub rect: [f64; 4],
}

pub fn invert(m: &M) -> M {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return IDENT;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * d)]
}

pub fn apply(m: &M, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// `m` applied first, then `n`.
pub fn mul(m: &M, n: &M) -> M {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

fn ts(m: &M) -> Transform {
    Transform::from_row(m[0] as f32, m[1] as f32, m[2] as f32, m[3] as f32, m[4] as f32, m[5] as f32)
}

/// Matrix from PDF user space to device pixels for a page at `scale` (pixels per point).
pub fn page_matrix(page: &Page, scale: f64) -> (M, u32, u32) {
    let [x0, y0, x1, y1] = page.media_box;
    let (w, h) = ((x1 - x0) * scale, (y1 - y0) * scale);
    // unrotated: x' = (x-x0)s, y' = (y1-y)s
    let base: M = [scale, 0.0, 0.0, -scale, -x0 * scale, y1 * scale];
    let (m, dw, dh) = match page.rotate {
        90 => (mul(&base, &[0.0, 1.0, -1.0, 0.0, h, 0.0]), h, w),
        180 => (mul(&base, &[-1.0, 0.0, 0.0, -1.0, w, h]), w, h),
        270 => (mul(&base, &[0.0, -1.0, 1.0, 0.0, 0.0, w]), h, w),
        _ => (base, w, h),
    };
    (m, dw.ceil().max(1.0) as u32, dh.ceil().max(1.0) as u32)
}

#[derive(Clone)]
struct Gs {
    ctm: M,
    fill: [f32; 3],
    stroke: [f32; 3],
    fill_alpha: f32,
    stroke_alpha: f32,
    width: f64,
    cap: LineCap,
    join: LineJoin,
    miter: f32,
    dash: Option<(Vec<f32>, f32)>,
    clip: Option<Rc<Mask>>,
    blend: BlendMode,
}

impl Gs {
    fn new(ctm: M) -> Gs {
        Gs {
            blend: BlendMode::SourceOver,
            ctm,
            fill: [0.0; 3],
            stroke: [0.0; 3],
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter: 10.0,
            dash: None,
            clip: None,
        }
    }
}

struct Ctx<'a> {
    doc: &'a Document,
    pm: Pixmap,
    scale: f64,
    fonts: HashMap<u32, Rc<Font>>,
    /// text-only mode: glyph boxes are collected here and nothing is painted
    text: Option<Vec<Glyph>>,
}

#[derive(Default)]
struct Text {
    tm: M,
    tlm: M,
    font: Option<Rc<Font>>,
    fs: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
    mode: i64,
}

struct Outline(PathBuilder);
impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) { self.0.move_to(x, y) }
    fn line_to(&mut self, x: f32, y: f32) { self.0.line_to(x, y) }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) { self.0.quad_to(x1, y1, x, y) }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) { self.0.cubic_to(x1, y1, x2, y2, x, y) }
    fn close(&mut self) { self.0.close() }
}

fn show(cx: &mut Ctx, gs: &Gs, t: &mut Text, s: &[u8]) {
    let Some(font) = t.font.clone() else { return };
    if cx.text.is_some() {
        for (code, w, space) in font.decode(s) {
            // glyph box in glyph space: advance wide, from descender (-200) to ascender (800)
            let trm = mul(&mul(&[t.fs * t.th / 1000.0, 0.0, 0.0, t.fs / 1000.0, 0.0, t.rise], &t.tm), &gs.ctm);
            let pts = [apply(&trm, 0.0, -200.0), apply(&trm, w, -200.0), apply(&trm, 0.0, 800.0), apply(&trm, w, 800.0)];
            let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
            let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
            if let Some(u) = font.unicode(code) {
                let n = u.chars().count().max(1) as f64;
                for (k, ch) in u.chars().enumerate() {
                    let (a, b) = (x0 + (x1 - x0) * k as f64 / n, x0 + (x1 - x0) * (k + 1) as f64 / n);
                    cx.text.as_mut().unwrap().push(Glyph { ch, r: [a as f32, y0 as f32, b as f32, y1 as f32] });
                }
            }
            let tx = (w / 1000.0 * t.fs + t.tc + if space { t.tw } else { 0.0 }) * t.th;
            t.tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], &t.tm);
        }
        return;
    }
    let face = font.data.as_deref().and_then(|d| ttf_parser::Face::parse(d, 0).ok());
    let upem = face.as_ref().map(|f| f.units_per_em() as f64).unwrap_or(1000.0).max(1.0);
    // bare CFF (FontFile3 /Type1C) has no sfnt wrapper, so it is read through its own table
    let cff = if face.is_none() { font.cff.as_deref().and_then(ttf_parser::cff::Table::parse) } else { None };
    for (code, w, space) in font.decode(s) {
        if t.mode != 3 && t.mode != 7 {
            // glyph outline and the matrix from its units to text space
            let glyph: Option<(tiny_skia::Path, M)> = if let Some(face) = &face {
                font.glyph(face, code).and_then(|gid| {
                    let mut ob = Outline(PathBuilder::new());
                    face.outline_glyph(gid, &mut ob)?;
                    ob.0.finish()
                }).map(|p| (p, [t.fs * t.th / upem, 0.0, 0.0, t.fs / upem, 0.0, t.rise]))
            } else if let Some(cff) = &cff {
                font.cff_glyph(cff, code).and_then(|gid| {
                    let mut ob = Outline(PathBuilder::new());
                    cff.outline(gid, &mut ob).ok()?;
                    ob.0.finish()
                }).map(|p| {
                    let f = cff.matrix();
                    let fm: M = [f.sx as f64, f.ky as f64, f.kx as f64, f.sy as f64, f.tx as f64, f.ty as f64];
                    (p, mul(&fm, &[t.fs * t.th, 0.0, 0.0, t.fs, 0.0, t.rise]))
                })
            } else {
                None
            };
            if let Some((path, g)) = glyph {
                let m = mul(&mul(&g, &t.tm), &gs.ctm);
                let mask = gs.clip.as_deref();
                if matches!(t.mode, 0 | 2 | 4 | 6) {
                    cx.pm.fill_path(&path, &paint_of(gs.fill, gs.fill_alpha, gs.blend), FillRule::Winding, ts(&m), mask);
                }
                if matches!(t.mode, 1 | 2 | 5 | 6) {
                    let sc = gs.ctm[0].hypot(gs.ctm[1]).max(1e-6);
                    let gsc = g[0].hypot(g[1]).max(1e-9);
                    let st = Stroke { width: ((gs.width * sc).max(1.0) / sc / gsc) as f32, ..Stroke::default() };
                    cx.pm.stroke_path(&path, &paint_of(gs.stroke, gs.stroke_alpha, gs.blend), &st, ts(&m), mask);
                }
            }
        }
        let tx = (w / 1000.0 * t.fs + t.tc + if space { t.tw } else { 0.0 }) * t.th;
        t.tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], &t.tm);
    }
}

fn load_font(cx: &mut Ctx, res: &Dict, name: &str) -> Option<Rc<Font>> {
    let fonts = cx.doc.dict_get(res, "Font");
    let fd = fonts.as_dict()?;
    let raw = fd.get(name)?;
    if let Obj::Ref(n, _) = raw {
        if let Some(f) = cx.fonts.get(n) {
            return Some(f.clone());
        }
    }
    let d = cx.doc.resolve(raw);
    let f = Rc::new(Font::load(cx.doc, d.as_dict()?));
    if let Obj::Ref(n, _) = raw {
        cx.fonts.insert(*n, f.clone());
    }
    Some(f)
}

pub fn render_page(doc: &Document, page: &Page, scale: f64) -> Option<Pixmap> {
    let (m, w, h) = page_matrix(page, scale);
    render_with(doc, page, m, scale, w, h, &[])
}

/// Only the `w` x `h` pixel window at (`x0`, `y0`) of the page at `scale`, so a zoomed
/// page never needs a full size bitmap. `extra` are unsaved annotations drawn on top.
pub fn render_region(doc: &Document, page: &Page, scale: f64, x0: i32, y0: i32, w: u32, h: u32, extra: &[Appearance]) -> Option<Pixmap> {
    let (mut m, _, _) = page_matrix(page, scale);
    m[4] -= x0 as f64;
    m[5] -= y0 as f64;
    render_with(doc, page, m, scale, w, h, extra)
}

/// Every glyph on the page with its box in page points (top left origin, after /Rotate).
pub fn extract_text(doc: &Document, page: &Page) -> Vec<Glyph> {
    let (m, _, _) = page_matrix(page, 1.0);
    let Some(pm) = Pixmap::new(1, 1) else { return vec![] };
    let mut cx = Ctx { doc, pm, scale: 1.0, fonts: HashMap::new(), text: Some(Vec::new()) };
    let contents = doc.page_contents(page);
    let res = doc.dict_get(&page.dict, "Resources").as_dict().cloned().unwrap_or_default();
    run(&mut cx, &contents, &res, &mut Gs::new(m), 0);
    cx.text.unwrap_or_default()
}

/// A saved sticky note (/Subtype /Text) on a page, in page points (top left origin).
#[derive(Clone, Debug)]
pub struct PdfNote {
    pub rect: [f32; 4],
    pub color: u32,
    pub text: String,
}

pub fn user_to_view_rect(page: &Page, r: [f64; 4]) -> [f32; 4] {
    let (m, _, _) = page_matrix(page, 1.0);
    let p0 = apply(&m, r[0], r[1]);
    let p1 = apply(&m, r[2], r[3]);
    [p0.0.min(p1.0) as f32, p0.1.min(p1.1) as f32, p0.0.max(p1.0) as f32, p0.1.max(p1.1) as f32]
}

fn decode_pdf_str(bytes: &[u8]) -> String {
    let s = if bytes.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else {
        match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => bytes.iter().map(|&b| b as char).collect(),
        }
    };
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// Reads saved sticky notes (/Subtype /Text) on `page`.
pub fn page_notes(doc: &Document, page: &Page) -> Vec<PdfNote> {
    let mut out = Vec::new();
    let Obj::Array(annots) = doc.dict_get(&page.dict, "Annots") else { return out };
    for a in annots {
        let Some(ad) = doc.resolve(&a).as_dict().cloned() else { continue };
        let flags = doc.dict_get(&ad, "F").as_i64().unwrap_or(0);
        if flags & (2 | 32) != 0 || doc.dict_get(&ad, "Subtype").as_name() != Some("Text") {
            continue;
        }
        let Some(rect) = rect_of(doc, &ad, "Rect") else { continue };
        let text = doc.dict_get(&ad, "Contents").as_str().map(decode_pdf_str).unwrap_or_default();
        let color = match doc.dict_get(&ad, "C") {
            Obj::Array(c) if c.len() >= 3 => {
                let rgb = [
                    doc.resolve(&c[0]).as_f64().unwrap_or(1.0),
                    doc.resolve(&c[1]).as_f64().unwrap_or(0.965),
                    doc.resolve(&c[2]).as_f64().unwrap_or(0.004),
                ];
                crate::annot::rgb_u32(rgb)
            }
            _ => crate::ui::YELLOW,
        };
        out.push(PdfNote { rect: user_to_view_rect(page, rect), color, text });
    }
    out
}

fn resolve_dest(doc: &Document, raw: &Obj) -> Option<LinkTarget> {
    let resolved = match raw {
        Obj::Name(s) => doc.named_dest(s)?,
        Obj::Str(b) => doc.named_dest(&decode_pdf_str(b))?,
        other => doc.resolve(other),
    };
    let arr = match resolved {
        Obj::Array(a) => a,
        Obj::Dict(d) => doc.dict_get(&d, "D").as_array()?.clone(),
        _ => return None,
    };
    let Obj::Ref(n, g) = arr.first()? else { return None };
    let page_idx = doc.page_index_of(*n, *g)?;
    let kind = arr.get(1).and_then(|o| o.as_name());
    let top_y = match kind {
        Some("XYZ") => arr.get(3).and_then(|o| doc.resolve(o).as_f64()),
        Some("FitH") | Some("FitBH") => arr.get(2).and_then(|o| doc.resolve(o).as_f64()),
        _ => None,
    };
    let y_frac = top_y.and_then(|ty| {
        let pg = doc.page(page_idx)?;
        let (m, _, _) = page_matrix(&pg, 1.0);
        let (_, vy) = apply(&m, pg.media_box[0], ty);
        let h = (pg.media_box[3] - pg.media_box[1]).abs().max(1.0);
        Some((vy / h).clamp(0.0, 0.999))
    });
    Some(LinkTarget::Page(page_idx, y_frac))
}

/// Reads clickable link annotations (/Subtype /Link) on `page`, in page points (top left origin).
pub fn page_links(doc: &Document, page: &Page) -> Vec<PageLink> {
    let mut out = Vec::new();
    let Obj::Array(annots) = doc.dict_get(&page.dict, "Annots") else { return out };
    for a in annots {
        let Some(ad) = doc.resolve(&a).as_dict().cloned() else { continue };
        let flags = doc.dict_get(&ad, "F").as_i64().unwrap_or(0);
        if flags & (2 | 32) != 0 || doc.dict_get(&ad, "Subtype").as_name() != Some("Link") {
            continue;
        }
        let Some(rect) = rect_of(doc, &ad, "Rect") else { continue };
        let vrect = user_to_view_rect(page, rect);
        if let Some(act) = doc.dict_get(&ad, "A").as_dict() {
            match doc.dict_get(act, "S").as_name() {
                Some("URI") => {
                    if let Some(uri) = doc.dict_get(act, "URI").as_str().map(decode_pdf_str) {
                        if !uri.trim().is_empty() {
                            out.push(PageLink { rect: vrect, target: LinkTarget::Uri(uri) });
                        }
                    }
                    continue;
                }
                Some("GoTo") => {
                    if let Some(target) = act.get("D").and_then(|d| resolve_dest(doc, d)) {
                        out.push(PageLink { rect: vrect, target });
                    }
                    continue;
                }
                Some("Launch") | Some("GoToR") => {
                    let f = doc.dict_get(act, "F");
                    let path = match &f {
                        Obj::Str(b) => Some(decode_pdf_str(b)),
                        Obj::Dict(fd) => doc.dict_get(fd, "F").as_str().map(decode_pdf_str),
                        _ => None,
                    };
                    let p = doc.dict_get(act, "D").as_array().and_then(|arr| arr.first()).and_then(|x| x.as_i64()).map(|n| n.max(0) as usize);
                    if let Some(path) = path.filter(|s| !s.is_empty()) {
                        out.push(PageLink { rect: vrect, target: LinkTarget::File(path, p) });
                    }
                    continue;
                }
                _ => {}
            }
        }
        if let Some(dest) = ad.get("Dest") {
            if let Some(target) = resolve_dest(doc, dest) {
                out.push(PageLink { rect: vrect, target });
            }
        }
    }
    out
}

fn render_with(doc: &Document, page: &Page, m: M, scale: f64, w: u32, h: u32, extra: &[Appearance]) -> Option<Pixmap> {
    let mut pm = Pixmap::new(w, h)?;
    pm.fill(tiny_skia::Color::WHITE);
    let mut cx = Ctx { doc, pm, scale, fonts: HashMap::new(), text: None };
    let contents = doc.page_contents(page);
    let res = doc.dict_get(&page.dict, "Resources");
    let res = res.as_dict().cloned().unwrap_or_default();
    let mut gs = Gs::new(m);
    run(&mut cx, &contents, &res, &mut gs, 0);
    // annotations already in the file, through their normal appearance
    if let Obj::Array(annots) = doc.dict_get(&page.dict, "Annots") {
        for a in annots {
            let Some(ad) = doc.resolve(&a).as_dict().cloned() else { continue };
            let flags = doc.dict_get(&ad, "F").as_i64().unwrap_or(0);
            if flags & (2 | 32) != 0 || doc.dict_get(&ad, "Subtype").as_name() == Some("Popup") {
                continue; // hidden or no-view
            }
            let ap = doc.dict_get(&ad, "AP");
            let normal = ap.as_dict().map(|d| doc.dict_get(d, "N")).unwrap_or(Obj::Null);
            let stream = match normal {
                Obj::Stream(s) => Some(s),
                // several appearance states: /AS picks one
                Obj::Dict(states) => doc.dict_get(&ad, "AS").as_name().and_then(|n| match doc.dict_get(&states, n) {
                    Obj::Stream(s) => Some(s),
                    _ => None,
                }),
                _ => None,
            };
            let Some(rect) = rect_of(doc, &ad, "Rect") else { continue };
            let app = if let Some(s) = stream {
                Appearance {
                    data: doc.decode(&s).data,
                    res: doc.dict_get(&s.dict, "Resources").as_dict().cloned().unwrap_or_default(),
                    bbox: rect_of(doc, &s.dict, "BBox").unwrap_or(rect),
                    matrix: matrix_of(doc, &s.dict).unwrap_or(IDENT),
                    rect,
                }
            } else if doc.dict_get(&ad, "Subtype").as_name() == Some("Text") {
                // Some PDFs omit /AP on sticky notes; draw our standard note icon at its rect.
                let color = match doc.dict_get(&ad, "C") {
                    Obj::Array(c) if c.len() >= 3 => [
                        doc.resolve(&c[0]).as_f64().unwrap_or(1.0),
                        doc.resolve(&c[1]).as_f64().unwrap_or(0.965),
                        doc.resolve(&c[2]).as_f64().unwrap_or(0.004),
                    ],
                    _ => crate::annot::YELLOW,
                };
                let mut tmp = crate::annot::Annot::note(page, (0.0, 0.0));
                tmp.rect = [rect[0], rect[1], rect[0] + 20.0, rect[1] + 20.0];
                tmp.color = color;
                tmp.appearance()
            } else {
                continue;
            };
            draw_appearance(&mut cx, &app, m);
        }
    }
    for app in extra {
        draw_appearance(&mut cx, app, m);
    }
    Some(cx.pm)
}

fn rect_of(doc: &Document, d: &Dict, key: &str) -> Option<[f64; 4]> {
    let a = doc.dict_get(d, key);
    let v: Vec<f64> = a.as_array()?.iter().map(|x| doc.resolve(x).as_f64().unwrap_or(0.0)).collect();
    (v.len() >= 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

fn matrix_of(doc: &Document, d: &Dict) -> Option<M> {
    let a = doc.dict_get(d, "Matrix");
    let v: Vec<f64> = a.as_array()?.iter().map(|x| doc.resolve(x).as_f64().unwrap_or(0.0)).collect();
    (v.len() >= 6).then(|| [v[0], v[1], v[2], v[3], v[4], v[5]])
}

/// PDF 12.5.5: the form's BBox, transformed by its Matrix, is fitted onto the annotation Rect.
fn draw_appearance(cx: &mut Ctx, app: &Appearance, page_m: M) {
    let [bx0, by0, bx1, by1] = app.bbox;
    let corners = [apply(&app.matrix, bx0, by0), apply(&app.matrix, bx1, by0), apply(&app.matrix, bx0, by1), apply(&app.matrix, bx1, by1)];
    let (x0, x1) = corners.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
    let (y0, y1) = corners.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
    let [rx0, ry0, rx1, ry1] = app.rect;
    let (sx, sy) = ((rx1 - rx0) / (x1 - x0).max(1e-9), (ry1 - ry0) / (y1 - y0).max(1e-9));
    let fit: M = [sx, 0.0, 0.0, sy, rx0 - x0 * sx, ry0 - y0 * sy];
    let mut g = Gs::new(mul(&mul(&app.matrix, &fit), &page_m));
    run(cx, &app.data, &app.res, &mut g, 1);
}

fn num(o: &Obj) -> f64 {
    o.as_f64().unwrap_or(0.0)
}

fn cmyk(c: f64, m: f64, y: f64, k: f64) -> [f32; 3] {
    [((1.0 - c) * (1.0 - k)) as f32, ((1.0 - m) * (1.0 - k)) as f32, ((1.0 - y) * (1.0 - k)) as f32]
}

fn color_from(ops: &[Obj]) -> Option<[f32; 3]> {
    let v: Vec<f64> = ops.iter().filter_map(|o| o.as_f64()).collect();
    match v.len() {
        1 => Some([v[0] as f32; 3]),
        3 => Some([v[0] as f32, v[1] as f32, v[2] as f32]),
        4 => Some(cmyk(v[0], v[1], v[2], v[3])),
        _ => None,
    }
}

fn paint_of(rgb: [f32; 3], alpha: f32, blend: BlendMode) -> Paint<'static> {
    let mut p = Paint::default();
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    p.set_color_rgba8(q(rgb[0]), q(rgb[1]), q(rgb[2]), q(alpha));
    p.anti_alias = true;
    p.blend_mode = blend;
    p
}

fn blend_of(name: &str) -> BlendMode {
    match name {
        "Multiply" => BlendMode::Multiply,
        "Screen" => BlendMode::Screen,
        "Overlay" => BlendMode::Overlay,
        "Darken" => BlendMode::Darken,
        "Lighten" => BlendMode::Lighten,
        "ColorDodge" => BlendMode::ColorDodge,
        "ColorBurn" => BlendMode::ColorBurn,
        "HardLight" => BlendMode::HardLight,
        "SoftLight" => BlendMode::SoftLight,
        "Difference" => BlendMode::Difference,
        "Exclusion" => BlendMode::Exclusion,
        _ => BlendMode::SourceOver,
    }
}

fn run(cx: &mut Ctx, data: &[u8], res: &Dict, gs: &mut Gs, depth: u32) {
    if depth > 8 {
        return;
    }
    let mut stack: Vec<Gs> = Vec::new();
    let base_len = 0usize;
    let mut p = Parser::new(data, 0, false);
    let mut args: Vec<Obj> = Vec::new();
    let mut pb = PathBuilder::new();
    let mut cur = (0.0f32, 0.0f32);
    let mut pending_clip: Option<FillRule> = None;
    let mut t = Text { tm: IDENT, tlm: IDENT, th: 1.0, ..Default::default() };

    while !p.at_end() {
        let Some(o) = p.parse_object() else { break };
        let Obj::Op(op) = o else {
            args.push(o);
            if args.len() > 64 {
                args.remove(0);
            }
            continue;
        };
        let a = &args;
        let n = |i: usize| a.get(i).map(num).unwrap_or(0.0);
        match op.as_str() {
            "q" => stack.push(gs.clone()),
            "Q" => {
                if stack.len() > base_len {
                    *gs = stack.pop().unwrap();
                }
            }
            "cm" if a.len() >= 6 => {
                let m = [n(0), n(1), n(2), n(3), n(4), n(5)];
                gs.ctm = mul(&m, &gs.ctm);
            }
            "w" => gs.width = n(0),
            "J" => {
                gs.cap = match n(0) as i32 {
                    1 => LineCap::Round,
                    2 => LineCap::Square,
                    _ => LineCap::Butt,
                }
            }
            "j" => {
                gs.join = match n(0) as i32 {
                    1 => LineJoin::Round,
                    2 => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                }
            }
            "M" => gs.miter = n(0) as f32,
            "d" => {
                let arr: Vec<f32> = a.first().and_then(|x| x.as_array()).map(|v| v.iter().map(|x| num(x) as f32).collect()).unwrap_or_default();
                gs.dash = if arr.is_empty() || arr.iter().all(|&x| x <= 0.0) { None } else { Some((arr, n(1) as f32)) };
            }
            "gs" => {
                if let Some(name) = a.first().and_then(|x| x.as_name()) {
                    let egs = cx.doc.dict_get(res, "ExtGState");
                    if let Some(d) = egs.as_dict().map(|d| cx.doc.dict_get(d, name)) {
                        if let Some(d) = d.as_dict() {
                            if let Some(v) = cx.doc.dict_get(d, "CA").as_f64() {
                                gs.stroke_alpha = v as f32;
                            }
                            if let Some(v) = cx.doc.dict_get(d, "ca").as_f64() {
                                gs.fill_alpha = v as f32;
                            }
                            if let Some(v) = cx.doc.dict_get(d, "LW").as_f64() {
                                gs.width = v;
                            }
                            match cx.doc.dict_get(d, "BM") {
                                Obj::Name(b) => gs.blend = blend_of(&b),
                                Obj::Array(a) => gs.blend = a.first().and_then(|x| x.as_name()).map(blend_of).unwrap_or(BlendMode::SourceOver),
                                _ => {}
                            }
                        }
                    }
                }
            }
            "g" | "rg" | "k" => {
                if let Some(c) = color_from(a) {
                    gs.fill = c;
                }
            }
            "G" | "RG" | "K" => {
                if let Some(c) = color_from(a) {
                    gs.stroke = c;
                }
            }
            "sc" | "scn" => {
                if let Some(c) = color_from(a) {
                    gs.fill = c;
                }
            }
            "SC" | "SCN" => {
                if let Some(c) = color_from(a) {
                    gs.stroke = c;
                }
            }
            "cs" | "CS" => {
                // Initial colour of the device spaces is black; named spaces start black too.
                let black = [0.0; 3];
                if op == "cs" { gs.fill = black } else { gs.stroke = black }
            }
            "m" => {
                cur = (n(0) as f32, n(1) as f32);
                pb.move_to(cur.0, cur.1);
            }
            "l" => {
                cur = (n(0) as f32, n(1) as f32);
                pb.line_to(cur.0, cur.1);
            }
            "c" => {
                pb.cubic_to(n(0) as f32, n(1) as f32, n(2) as f32, n(3) as f32, n(4) as f32, n(5) as f32);
                cur = (n(4) as f32, n(5) as f32);
            }
            "v" => {
                pb.cubic_to(cur.0, cur.1, n(0) as f32, n(1) as f32, n(2) as f32, n(3) as f32);
                cur = (n(2) as f32, n(3) as f32);
            }
            "y" => {
                pb.cubic_to(n(0) as f32, n(1) as f32, n(2) as f32, n(3) as f32, n(2) as f32, n(3) as f32);
                cur = (n(2) as f32, n(3) as f32);
            }
            "h" => pb.close(),
            "re" => {
                let (x, y, w, h) = (n(0) as f32, n(1) as f32, n(2) as f32, n(3) as f32);
                pb.move_to(x, y);
                pb.line_to(x + w, y);
                pb.line_to(x + w, y + h);
                pb.line_to(x, y + h);
                pb.close();
                cur = (x, y);
            }
            "W" => pending_clip = Some(FillRule::Winding),
            "W*" => pending_clip = Some(FillRule::EvenOdd),
            "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n" => {
                if matches!(op.as_str(), "s" | "b" | "b*") {
                    pb.close();
                }
                let path = std::mem::replace(&mut pb, PathBuilder::new()).finish();
                if let Some(path) = path {
                    let ctm = ts(&gs.ctm);
                    let mask = gs.clip.as_deref();
                    let fill = matches!(op.as_str(), "f" | "F" | "f*" | "B" | "B*" | "b" | "b*");
                    let stroke = matches!(op.as_str(), "S" | "s" | "B" | "B*" | "b" | "b*");
                    if fill && cx.text.is_none() {
                        let rule = if op.ends_with('*') { FillRule::EvenOdd } else { FillRule::Winding };
                        cx.pm.fill_path(&path, &paint_of(gs.fill, gs.fill_alpha, gs.blend), rule, ctm, mask);
                    }
                    if stroke && cx.text.is_none() {
                        // keep hairlines visible: at least one device pixel wide
                        let scale = (gs.ctm[0].hypot(gs.ctm[1])).max(1e-6);
                        let w = (gs.width * scale).max(1.0) / scale;
                        let mut st = Stroke { width: w as f32, line_cap: gs.cap, line_join: gs.join, miter_limit: gs.miter, dash: None };
                        if let Some((arr, ph)) = &gs.dash {
                            let mut v = arr.clone();
                            if v.len() % 2 == 1 {
                                v.extend_from_slice(arr);
                            }
                            st.dash = StrokeDash::new(v, *ph);
                        }
                        cx.pm.stroke_path(&path, &paint_of(gs.stroke, gs.stroke_alpha, gs.blend), &st, ctm, mask);
                    }
                    if let Some(rule) = pending_clip.take() {
                        let mut m = match gs.clip.as_deref() {
                            Some(m) => m.clone(),
                            None => {
                                let mut m = Mask::new(cx.pm.width(), cx.pm.height()).unwrap();
                                m.fill_path(&PathBuilder::from_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, cx.pm.width() as f32, cx.pm.height() as f32).unwrap()), FillRule::Winding, false, Transform::identity());
                                m
                            }
                        };
                        m.intersect_path(&path, rule, true, ctm);
                        gs.clip = Some(Rc::new(m));
                    }
                } else {
                    pending_clip = None;
                }
            }
            "BT" => {
                t.tm = IDENT;
                t.tlm = IDENT;
            }
            "Tf" => {
                if let Some(nm) = a.first().and_then(|x| x.as_name()) {
                    t.font = load_font(cx, res, nm);
                }
                t.fs = n(1);
            }
            "Tc" => t.tc = n(0),
            "Tw" => t.tw = n(0),
            "Tz" => t.th = n(0) / 100.0,
            "TL" => t.tl = n(0),
            "Ts" => t.rise = n(0),
            "Tr" => t.mode = n(0) as i64,
            "Td" | "TD" => {
                if op == "TD" {
                    t.tl = -n(1);
                }
                t.tlm = mul(&[1.0, 0.0, 0.0, 1.0, n(0), n(1)], &t.tlm);
                t.tm = t.tlm;
            }
            "Tm" if a.len() >= 6 => {
                t.tlm = [n(0), n(1), n(2), n(3), n(4), n(5)];
                t.tm = t.tlm;
            }
            "T*" | "'" | "\"" => {
                if op == "\"" {
                    t.tw = n(0);
                    t.tc = n(1);
                }
                t.tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -t.tl], &t.tlm);
                t.tm = t.tlm;
                if op != "T*" {
                    if let Some(Obj::Str(s)) = a.last() {
                        show(cx, gs, &mut t, s);
                    }
                }
            }
            "Tj" => {
                if let Some(Obj::Str(s)) = a.first() {
                    show(cx, gs, &mut t, s);
                }
            }
            "TJ" => {
                if let Some(Obj::Array(items)) = a.first() {
                    for it in items {
                        match it {
                            Obj::Str(s) => show(cx, gs, &mut t, s),
                            other => {
                                let tx = -num(other) / 1000.0 * t.fs * t.th;
                                t.tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], &t.tm);
                            }
                        }
                    }
                }
            }
            "Do" => {
                if let Some(name) = a.first().and_then(|x| x.as_name()) {
                    do_xobject(cx, res, name, gs, depth);
                }
            }
            "BI" => {
                let mut d = Dict::new();
                let mut key: Option<String> = None;
                loop {
                    match p.parse_object() {
                        Some(Obj::Op(o)) if o == "ID" => break,
                        Some(Obj::Name(k)) if key.is_none() => key = Some(inline_key(&k).to_string()),
                        Some(v) => {
                            if let Some(k) = key.take() {
                                d.insert(k, v);
                            }
                        }
                        None => break,
                    }
                }
                let start = (p.pos + 1).min(data.len()); // one white space byte follows ID
                let rest = &data[start..];
                // unfiltered data has a known length, which is safer than looking for EI inside binary bytes
                let known = if d.contains_key("Filter") { None } else {
                    let int = |k: &str| d.get(k).and_then(|o| o.as_i64()).unwrap_or(0).max(0) as usize;
                    let im = matches!(d.get("ImageMask"), Some(Obj::Bool(true)));
                    let ncomp = if im { 1 } else { match d.get("ColorSpace").and_then(|o| o.as_name()) { Some("RGB" | "DeviceRGB") => 3, Some("CMYK" | "DeviceCMYK") => 4, _ => 1 } };
                    let bpc = if im { 1 } else { int("BitsPerComponent").max(1) };
                    Some(((int("Width") * ncomp * bpc).div_ceil(8) * int("Height")).min(rest.len()))
                };
                let mut i = known.unwrap_or(0);
                let mut found = None;
                while i + 2 <= rest.len() {
                    if &rest[i..i + 2] == b"EI"
                        && (i == 0 || crate::object::is_white(rest[i - 1]))
                        && (i + 2 == rest.len() || crate::object::is_white(rest[i + 2]))
                    {
                        found = Some(i + 2);
                        break;
                    }
                    i += 1;
                }
                let end = known.or(found.map(|f| f - 2)).unwrap_or(rest.len());
                let s = Stream { dict: d, raw: rest[..end].to_vec() };
                draw_image(cx, gs, &s, res);
                p.pos = (start + found.unwrap_or(rest.len())).min(data.len());
            }
            _ => {}
        }
        args.clear();
    }
}

fn do_xobject(cx: &mut Ctx, res: &Dict, name: &str, gs: &Gs, depth: u32) {
    let xo = cx.doc.dict_get(res, "XObject");
    let Some(xd) = xo.as_dict() else { return };
    let Obj::Stream(s) = cx.doc.dict_get(xd, name) else { return };
    match cx.doc.dict_get(&s.dict, "Subtype").as_name() {
        Some("Form") => {}
        Some("Image") => return draw_image(cx, gs, &s, res),
        _ => return,
    }
    let mut g = gs.clone();
    if let Some(m) = cx.doc.dict_get(&s.dict, "Matrix").as_array().filter(|a| a.len() >= 6) {
        let m = [num(&m[0]), num(&m[1]), num(&m[2]), num(&m[3]), num(&m[4]), num(&m[5])];
        g.ctm = mul(&m, &g.ctm);
    }
    if let Some(b) = cx.doc.dict_get(&s.dict, "BBox").as_array().filter(|a| a.len() >= 4) {
        let (x0, y0, x1, y1) = (num(&b[0]), num(&b[1]), num(&b[2]), num(&b[3]));
        let mut pb = PathBuilder::new();
        pb.move_to(x0 as f32, y0 as f32);
        pb.line_to(x1 as f32, y0 as f32);
        pb.line_to(x1 as f32, y1 as f32);
        pb.line_to(x0 as f32, y1 as f32);
        pb.close();
        if let Some(path) = pb.finish() {
            let mut m = match g.clip.as_deref() {
                Some(m) => m.clone(),
                None => {
                    let mut m = Mask::new(cx.pm.width(), cx.pm.height()).unwrap();
                    m.fill_path(&PathBuilder::from_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, cx.pm.width() as f32, cx.pm.height() as f32).unwrap()), FillRule::Winding, false, Transform::identity());
                    m
                }
            };
            m.intersect_path(&path, FillRule::Winding, true, ts(&g.ctm));
            g.clip = Some(Rc::new(m));
        }
    }
    let fres = match cx.doc.dict_get(&s.dict, "Resources") {
        Obj::Dict(d) => d,
        _ => res.clone(),
    };
    let data = cx.doc.decode(&s).data;
    run(cx, &data, &fres, &mut g, depth + 1);
    let _ = cx.scale;
}

fn inline_key(k: &str) -> &str {
    match k {
        "BPC" => "BitsPerComponent",
        "CS" => "ColorSpace",
        "D" => "Decode",
        "DP" => "DecodeParms",
        "F" => "Filter",
        "H" => "Height",
        "IM" => "ImageMask",
        "I" => "Interpolate",
        "W" => "Width",
        other => other,
    }
}

/// Image space is the unit square with row 0 at the top, mapped through the CTM.
fn draw_image(cx: &mut Ctx, gs: &Gs, s: &Stream, res: &Dict) {
    if cx.text.is_some() {
        return;
    }
    let (dw, dh) = (gs.ctm[0].hypot(gs.ctm[1]), gs.ctm[2].hypot(gs.ctm[3]));
    if dw < 0.01 || dh < 0.01 {
        return;
    }
    let Some(img) = crate::image::to_pixmap(cx.doc, &s.dict, cx.doc.decode(s), res, gs.fill, dw, dh) else { return };
    let m = mul(&[1.0 / img.width() as f64, 0.0, 0.0, -1.0 / img.height() as f64, 0.0, 1.0], &gs.ctm);
    let paint = PixmapPaint { opacity: gs.fill_alpha, quality: FilterQuality::Bilinear, blend_mode: gs.blend };
    cx.pm.draw_pixmap(0, 0, img.as_ref(), &paint, ts(&m), gs.clip.as_deref());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf(content: &str, extra_page: &str) -> String {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = vec![];
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R {} >>", extra_page),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), content),
        ];
        for (i, b) in bodies.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, b).as_bytes());
        }
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 5\n0000000000 65535 f \n").as_bytes());
        for o in &offs {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", x).as_bytes());
        // tests run in parallel, so every file needs its own name
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("azaro_r_{}_{k}.pdf", std::process::id()));
        std::fs::write(&p, out).unwrap();
        p.to_string_lossy().into_owned()
    }

    fn px(pm: &Pixmap, x: u32, y: u32) -> [u8; 3] {
        let p = pm.pixel(x, y).unwrap();
        [p.red(), p.green(), p.blue()]
    }

    #[test]
    fn red_rect_fills_with_flipped_y() {
        let path = pdf("1 0 0 rg 10 10 30 30 re f", "");
        let d = Document::open(&path).unwrap();
        let pm = render_page(&d, &d.page(0).unwrap(), 1.0).unwrap();
        assert_eq!(px(&pm, 20, 80), [255, 0, 0]); // PDF y=20 is device y=80
        assert_eq!(px(&pm, 20, 20), [255, 255, 255]);
    }

    #[test]
    fn clip_and_cmyk_and_save_state() {
        let path = pdf("q 0 0 50 100 re W n 0 0 1 0 k 0 0 100 100 re f Q 0 g 60 0 10 10 re f", "");
        let d = Document::open(&path).unwrap();
        let pm = render_page(&d, &d.page(0).unwrap(), 1.0).unwrap();
        assert_eq!(px(&pm, 25, 50), [255, 255, 0]); // yellow inside clip
        assert_eq!(px(&pm, 75, 50), [255, 255, 255]); // clipped away
        assert_eq!(px(&pm, 65, 95), [0, 0, 0]); // clip restored by Q
    }

    #[test]
    fn inline_rgb_image_rows_run_top_down() {
        let path = pdf("q 100 0 0 100 0 0 cm BI /W 2 /H 2 /CS /RGB /BPC 8 /F /AHx ID FF000000FF000000FFFFFFFF> EI Q", "");
        let d = Document::open(&path).unwrap();
        let pm = render_page(&d, &d.page(0).unwrap(), 1.0).unwrap();
        assert_eq!(px(&pm, 10, 10), [255, 0, 0]);
        assert_eq!(px(&pm, 90, 10), [0, 255, 0]);
        assert_eq!(px(&pm, 10, 90), [0, 0, 255]);
        assert_eq!(px(&pm, 90, 90), [255, 255, 255]);
    }

    #[test]
    fn stencil_mask_paints_fill_where_bits_are_zero() {
        let path = pdf("1 0 0 rg q 80 0 0 10 10 50 cm BI /IM true /W 8 /H 1 /F /AHx ID 0F> EI Q", "");
        let d = Document::open(&path).unwrap();
        let pm = render_page(&d, &d.page(0).unwrap(), 1.0).unwrap();
        assert_eq!(px(&pm, 20, 45), [255, 0, 0]);
        assert_eq!(px(&pm, 80, 45), [255, 255, 255]);
    }

    #[test]
    fn standard_font_without_embedding_draws_with_system_font() {
        let path = pdf("BT /F1 40 Tf 10 30 Td (Hi) Tj ET", "/Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>");
        let d = Document::open(&path).unwrap();
        let pm = render_page(&d, &d.page(0).unwrap(), 1.0).unwrap();
        let dark = pm.pixels().iter().filter(|p| p.red() < 100).count();
        let has_font = std::path::Path::new("C:\\Windows\\Fonts\\arial.ttf").exists() || std::path::Path::new("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf").exists();
        assert!(!has_font || dark > 80, "expected glyph pixels, got {dark}");
    }

    #[test]
    fn region_matches_full_render() {
        let path = pdf("1 0 0 rg 10 10 30 30 re f", "");
        let d = Document::open(&path).unwrap();
        let pg = d.page(0).unwrap();
        let pm = render_region(&d, &pg, 2.0, 20, 100, 60, 60, &[]).unwrap();
        assert_eq!(px(&pm, 30, 30), [255, 0, 0]); // page pixel (50,130) is inside the square
        assert_eq!(px(&pm, 5, 5), [255, 255, 255]);
    }

    #[test]
    fn rotation_swaps_size() {
        let path = pdf("0 g 0 0 10 10 re f", "/Rotate 90");
        let d = Document::open(&path).unwrap();
        let pg = d.page(0).unwrap();
        let (m, w, h) = page_matrix(&pg, 2.0);
        assert_eq!((w, h), (200, 200));
        // origin of page (bottom-left) maps to top-left after 90 degrees clockwise
        assert!((m[4] - 0.0).abs() < 1e-9 || (m[5] - 0.0).abs() < 1e-9);
        let pm = render_page(&d, &pg, 2.0).unwrap();
        assert_eq!(px(&pm, 5, 5), [0, 0, 0]);
    }

    /// One page PDF with `font` embedded as FontFile2 under /F1.
    fn font_pdf(font: &[u8], font_dict: &str, desc_extra: &str, content: &str, tag: &str) -> String {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = vec![];
        let mut add = |out: &mut Vec<u8>, body: &[u8]| {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", offs.len()).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        add(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
        add(&mut out, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
        add(&mut out, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>");
        add(&mut out, format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), content).as_bytes());
        add(&mut out, format!("<< /Type /Font /Subtype /TrueType /BaseFont /X /FontDescriptor 6 0 R {font_dict} >>").as_bytes());
        add(&mut out, format!("<< /Type /FontDescriptor /FontName /X /FontFile2 7 0 R {desc_extra} >>").as_bytes());
        let mut b = format!("<< /Length {} >>\nstream\n", font.len()).into_bytes();
        b.extend_from_slice(font);
        b.extend_from_slice(b"\nendstream");
        add(&mut out, &b);
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1).as_bytes());
        for o in &offs {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", offs.len() + 1, x).as_bytes());
        let path = std::env::temp_dir().join(format!("azaro_font_{tag}_{}.pdf", std::process::id()));
        std::fs::write(&path, out).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn dark_pixels(path: &str) -> usize {
        let d = Document::open(path).unwrap();
        let pm = render_page(&d, &d.page(0).unwrap(), 1.0).unwrap();
        pm.pixels().iter().filter(|p| p.red() < 100).count()
    }

    #[test]
    fn embedded_truetype_text_draws() {
        let found = ["/mnt/skills/examples/canvas-design/canvas-fonts/BricolageGrotesque-Regular.ttf", r"C:\Windows\Fonts\arial.ttf"].iter().find_map(|p| std::fs::read(p).ok());
        let Some(font) = found else { return }; // skip where no sample font is present
        let path = font_pdf(&font, "/FirstChar 32 /LastChar 32 /Widths [250] /Encoding /WinAnsiEncoding", "", "BT /F1 40 Tf 10 30 Td (Hi) Tj ET", "tt");
        let d = Document::open(&path).unwrap();
        let pm = render_page(&d, &d.page(0).unwrap(), 1.0).unwrap();
        let dark = pm.pixels().iter().filter(|p| p.red() < 100).count();
        assert!(dark > 80, "expected glyph pixels, got {dark}");
        // nothing drawn left of the text origin
        assert_eq!(px(&pm, 2, 70), [255, 255, 255]);
    }

    /// LibreOffice style subset: symbolic flag, no /Encoding, codes index the (3,0) cmap.
    #[test]
    fn symbolic_truetype_uses_symbol_cmap() {
        let Ok(font) = std::fs::read(r"C:\Windows\Fonts\symbol.ttf") else { return };
        let path = font_pdf(&font, "", "/Flags 4", "BT /F1 40 Tf 10 30 Td <4142> Tj ET", "sym");
        assert!(dark_pixels(&path) > 80);
    }

    #[test]
    fn extracts_uri_and_internal_goto_links() {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [5 0 R 6 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>",
            "<< /Type /Annot /Subtype /Link /Rect [10 100 90 120] /A << /S /URI /URI (https://azaro.org) >> >>",
            "<< /Type /Annot /Subtype /Link /Rect [10 50 90 70] /A << /S /GoTo /D [4 0 R /XYZ 0 150 0] >> >>",
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = vec![];
        for (i, b) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{b}\nendobj\n", i + 1).as_bytes());
        }
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in &offs {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
        let path = std::env::temp_dir().join(format!("azaro_links_test_{}.pdf", std::process::id()));
        std::fs::write(&path, out).unwrap();
        let d = Document::open(path.to_str().unwrap()).unwrap();
        let links = page_links(&d, &d.page(0).unwrap());
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].target, LinkTarget::Uri("https://azaro.org".into()));
        assert_eq!(links[1].target, LinkTarget::Page(1, Some(0.25)));
    }
}
