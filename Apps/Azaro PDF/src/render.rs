//! Content stream interpreter and vector renderer (paths, colours, clips,
//! transparency constants, form XObjects). Text and images come next.

use crate::document::{Document, Page};
use crate::object::{Dict, Obj, Parser};
use crate::font::Font;
use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap, Stroke, StrokeDash, Transform,
};

type M = [f64; 6]; // PDF matrix: x' = a x + c y + e, y' = b x + d y + f

const IDENT: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` applied first, then `n`.
fn mul(m: &M, n: &M) -> M {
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
}

impl Gs {
    fn new(ctm: M) -> Gs {
        Gs {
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
    let face = font.data.as_deref().and_then(|d| ttf_parser::Face::parse(d, 0).ok());
    let upem = face.as_ref().map(|f| f.units_per_em() as f64).unwrap_or(1000.0).max(1.0);
    for (code, w, space) in font.decode(s) {
        if t.mode != 3 && t.mode != 7 {
            if let Some(face) = &face {
                if let Some(gid) = font.glyph(face, code) {
                    let mut ob = Outline(PathBuilder::new());
                    if face.outline_glyph(gid, &mut ob).is_some() {
                        if let Some(path) = ob.0.finish() {
                            let g: M = [t.fs * t.th / upem, 0.0, 0.0, t.fs / upem, 0.0, t.rise];
                            let m = mul(&mul(&g, &t.tm), &gs.ctm);
                            let mask = gs.clip.as_deref();
                            if matches!(t.mode, 0 | 2 | 4 | 6) {
                                cx.pm.fill_path(&path, &paint_of(gs.fill, gs.fill_alpha), FillRule::Winding, ts(&m), mask);
                            }
                            if matches!(t.mode, 1 | 2 | 5 | 6) {
                                let sc = gs.ctm[0].hypot(gs.ctm[1]).max(1e-6);
                                let st = Stroke { width: ((gs.width * sc).max(1.0) / sc * upem / t.fs.abs().max(1e-6)) as f32, ..Stroke::default() };
                                cx.pm.stroke_path(&path, &paint_of(gs.stroke, gs.stroke_alpha), &st, ts(&m), mask);
                            }
                        }
                    }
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
    let mut pm = Pixmap::new(w, h)?;
    pm.fill(tiny_skia::Color::WHITE);
    let mut cx = Ctx { doc, pm, scale, fonts: HashMap::new() };
    let contents = doc.page_contents(page);
    let res = doc.dict_get(&page.dict, "Resources");
    let res = res.as_dict().cloned().unwrap_or_default();
    let mut gs = Gs::new(m);
    run(&mut cx, &contents, &res, &mut gs, 0);
    Some(cx.pm)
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

fn paint_of(rgb: [f32; 3], alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    p.set_color_rgba8(q(rgb[0]), q(rgb[1]), q(rgb[2]), q(alpha));
    p.anti_alias = true;
    p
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
                    if fill {
                        let rule = if op.ends_with('*') { FillRule::EvenOdd } else { FillRule::Winding };
                        cx.pm.fill_path(&path, &paint_of(gs.fill, gs.fill_alpha), rule, ctm, mask);
                    }
                    if stroke {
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
                        cx.pm.stroke_path(&path, &paint_of(gs.stroke, gs.stroke_alpha), &st, ctm, mask);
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
                // skip inline image data up to the EI keyword
                let rest = &data[p.pos.min(data.len())..];
                let mut i = 0;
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
                p.pos = (p.pos + found.unwrap_or(rest.len())).min(data.len());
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
    if cx.doc.dict_get(&s.dict, "Subtype").as_name() != Some("Form") {
        return; // images arrive in the next step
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
        let p = std::env::temp_dir().join(format!("azaro_r_{}_{}.pdf", std::process::id(), content.len()));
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

    #[test]
    fn embedded_truetype_text_draws() {
        let fp = "/mnt/skills/examples/canvas-design/canvas-fonts/BricolageGrotesque-Regular.ttf";
        let Ok(font) = std::fs::read(fp) else { return }; // skip where the sample font is absent
        let content = "BT /F1 40 Tf 10 30 Td (Hi) Tj ET";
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
        add(&mut out, b"<< /Type /Font /Subtype /TrueType /BaseFont /X /FirstChar 32 /LastChar 32 /Widths [250] /FontDescriptor 6 0 R /Encoding /WinAnsiEncoding >>");
        add(&mut out, b"<< /Type /FontDescriptor /FontName /X /FontFile2 7 0 R >>");
        let mut b = format!("<< /Length {} >>\nstream\n", font.len()).into_bytes();
        b.extend_from_slice(&font);
        b.extend_from_slice(b"\nendstream");
        add(&mut out, &b);
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1).as_bytes());
        for o in &offs {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", offs.len() + 1, x).as_bytes());
        let path = std::env::temp_dir().join(format!("azaro_font_{}.pdf", std::process::id()));
        std::fs::write(&path, out).unwrap();
        let d = Document::open(path.to_str().unwrap()).unwrap();
        let pm = render_page(&d, &d.page(0).unwrap(), 1.0).unwrap();
        let dark = pm.pixels().iter().filter(|p| p.red() < 100).count();
        assert!(dark > 80, "expected glyph pixels, got {dark}");
        // nothing drawn left of the text origin
        assert_eq!(px(&pm, 2, 70), [255, 255, 255]);
    }
}
