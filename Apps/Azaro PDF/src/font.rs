//! PDF fonts: widths, encodings and glyph lookup for embedded TrueType and
//! OpenType fonts (simple fonts and Type0/CID fonts). Type1 and bare CFF
//! come later; until then those fonts advance correctly but draw nothing.

use crate::document::Document;
use crate::object::{Dict, Obj};
use std::collections::HashMap;
use ttf_parser::{Face, GlyphId};

pub struct Font {
    pub data: Option<Vec<u8>>,
    pub cid: bool,
    widths: HashMap<u32, f64>,
    default_width: f64,
    /// simple fonts: code -> glyph name from /Differences
    names: HashMap<u8, String>,
    base: [char; 256],
    cid_to_gid: Option<Vec<u8>>,
}

const CP1252_HIGH: [u32; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90,
    0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

fn win_ansi() -> [char; 256] {
    let mut t = ['\0'; 256];
    for (i, c) in t.iter_mut().enumerate() {
        let u = match i {
            0x80..=0x9F => CP1252_HIGH[i - 0x80],
            _ => i as u32,
        };
        *c = char::from_u32(u).unwrap_or('\0');
    }
    t
}

impl Font {
    pub fn load(doc: &Document, fd: &Dict) -> Font {
        let subtype = doc.dict_get(fd, "Subtype");
        let cid = subtype.as_name() == Some("Type0");
        let mut widths = HashMap::new();
        let mut default_width = 500.0;
        let mut names = HashMap::new();
        let mut base = win_ansi();
        let mut cid_to_gid = None;
        let mut data = None;

        let mut desc_owner = fd.clone();
        if cid {
            if let Obj::Array(a) = doc.dict_get(fd, "DescendantFonts") {
                if let Some(d) = a.first().map(|x| doc.resolve(x)).and_then(|x| x.as_dict().cloned()) {
                    desc_owner = d;
                }
            }
            default_width = doc.dict_get(&desc_owner, "DW").as_f64().unwrap_or(1000.0);
            if let Obj::Array(w) = doc.dict_get(&desc_owner, "W") {
                let w: Vec<Obj> = w.iter().map(|x| doc.resolve(x)).collect();
                let mut i = 0;
                while i < w.len() {
                    let Some(c1) = w[i].as_i64() else { break };
                    match w.get(i + 1) {
                        Some(Obj::Array(list)) => {
                            for (k, v) in list.iter().enumerate() {
                                widths.insert(c1 as u32 + k as u32, doc.resolve(v).as_f64().unwrap_or(0.0));
                            }
                            i += 2;
                        }
                        Some(c2) => {
                            let (c2, wv) = (c2.as_i64().unwrap_or(c1), w.get(i + 2).and_then(|x| x.as_f64()).unwrap_or(0.0));
                            for c in c1..=c2.min(c1 + 70000) {
                                widths.insert(c as u32, wv);
                            }
                            i += 3;
                        }
                        None => break,
                    }
                }
            }
            if let Obj::Stream(s) = doc.dict_get(&desc_owner, "CIDToGIDMap") {
                cid_to_gid = Some(doc.decode(&s).data);
            }
        } else {
            let first = doc.dict_get(fd, "FirstChar").as_i64().unwrap_or(0);
            if let Obj::Array(w) = doc.dict_get(fd, "Widths") {
                for (i, v) in w.iter().enumerate() {
                    widths.insert((first + i as i64) as u32, doc.resolve(v).as_f64().unwrap_or(0.0));
                }
            }
            let fdesc = doc.dict_get(fd, "FontDescriptor");
            default_width = fdesc.as_dict().and_then(|d| doc.dict_get(d, "MissingWidth").as_f64()).unwrap_or(if widths.is_empty() { 500.0 } else { 0.0 });
            match doc.dict_get(fd, "Encoding") {
                Obj::Dict(e) => {
                    if let Some(n) = doc.dict_get(&e, "BaseEncoding").as_name() {
                        base = encoding_by_name(n);
                    }
                    if let Obj::Array(diff) = doc.dict_get(&e, "Differences") {
                        let mut code = 0i64;
                        for item in diff {
                            match doc.resolve(&item) {
                                Obj::Int(i) => code = i,
                                Obj::Name(n) => {
                                    if (0..256).contains(&code) {
                                        names.insert(code as u8, n);
                                    }
                                    code += 1;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Obj::Name(n) => base = encoding_by_name(&n),
                _ => {}
            }
        }

        if let Some(fdesc) = doc.dict_get(&desc_owner, "FontDescriptor").as_dict() {
            if let Obj::Stream(s) = doc.dict_get(fdesc, "FontFile2") {
                data = Some(doc.decode(&s).data);
            } else if let Obj::Stream(s) = doc.dict_get(fdesc, "FontFile3") {
                let d = doc.decode(&s).data;
                // only full OpenType/sfnt wrappers are usable for now
                if d.starts_with(b"OTTO") || d.starts_with(&[0, 1, 0, 0]) || d.starts_with(b"true") {
                    data = Some(d);
                }
            }
        }
        Font { data, cid, widths, default_width, names, base, cid_to_gid }
    }

    /// Split a string operand into (code, advance-width in 1/1000 em, is_space).
    pub fn decode<'a>(&'a self, s: &'a [u8]) -> impl Iterator<Item = (u32, f64, bool)> + 'a {
        let step = if self.cid { 2 } else { 1 };
        s.chunks(step).map(move |c| {
            let code = if c.len() == 2 { (c[0] as u32) << 8 | c[1] as u32 } else { c[0] as u32 };
            let w = self.widths.get(&code).copied().unwrap_or(self.default_width);
            (code, w, !self.cid && code == 32)
        })
    }

    pub fn glyph(&self, face: &Face, code: u32) -> Option<GlyphId> {
        if self.cid {
            let gid = match &self.cid_to_gid {
                Some(m) => {
                    let i = code as usize * 2;
                    if i + 1 < m.len() { (m[i] as u16) << 8 | m[i + 1] as u16 } else { 0 }
                }
                None => code as u16,
            };
            return Some(GlyphId(gid));
        }
        let c = code as u8;
        if let Some(n) = self.names.get(&c) {
            if let Some(g) = face.glyph_index_by_name(n) {
                return Some(g);
            }
            if let Some(hex) = n.strip_prefix("uni").and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
                if let Some(g) = face.glyph_index(hex) {
                    return Some(g);
                }
            }
        }
        let ch = self.base[c as usize];
        if let Some(g) = face.glyph_index(ch) {
            return Some(g);
        }
        // symbolic fonts: private-use range, then raw code
        char::from_u32(0xF000 + code).and_then(|u| face.glyph_index(u)).or_else(|| char::from_u32(code).and_then(|u| face.glyph_index(u)))
    }
}

fn encoding_by_name(n: &str) -> [char; 256] {
    // MacRoman and Standard differ mainly above 127; WinAnsi is the safe default.
    let _ = n;
    win_ansi()
}
