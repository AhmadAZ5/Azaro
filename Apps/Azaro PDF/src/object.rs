//! PDF object model and the lexer/parser that turns bytes into objects.
//! Used both for the file body and for page content streams.

use std::collections::HashMap;
use std::rc::Rc;

pub type Dict = HashMap<String, Obj>;

#[derive(Debug, Clone)]
pub struct Stream {
    pub dict: Dict,
    pub raw: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum Obj {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Str(Vec<u8>),
    Name(String),
    Array(Vec<Obj>),
    Dict(Dict),
    Stream(Rc<Stream>),
    Ref(u32, u16),
    /// Bare keyword; only appears when parsing content streams (operators).
    Op(String),
}

impl Obj {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Obj::Int(i) => Some(*i as f64),
            Obj::Real(r) => Some(*r),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Obj::Int(i) => Some(*i),
            Obj::Real(r) => Some(*r as i64),
            _ => None,
        }
    }
    pub fn as_name(&self) -> Option<&str> {
        match self {
            Obj::Name(n) => Some(n),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Vec<Obj>> {
        match self {
            Obj::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Obj::Dict(d) => Some(d),
            Obj::Stream(s) => Some(&s.dict),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&[u8]> {
        match self {
            Obj::Str(s) => Some(s),
            _ => None,
        }
    }
}

pub fn is_white(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}
pub fn is_delim(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}
fn is_regular(b: u8) -> bool {
    !is_white(b) && !is_delim(b)
}

pub struct Parser<'a> {
    pub data: &'a [u8],
    pub pos: usize,
    /// Recognise `N G R` indirect references (file mode, not content streams).
    pub refs: bool,
}

impl<'a> Parser<'a> {
    pub fn new(data: &'a [u8], pos: usize, refs: bool) -> Self {
        Parser { data, pos, refs }
    }

    pub fn skip_ws(&mut self) {
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            if is_white(b) {
                self.pos += 1;
            } else if b == b'%' {
                while self.pos < self.data.len() && !matches!(self.data[self.pos], 10 | 13) {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    pub fn at_end(&mut self) -> bool {
        self.skip_ws();
        self.pos >= self.data.len()
    }

    /// Read a bare run of regular characters (keyword or number text).
    fn word(&mut self) -> &'a [u8] {
        let start = self.pos;
        while self.pos < self.data.len() && is_regular(self.data[self.pos]) {
            self.pos += 1;
        }
        &self.data[start..self.pos]
    }

    pub fn peek_keyword(&mut self, kw: &[u8]) -> bool {
        self.skip_ws();
        let save = self.pos;
        let w = self.word();
        self.pos = save;
        w == kw
    }

    pub fn parse_object(&mut self) -> Option<Obj> {
        self.skip_ws();
        let b = *self.data.get(self.pos)?;
        match b {
            b'/' => {
                self.pos += 1;
                Some(Obj::Name(self.name()))
            }
            b'(' => Some(Obj::Str(self.literal_string())),
            b'<' => {
                if self.data.get(self.pos + 1) == Some(&b'<') {
                    self.pos += 2;
                    Some(Obj::Dict(self.dict_body()))
                } else {
                    Some(Obj::Str(self.hex_string()))
                }
            }
            b'[' => {
                self.pos += 1;
                let mut v = Vec::new();
                loop {
                    self.skip_ws();
                    match self.data.get(self.pos) {
                        None => break,
                        Some(b']') => {
                            self.pos += 1;
                            break;
                        }
                        _ => match self.parse_object() {
                            Some(Obj::Op(_)) | None => {
                                // garbage inside array; skip a byte to guarantee progress
                                if self.pos < self.data.len() && !self.data[self.pos..].starts_with(b"]") {
                                    // already consumed by word(), nothing more to do
                                }
                            }
                            Some(o) => v.push(o),
                        },
                    }
                }
                Some(Obj::Array(v))
            }
            b']' | b')' | b'>' | b'{' | b'}' => {
                // stray delimiter: consume so callers always make progress
                self.pos += 1;
                if b == b'>' && self.data.get(self.pos) == Some(&b'>') {
                    self.pos += 1;
                }
                Some(Obj::Op(String::from_utf8_lossy(&[b]).into_owned()))
            }
            _ => {
                let w = self.word();
                if w.is_empty() {
                    self.pos += 1;
                    return Some(Obj::Null);
                }
                if let Some(n) = parse_number(w) {
                    if self.refs {
                        if let Obj::Int(i) = n {
                            if i >= 0 {
                                if let Some(r) = self.try_ref(i as u32) {
                                    return Some(r);
                                }
                            }
                        }
                    }
                    return Some(n);
                }
                Some(match w {
                    b"true" => Obj::Bool(true),
                    b"false" => Obj::Bool(false),
                    b"null" => Obj::Null,
                    _ => Obj::Op(String::from_utf8_lossy(w).into_owned()),
                })
            }
        }
    }

    fn try_ref(&mut self, num: u32) -> Option<Obj> {
        let save = self.pos;
        self.skip_ws();
        let w = self.word();
        if !w.is_empty() && w.iter().all(|c| c.is_ascii_digit()) {
            let generation: u32 = std::str::from_utf8(w).ok()?.parse().ok()?;
            self.skip_ws();
            let r = self.word();
            if r == b"R" {
                return Some(Obj::Ref(num, generation as u16));
            }
        }
        self.pos = save;
        None
    }

    fn name(&mut self) -> String {
        let mut out = Vec::new();
        while self.pos < self.data.len() && is_regular(self.data[self.pos]) {
            let c = self.data[self.pos];
            if c == b'#' && self.pos + 2 < self.data.len() + 0 {
                let h = &self.data[self.pos + 1..(self.pos + 3).min(self.data.len())];
                if h.len() == 2 {
                    if let Ok(s) = std::str::from_utf8(h) {
                        if let Ok(v) = u8::from_str_radix(s, 16) {
                            out.push(v);
                            self.pos += 3;
                            continue;
                        }
                    }
                }
            }
            out.push(c);
            self.pos += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn literal_string(&mut self) -> Vec<u8> {
        self.pos += 1; // (
        let mut depth = 1;
        let mut out = Vec::new();
        while self.pos < self.data.len() {
            let c = self.data[self.pos];
            self.pos += 1;
            match c {
                b'(' => {
                    depth += 1;
                    out.push(c);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(c);
                }
                b'\\' => {
                    let Some(&e) = self.data.get(self.pos) else { break };
                    self.pos += 1;
                    match e {
                        b'n' => out.push(10),
                        b'r' => out.push(13),
                        b't' => out.push(9),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut v = (e - b'0') as u32;
                            for _ in 0..2 {
                                match self.data.get(self.pos) {
                                    Some(d @ b'0'..=b'7') => {
                                        v = v * 8 + (*d - b'0') as u32;
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(v as u8);
                        }
                        13 => {
                            if self.data.get(self.pos) == Some(&10) {
                                self.pos += 1;
                            }
                        }
                        10 => {}
                        other => out.push(other),
                    }
                }
                13 => {
                    // bare CR or CRLF inside a string reads as LF
                    if self.data.get(self.pos) == Some(&10) {
                        self.pos += 1;
                    }
                    out.push(10);
                }
                _ => out.push(c),
            }
        }
        out
    }

    fn hex_string(&mut self) -> Vec<u8> {
        self.pos += 1; // <
        let mut out = Vec::new();
        let mut hi: Option<u8> = None;
        while self.pos < self.data.len() {
            let c = self.data[self.pos];
            self.pos += 1;
            if c == b'>' {
                break;
            }
            let v = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => continue,
            };
            match hi.take() {
                Some(h) => out.push(h << 4 | v),
                None => hi = Some(v),
            }
        }
        if let Some(h) = hi {
            out.push(h << 4);
        }
        out
    }

    fn dict_body(&mut self) -> Dict {
        let mut d = Dict::new();
        loop {
            self.skip_ws();
            match self.data.get(self.pos) {
                None => break,
                Some(b'>') => {
                    self.pos += 1;
                    if self.data.get(self.pos) == Some(&b'>') {
                        self.pos += 1;
                    }
                    break;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let key = self.name();
                    self.skip_ws();
                    // value missing (next is key or end)?
                    if matches!(self.data.get(self.pos), Some(b'>') | None) {
                        continue;
                    }
                    match self.parse_object() {
                        Some(Obj::Op(_)) | None => {}
                        Some(v) => {
                            d.insert(key, v);
                        }
                    }
                }
                _ => {
                    // junk between entries; skip a token
                    let _ = self.parse_object();
                }
            }
        }
        d
    }
}

fn parse_number(w: &[u8]) -> Option<Obj> {
    let first = *w.first()?;
    if !(first.is_ascii_digit() || matches!(first, b'+' | b'-' | b'.')) {
        return None;
    }
    let s = std::str::from_utf8(w).ok()?;
    if let Ok(i) = s.parse::<i64>() {
        return Some(Obj::Int(i));
    }
    // tolerate things like "--5", "5-3" and trailing junk the way real readers do
    let cleaned: String = {
        let mut out = String::new();
        let mut seen_dot = false;
        for (i, ch) in s.chars().enumerate() {
            match ch {
                '+' | '-' if out.is_empty() || (i == 0) => {
                    if out.is_empty() {
                        out.push(ch)
                    }
                }
                '-' | '+' => break,
                '.' if !seen_dot => {
                    seen_dot = true;
                    out.push('.')
                }
                '0'..='9' => out.push(ch),
                _ => break,
            }
        }
        out
    };
    cleaned.parse::<f64>().ok().map(Obj::Real).or_else(|| {
        if cleaned == "-" || cleaned == "." || cleaned.is_empty() {
            Some(Obj::Int(0))
        } else {
            None
        }
    })
}
