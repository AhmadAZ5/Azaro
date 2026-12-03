//! PDF fonts: widths, encodings and glyph lookup for embedded TrueType and
//! OpenType fonts (simple fonts and Type0/CID fonts). Fonts that are not
//! embedded, and embedded Type1 and bare CFF until they get their own
//! outlines, are drawn with a matching system font.

use crate::document::Document;
use crate::object::{Dict, Obj};
use std::collections::HashMap;
use ttf_parser::{Face, GlyphId};

pub struct Font {
    pub data: Option<Vec<u8>>,
    /// bare CFF program (FontFile3 /Type1C or /CIDFontType0C)
    pub cff: Option<Vec<u8>>,
    pub cid: bool,
    widths: HashMap<u32, f64>,
    default_width: f64,
    /// simple fonts: code -> glyph name from /Differences
    names: HashMap<u8, String>,
    base: [char; 256],
    cid_to_gid: Option<Vec<u8>>,
    /// code -> text from the /ToUnicode CMap
    to_unicode: HashMap<u32, String>,
    /// symbolic simple font without /Encoding: codes index the font's own (3,0) or (1,0) cmap
    symbolic: bool,
}

/// PDF 9.6.6.4: a code looked up directly in the (3,0) symbol cmap (also at 0xF000 + code)
/// or the (1,0) Mac cmap. ttf-parser's glyph_index only searches Unicode cmaps.
fn raw_cmap(face: &Face, code: u32) -> Option<GlyphId> {
    for st in face.tables().cmap?.subtables {
        let g = match (st.platform_id, st.encoding_id) {
            (ttf_parser::PlatformId::Windows, 0) => st.glyph_index(code).or_else(|| st.glyph_index(0xF000 + code)),
            (ttf_parser::PlatformId::Macintosh, 0) => st.glyph_index(code),
            _ => None,
        };
        if let Some(g) = g.filter(|g| g.0 != 0) {
            return Some(g);
        }
    }
    None
}

/// Reads bfchar and bfrange entries of a ToUnicode CMap. Destinations are UTF-16BE;
/// a range either counts up from one destination or lists one destination per code.
fn parse_to_unicode(data: &[u8]) -> HashMap<u32, String> {
    use crate::object::Parser;
    let code = |b: &[u8]| b.iter().fold(0u32, |a, &x| a << 8 | x as u32);
    let text = |b: &[u8]| String::from_utf16_lossy(&b.chunks(2).map(|c| (c[0] as u16) << 8 | *c.get(1).unwrap_or(&0) as u16).collect::<Vec<_>>());
    let mut out = HashMap::new();
    let mut p = Parser::new(data, 0, false);
    let mut mode = 0; // 1 bfchar, 2 bfrange
    let mut ops: Vec<Obj> = Vec::new();
    while !p.at_end() {
        let Some(o) = p.parse_object() else { break };
        match o {
            Obj::Op(op) => {
                match op.as_str() {
                    "beginbfchar" => mode = 1,
                    "beginbfrange" => mode = 2,
                    "endbfchar" | "endbfrange" => mode = 0,
                    _ => {}
                }
                ops.clear();
            }
            o if mode == 1 => {
                ops.push(o);
                if let [Obj::Str(src), Obj::Str(dst)] = &ops[..] {
                    out.insert(code(src), text(dst));
                }
                if ops.len() >= 2 {
                    ops.clear();
                }
            }
            o if mode == 2 => {
                ops.push(o);
                if ops.len() == 3 {
                    if let (Obj::Str(lo), Obj::Str(hi)) = (&ops[0], &ops[1]) {
                        let (lo, hi) = (code(lo), code(hi).min(code(lo) + 65535));
                        match &ops[2] {
                            Obj::Str(d) if !d.is_empty() => {
                                let mut u: Vec<u16> = d.chunks(2).map(|c| (c[0] as u16) << 8 | *c.get(1).unwrap_or(&0) as u16).collect();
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
                                        out.insert(lo + k as u32, text(d));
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

/// Adobe glyph name of a character, for the Latin set WinAnsi covers.
fn glyph_name(c: char) -> Option<String> {
    if c.is_ascii_alphabetic() {
        return Some(c.to_string());
    }
    let n = match c {
        '0' => "zero", '1' => "one", '2' => "two", '3' => "three", '4' => "four",
        '5' => "five", '6' => "six", '7' => "seven", '8' => "eight", '9' => "nine",
        ' ' => "space", '.' => "period", ',' => "comma", ':' => "colon", ';' => "semicolon",
        '-' => "hyphen", '\'' => "quotesingle", '"' => "quotedbl", '(' => "parenleft", ')' => "parenright",
        '/' => "slash", '\\' => "backslash", '@' => "at", '&' => "ampersand", '!' => "exclam",
        '?' => "question", '#' => "numbersign", '$' => "dollar", '%' => "percent", '*' => "asterisk",
        '+' => "plus", '=' => "equal", '<' => "less", '>' => "greater", '[' => "bracketleft",
        ']' => "bracketright", '{' => "braceleft", '}' => "braceright", '_' => "underscore", '|' => "bar",
        '~' => "asciitilde", '^' => "asciicircum", '`' => "grave",
        '\u{2019}' => "quoteright", '\u{2018}' => "quoteleft", '\u{201C}' => "quotedblleft", '\u{201D}' => "quotedblright",
        '\u{2013}' => "endash", '\u{2014}' => "emdash", '\u{2022}' => "bullet", '\u{2026}' => "ellipsis",
        '\u{A9}' => "copyright", '\u{AE}' => "registered", '\u{B0}' => "degree", '\u{B1}' => "plusminus",
        '\u{D7}' => "multiply", '\u{B5}' => "mu", '\u{A7}' => "section", '\u{B6}' => "paragraph",
        _ => return None,
    };
    Some(n.to_string())
}

/// Text for a glyph name: single letters, uniXXXX, and the names common in Latin text.
fn name_to_text(n: &str) -> Option<String> {
    if n.chars().count() == 1 {
        return Some(n.to_string());
    }
    if let Some(c) = n.strip_prefix("uni").and_then(|h| u32::from_str_radix(&h[..h.len().min(4)], 16).ok()).and_then(char::from_u32) {
        return Some(c.to_string());
    }
    let s = match n.split('.').next().unwrap_or(n) {
        "space" => " ",
        "period" => ".",
        "comma" => ",",
        "colon" => ":",
        "semicolon" => ";",
        "hyphen" | "minus" => "-",
        "endash" => "\u{2013}",
        "emdash" => "\u{2014}",
        "quoteright" | "quotesingle" => "'",
        "quoteleft" => "\u{2018}",
        "quotedblleft" => "\u{201C}",
        "quotedblright" => "\u{201D}",
        "parenleft" => "(",
        "parenright" => ")",
        "slash" => "/",
        "fi" => "fi",
        "fl" => "fl",
        "ff" => "ff",
        "ffi" => "ffi",
        "bullet" => "\u{2022}",
        "zero" => "0",
        "one" => "1",
        "two" => "2",
        "three" => "3",
        "four" => "4",
        "five" => "5",
        "six" => "6",
        "seven" => "7",
        "eight" => "8",
        "nine" => "9",
        _ => return None,
    };
    Some(s.to_string())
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
        let mut cff = None;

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
                if d.starts_with(b"OTTO") || d.starts_with(&[0, 1, 0, 0]) || d.starts_with(b"true") {
                    data = Some(d);
                } else if ttf_parser::cff::Table::parse(&d).is_some() {
                    cff = Some(d);
                }
            }
        }
        let flags = doc.dict_get(&desc_owner, "FontDescriptor").as_dict().and_then(|d| doc.dict_get(d, "Flags").as_i64()).unwrap_or(0);
        if data.is_none() && cff.is_none() && !cid {
            data = system_font(doc.dict_get(fd, "BaseFont").as_name().unwrap_or(""), flags);
        }
        let to_unicode = match doc.dict_get(fd, "ToUnicode") {
            Obj::Stream(s) => parse_to_unicode(&doc.decode(&s).data),
            _ => HashMap::new(),
        };
        let symbolic = !cid && flags & 4 != 0 && matches!(doc.dict_get(fd, "Encoding"), Obj::Null);
        let mut f = Font { data, cff, cid, symbolic, widths, default_width, names, base, cid_to_gid, to_unicode };
        // the standard 14 fonts usually come without /Widths: take them from the stand-in font
        if f.widths.is_empty() && !f.cid {
            if let Some(face) = f.data.as_deref().and_then(|d| Face::parse(d, 0).ok()) {
                let upem = face.units_per_em().max(1) as f64;
                let w: HashMap<u32, f64> = (0..256u32)
                    .filter_map(|c| f.glyph(&face, c).and_then(|g| face.glyph_hor_advance(g)).map(|a| (c, a as f64 * 1000.0 / upem)))
                    .collect();
                f.widths = w;
            }
        }
        f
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

    /// The text a code stands for, for search and selection.
    pub fn unicode(&self, code: u32) -> Option<String> {
        if let Some(s) = self.to_unicode.get(&code) {
            return Some(s.clone());
        }
        if self.cid {
            return None;
        }
        if let Some(t) = self.names.get(&(code as u8)).and_then(|n| name_to_text(n)) {
            return Some(t);
        }
        let c = self.base[(code & 0xff) as usize];
        (c != '\0').then(|| c.to_string())
    }

    /// Glyph in a bare CFF font: CID fonts use the code as glyph id, simple fonts go by
    /// the /Differences glyph name first, then the font's own encoding.
    pub fn cff_glyph(&self, cff: &ttf_parser::cff::Table, code: u32) -> Option<GlyphId> {
        if self.cid {
            return Some(GlyphId(code as u16));
        }
        // the PDF encoding wins over the font's built in one, so go code -> character -> glyph name
        let by_base = || glyph_name(self.base[(code & 0xff) as usize]).and_then(|n| cff.glyph_index_by_name(&n));
        self.names
            .get(&(code as u8))
            .and_then(|n| cff.glyph_index_by_name(n))
            .or_else(by_base)
            .or_else(|| cff.glyph_index(code as u8))
            .filter(|g| g.0 != 0)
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
        if self.symbolic {
            if let Some(g) = raw_cmap(face, code) {
                return Some(g);
            }
        }
        let ch = self.base[c as usize];
        if let Some(g) = face.glyph_index(ch) {
            return Some(g);
        }
        // symbolic fonts: private-use range, then raw code, then the non-Unicode cmaps
        char::from_u32(0xF000 + code)
            .and_then(|u| face.glyph_index(u))
            .or_else(|| char::from_u32(code).and_then(|u| face.glyph_index(u)))
            .or_else(|| raw_cmap(face, code))
    }
}

/// A system font standing in for `base`. The Windows core fonts and the Liberation
/// fonts share the advance widths of Times, Helvetica and Courier, so text keeps its layout.
/// shortcut: the file is read again for every page render, add a small shared cache if profiling shows it.
fn system_font(base: &str, flags: i64) -> Option<Vec<u8>> {
    let name = base.split_once('+').map(|(_, n)| n).unwrap_or(base).to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let bold = has(&["bold", "black", "heavy", "semibold", "demi"]) || flags & (1 << 18) != 0;
    let italic = has(&["italic", "oblique"]) || flags & 64 != 0;
    let sans_name = has(&["sans", "arial", "helvetica"]);
    let family = if has(&["symbol"]) {
        "symbol"
    } else if has(&["courier", "mono"]) || flags & 1 != 0 {
        "mono"
    } else if !sans_name && (has(&["times", "roman", "georgia", "garamond", "cambria", "minion", "serif"]) || flags & 2 != 0) {
        "serif"
    } else {
        "sans"
    };
    let style = match (bold, italic) {
        (true, true) => 3,
        (true, false) => 1,
        (false, true) => 2,
        _ => 0,
    };
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let win_files: [&str; 4] = match family {
        "symbol" => ["symbol.ttf"; 4],
        "mono" => ["cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"],
        "serif" => ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"],
        _ => ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"],
    };
    let lib = match family {
        "mono" => "LiberationMono",
        "serif" => "LiberationSerif",
        _ => "LiberationSans",
    };
    let lib_style = ["Regular", "Bold", "Italic", "BoldItalic"][style];
    let mut paths = vec![win.clone() + win_files[style], win + win_files[0]];
    for dir in ["/usr/share/fonts/truetype/liberation/", "/usr/share/fonts/liberation/", "/usr/share/fonts/truetype/liberation2/", "/usr/share/fonts/liberation-fonts/"] {
        paths.push(format!("{dir}{lib}-{lib_style}.ttf"));
    }
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

fn encoding_by_name(n: &str) -> [char; 256] {
    // MacRoman and Standard differ mainly above 127; WinAnsi is the safe default.
    let _ = n;
    win_ansi()
}
