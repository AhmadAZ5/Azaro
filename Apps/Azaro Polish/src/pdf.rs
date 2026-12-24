//! Pulls readable text out of a PDF, using Azaro Reader's own PDF parser (object, filter
//! and document modules, included from the Reader folder) so there is one PDF reader to maintain.
//! Text only: layout, images and form XObjects are not carried over.

use crate::document::{Document, Page};
use crate::io::MAX_FILE_BYTES;
use crate::object::{Dict, Obj, Parser};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

struct FontInfo {
    cid: bool,
    to_unicode: HashMap<u32, String>,
    widths: HashMap<u32, f64>,
    default_width: f64,
}

impl FontInfo {
    fn load(doc: &Document, fd: &Dict) -> FontInfo {
        let cid = doc.dict_get(fd, "Subtype").as_name() == Some("Type0");
        let to_unicode = match doc.dict_get(fd, "ToUnicode") {
            Obj::Stream(s) => parse_cmap(&doc.decode(&s).data),
            _ => HashMap::new(),
        };
        let mut widths = HashMap::new();
        if !cid {
            let first = doc.dict_get(fd, "FirstChar").as_i64().unwrap_or(0).max(0) as u32;
            if let Obj::Array(a) = doc.dict_get(fd, "Widths") {
                for (k, w) in a.iter().enumerate() {
                    if let Some(w) = doc.resolve(w).as_f64() {
                        widths.insert(first + k as u32, w);
                    }
                }
            }
        }
        FontInfo { cid, to_unicode, widths, default_width: if cid { 1000.0 } else { 500.0 } }
    }

    /// The text a character code stands for, or None when the font gives no way to know.
    fn unicode(&self, code: u32) -> Option<String> {
        if let Some(s) = self.to_unicode.get(&code) {
            return Some(expand_ligatures(s));
        }
        if self.cid {
            return None;
        }
        let c = match code as u8 {
            b @ 0x20..=0x7e => b as char,
            0x91 => '\u{2018}',
            0x92 => '\u{2019}',
            0x93 => '\u{201c}',
            0x94 => '\u{201d}',
            0x95 => '\u{2022}',
            0x96 => '\u{2013}',
            0x97 => '\u{2014}',
            b @ 0xa0..=0xff => b as char,
            _ => return None,
        };
        Some(c.to_string())
    }
}

fn expand_ligatures(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{fb00}' => "ff".to_owned(),
            '\u{fb01}' => "fi".to_owned(),
            '\u{fb02}' => "fl".to_owned(),
            '\u{fb03}' => "ffi".to_owned(),
            '\u{fb04}' => "ffl".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

/// Reads bfchar and bfrange entries of a ToUnicode CMap (destinations are UTF-16BE).
fn parse_cmap(data: &[u8]) -> HashMap<u32, String> {
    let code = |b: &[u8]| b.iter().fold(0u32, |a, &x| a << 8 | x as u32);
    let units = |b: &[u8]| -> Vec<u16> { b.chunks(2).map(|c| (c[0] as u16) << 8 | *c.get(1).unwrap_or(&0) as u16).collect() };
    let mut out = HashMap::new();
    let mut p = Parser::new(data, 0, false);
    let (mut mode, mut ops) = (0, Vec::<Obj>::new());
    while !p.at_end() {
        let Some(o) = p.parse_object() else { break };
        match o {
            Obj::Op(op) => {
                mode = match op.as_str() {
                    "beginbfchar" => 1,
                    "beginbfrange" => 2,
                    "endbfchar" | "endbfrange" => 0,
                    _ => mode,
                };
                ops.clear();
            }
            o if mode == 1 => {
                ops.push(o);
                if let [Obj::Str(src), Obj::Str(dst)] = &ops[..] {
                    out.insert(code(src), String::from_utf16_lossy(&units(dst)));
                }
                if ops.len() >= 2 {
                    ops.clear();
                }
            }
            o if mode == 2 => {
                ops.push(o);
                if ops.len() == 3 {
                    if let (Obj::Str(lo), Obj::Str(hi)) = (&ops[0], &ops[1]) {
                        let (lo, hi) = (code(lo), code(hi).min(code(lo).saturating_add(65_535)));
                        match &ops[2] {
                            Obj::Str(d) if !d.is_empty() => {
                                let mut u = units(d);
                                for c in lo..=hi {
                                    out.insert(c, String::from_utf16_lossy(&u));
                                    if let Some(last) = u.last_mut() {
                                        *last = last.wrapping_add(1);
                                    }
                                }
                            }
                            Obj::Array(list) => {
                                for (k, d) in list.iter().enumerate() {
                                    if let Obj::Str(d) = d {
                                        out.insert(lo + k as u32, String::from_utf16_lossy(&units(d)));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    ops.clear();
                }
            }
            _ => {}
        }
    }
    out
}

struct Line {
    y: f64,
    text: String,
}

/// Walks one page's content stream and returns its text lines top to bottom as drawn.
struct Reader<'a> {
    doc: &'a Document,
    res_fonts: Dict,
    cache: HashMap<String, Rc<FontInfo>>,
    font: Option<Rc<FontInfo>>,
    fs: f64,
    sx: f64,
    ox: f64,
    oy: f64,
    cx: f64,
    last_end: f64,
    leading: f64,
    tc: f64,
    tw: f64,
    lines: Vec<Line>,
    cur: String,
    cur_y: f64,
}

impl<'a> Reader<'a> {
    fn new(doc: &'a Document, page: &Page) -> Self {
        let res = doc.dict_get(&page.dict, "Resources");
        let res_fonts = res
            .as_dict()
            .and_then(|r| doc.dict_get(r, "Font").as_dict().cloned())
            .unwrap_or_default();
        Reader {
            doc, res_fonts, cache: HashMap::new(), font: None, fs: 10.0, sx: 1.0, ox: 0.0, oy: 0.0,
            cx: 0.0, last_end: 0.0, leading: 0.0, tc: 0.0, tw: 0.0, lines: Vec::new(), cur: String::new(), cur_y: 0.0,
        }
    }

    fn eff_size(&self) -> f64 {
        (self.fs * self.sx.abs()).max(0.01)
    }

    fn set_font(&mut self, name: &str, size: f64) {
        self.fs = size;
        if let Some(f) = self.cache.get(name) {
            self.font = Some(f.clone());
            return;
        }
        let fd = self.doc.dict_get(&self.res_fonts, name);
        let info = Rc::new(fd.as_dict().map(|d| FontInfo::load(self.doc, d)).unwrap_or(FontInfo {
            cid: false,
            to_unicode: HashMap::new(),
            widths: HashMap::new(),
            default_width: 500.0,
        }));
        self.cache.insert(name.to_owned(), info.clone());
        self.font = Some(info);
    }

    fn flush(&mut self) {
        let t = self.cur.trim();
        if !t.is_empty() {
            self.lines.push(Line { y: self.cur_y, text: t.to_owned() });
        }
        self.cur.clear();
    }

    fn move_to(&mut self, x: f64, y: f64) {
        self.ox = x;
        self.oy = y;
        self.cx = x;
    }

    fn next_line(&mut self) {
        let lead = if self.leading.abs() > 0.01 { self.leading } else { self.eff_size() * 1.2 };
        self.move_to(self.ox, self.oy - lead);
    }

    fn show(&mut self, s: &[u8]) {
        let Some(font) = self.font.clone() else { return };
        if !self.cur.is_empty() && (self.oy - self.cur_y).abs() > 0.3 * self.eff_size() {
            self.flush();
        }
        let step = if font.cid { 2 } else { 1 };
        for chunk in s.chunks(step) {
            let code = if chunk.len() == 2 { (chunk[0] as u32) << 8 | chunk[1] as u32 } else { chunk[0] as u32 };
            if self.cur.is_empty() {
                self.cur_y = self.oy;
            } else if self.cx - self.last_end > 0.2 * self.eff_size() && !self.cur.ends_with(' ') {
                self.cur.push(' ');
            }
            if let Some(t) = font.unicode(code) {
                self.cur.push_str(&t);
            }
            let w = font.widths.get(&code).copied().unwrap_or(font.default_width);
            let space = if !font.cid && code == 32 { self.tw } else { 0.0 };
            self.cx += (w / 1000.0 * self.fs + self.tc + space) * self.sx;
            self.last_end = self.cx;
        }
    }

    fn run(&mut self, content: &[u8]) {
        let mut p = Parser::new(content, 0, false);
        let mut args: Vec<Obj> = Vec::new();
        let num = |a: &[Obj], i: usize| a.get(i).and_then(Obj::as_f64).unwrap_or(0.0);
        while !p.at_end() {
            let Some(o) = p.parse_object() else { break };
            let Obj::Op(op) = o else {
                args.push(o);
                if args.len() > 64 {
                    args.remove(0);
                }
                continue;
            };
            match op.as_str() {
                "BT" => {
                    self.sx = 1.0;
                    self.move_to(0.0, 0.0);
                    self.last_end = 0.0;
                }
                "Tm" if args.len() >= 6 => {
                    let n = args.len() - 6;
                    self.sx = if num(&args, n).abs() > 1e-6 { num(&args, n) } else { 1.0 };
                    self.move_to(num(&args, n + 4), num(&args, n + 5));
                }
                "Td" | "TD" if args.len() >= 2 => {
                    let n = args.len() - 2;
                    if op == "TD" {
                        self.leading = -num(&args, n + 1);
                    }
                    self.move_to(self.ox + num(&args, n) * self.sx, self.oy + num(&args, n + 1) * self.sx);
                }
                "T*" => self.next_line(),
                "TL" => self.leading = num(&args, args.len().saturating_sub(1)),
                "Tc" => self.tc = num(&args, args.len().saturating_sub(1)),
                "Tw" => self.tw = num(&args, args.len().saturating_sub(1)),
                "Tf" if args.len() >= 2 => {
                    let n = args.len() - 2;
                    if let Some(name) = args[n].as_name().map(str::to_owned) {
                        self.set_font(&name, num(&args, n + 1));
                    }
                }
                "Tj" => {
                    if let Some(Obj::Str(s)) = args.last().cloned() {
                        self.show(&s);
                    }
                }
                "'" | "\"" => {
                    self.next_line();
                    if let Some(Obj::Str(s)) = args.last().cloned() {
                        self.show(&s);
                    }
                }
                "TJ" => {
                    if let Some(Obj::Array(a)) = args.last().cloned() {
                        for item in a {
                            match item {
                                Obj::Str(s) => self.show(&s),
                                n => {
                                    if let Some(v) = n.as_f64() {
                                        self.cx -= v / 1000.0 * self.eff_size();
                                    }
                                }
                            }
                        }
                    }
                }
                "BI" => {
                    // skip inline image data up to its EI marker
                    let d = p.data;
                    let mut i = p.pos;
                    while i + 2 < d.len() {
                        if d[i] == b'E' && d[i + 1] == b'I' && crate::object::is_white(d[i - 1]) && (i + 2 >= d.len() || crate::object::is_white(d[i + 2])) {
                            break;
                        }
                        i += 1;
                    }
                    p.pos = (i + 2).min(d.len());
                }
                _ => {}
            }
            args.clear();
        }
        self.flush();
    }
}

fn median(v: &mut Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v[(v.len() - 1) / 2]
}

/// Turns drawn lines into paragraphs: a line joins the one above unless the gap is much bigger
/// than normal line spacing or the text jumps back up the page (new column or block).
fn paragraphs_from(lines: &[Line], paras: &mut Vec<String>, open: &mut bool) {
    let mut gaps: Vec<f64> = lines.windows(2).map(|w| w[0].y - w[1].y).filter(|g| *g > 0.0).collect();
    let normal = median(&mut gaps);
    for (i, line) in lines.iter().enumerate() {
        let t = line.text.as_str();
        // lone page numbers
        if t.len() <= 4 && t.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let new_para = if i == 0 {
            !*open
        } else {
            let gap = lines[i - 1].y - line.y;
            gap <= 0.0 || (normal > 0.0 && gap > normal * 1.5)
        };
        match paras.last_mut() {
            Some(last) if *open && !new_para => {
                let glue = last.ends_with('-') && t.chars().next().is_some_and(char::is_lowercase);
                if glue {
                    last.pop();
                } else {
                    last.push(' ');
                }
                last.push_str(t);
            }
            _ => paras.push(t.to_owned()),
        }
        *open = true;
    }
    // a page that ends a sentence closes the paragraph, otherwise the next page may continue it
    if let Some(last) = paras.last() {
        if last.ends_with(['.', '!', '?', ':', '"', '\u{201d}']) {
            *open = false;
        }
    }
}

/// All text in the PDF, paragraphs separated by a blank line.
pub fn extract_text(path: &Path) -> Result<String, String> {
    let shown = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read '{shown}': {e}"))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("'{shown}' exceeds the 50 MB limit"));
    }
    let doc = Document::open(path.to_str().ok_or_else(|| format!("'{shown}' has an unsupported path"))?)
        .map_err(|e| format!("'{shown}' is not a readable PDF: {e}"))?;
    if doc.is_encrypted() {
        return Err(format!("'{shown}' is encrypted; remove the password first"));
    }
    let mut paras: Vec<String> = Vec::new();
    let mut open = false;
    let mut total = 0usize;
    for i in 0..doc.page_count() {
        let Some(page) = doc.page(i) else { continue };
        let mut r = Reader::new(&doc, &page);
        r.run(&doc.page_contents(&page));
        paragraphs_from(&r.lines, &mut paras, &mut open);
        total += r.lines.iter().map(|l| l.text.len()).sum::<usize>();
        if total as u64 > MAX_FILE_BYTES {
            break;
        }
    }
    let text = paras.join("\n\n");
    if text.trim().is_empty() {
        return Err(format!(
            "'{shown}' has no text layer (a scanned PDF?). Run OCR on it first, then try again"
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_pdf(content: &str) -> Vec<u8> {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        for (i, o) in objs.iter().enumerate() {
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        out.extend_from_slice(b"trailer\n<< /Root 1 0 R /Size 6 >>\n%%EOF\n");
        out
    }

    fn temp_pdf(content: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("azaro_polish_pdf_{n}"));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.pdf");
        fs::write(&f, make_pdf(content)).unwrap();
        (dir, f)
    }

    #[test]
    fn extracts_lines_into_paragraphs() {
        let content = "BT /F1 12 Tf 72 700 Td 14 TL (First line of the) Tj T* (same paragraph.) Tj 0 -40 Td (A new paragraph.) Tj ET";
        let (dir, f) = temp_pdf(content);
        let text = extract_text(&f).unwrap();
        assert_eq!(text, "First line of the same paragraph.\n\nA new paragraph.");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn splits_words_in_tj_arrays_by_kerning_gaps() {
        let content = "BT /F1 12 Tf 72 700 Td [(Hel) -20 (lo) -400 (world)] TJ ET";
        let (dir, f) = temp_pdf(content);
        assert_eq!(extract_text(&f).unwrap(), "Hello world");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pdf_without_text_gets_a_clear_error() {
        let (dir, f) = temp_pdf("0 0 100 100 re f");
        let err = extract_text(&f).unwrap_err();
        assert!(err.contains("no text layer"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_non_pdf_bytes() {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("azaro_polish_pdf_bad_{n}"));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("bad.pdf");
        fs::write(&f, b"this is not a pdf").unwrap();
        assert!(extract_text(&f).is_err());
        fs::remove_dir_all(&dir).ok();
    }
}
