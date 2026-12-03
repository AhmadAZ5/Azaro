//! Lazy PDF document: reads only the xref, trailer and page tree up front.
//! Objects are fetched from disk by byte offset when asked for and never
//! kept here; callers (the page window) own the cache.

use crate::filter;
use crate::object::{Dict, Obj, Parser, Stream};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::rc::Rc;

#[derive(Debug, Clone, Copy)]
enum Entry {
    Offset(u64),
    InStream(u32, u32),
}

pub struct Document {
    file: RefCell<File>,
    len: u64,
    xref: HashMap<u32, Entry>,
    pub trailer: Dict,
    /// Last decoded object stream, so neighbours in it are cheap.
    objstm: RefCell<Option<(u32, Rc<Vec<(u32, Obj)>>)>>,
    pub recovered: bool,
}

#[derive(Debug, Clone)]
pub struct Page {
    pub index: usize,
    pub dict: Dict,
    pub media_box: [f64; 4],
    pub rotate: i64,
    /// object number and generation of the page dictionary, needed to update it on save
    pub obj: Option<(u32, u16)>,
}

impl Document {
    pub fn open(path: &str) -> Result<Document, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        let mut doc = Document {
            file: RefCell::new(file),
            len,
            xref: HashMap::new(),
            trailer: Dict::new(),
            objstm: RefCell::new(None),
            recovered: false,
        };
        if doc.load_xref().is_err() || !doc.root_ok() {
            doc.recover()?;
        }
        Ok(doc)
    }

    fn root_ok(&self) -> bool {
        match self.trailer.get("Root") {
            Some(r) => self.resolve(r).as_dict().is_some_and(|d| d.contains_key("Pages")),
            None => false,
        }
    }

    // ---------- raw reading ----------

    fn read_at(&self, off: u64, n: usize) -> Vec<u8> {
        if off >= self.len {
            return Vec::new();
        }
        let n = n.min((self.len - off) as usize);
        let mut buf = vec![0u8; n];
        let mut f = self.file.borrow_mut();
        if f.seek(SeekFrom::Start(off)).is_err() || f.read_exact(&mut buf).is_err() {
            return Vec::new();
        }
        buf
    }

    // ---------- xref ----------

    fn load_xref(&mut self) -> Result<(), String> {
        let tail_len = 2048.min(self.len as usize);
        let tail = self.read_at(self.len - tail_len as u64, tail_len);
        let p = rfind(&tail, b"startxref").ok_or("no startxref")?;
        let mut ps = Parser::new(&tail, p + 9, false);
        let mut off = ps.parse_object().and_then(|o| o.as_i64()).ok_or("bad startxref")? as u64;

        let mut seen = Vec::new();
        let mut first = true;
        loop {
            if seen.contains(&off) || seen.len() > 64 {
                break;
            }
            seen.push(off);
            let trailer = self.read_xref_section(off)?;
            if first {
                self.trailer = trailer.clone();
                first = false;
            } else {
                for (k, v) in &trailer {
                    self.trailer.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
            if let Some(x) = trailer.get("XRefStm").and_then(|o| o.as_i64()) {
                let _ = self.read_xref_section(x as u64);
            }
            match trailer.get("Prev").and_then(|o| o.as_i64()) {
                Some(p) if p >= 0 => off = p as u64,
                _ => break,
            }
        }
        if self.xref.is_empty() {
            return Err("empty xref".into());
        }
        Ok(())
    }

    fn read_xref_section(&mut self, off: u64) -> Result<Dict, String> {
        let head = self.read_at(off, 64);
        let mut p = Parser::new(&head, 0, false);
        p.skip_ws();
        if head[p.pos..].starts_with(b"xref") {
            self.read_xref_table(off + p.pos as u64 + 4)
        } else {
            self.read_xref_stream(off)
        }
    }

    fn read_xref_table(&mut self, start: u64) -> Result<Dict, String> {
        // Read until "trailer"; tables are small (20 bytes per object).
        let mut size = 64 * 1024usize;
        let (buf, tpos) = loop {
            let buf = self.read_at(start, size);
            if let Some(t) = find(&buf, b"trailer") {
                break (buf, t);
            }
            if buf.len() < size {
                return Err("no trailer".into());
            }
            size *= 4;
        };
        let mut p = Parser::new(&buf[..tpos], 0, false);
        loop {
            p.skip_ws();
            if p.pos >= tpos {
                break;
            }
            let Some(first) = p.parse_object().and_then(|o| o.as_i64()) else { break };
            let Some(count) = p.parse_object().and_then(|o| o.as_i64()) else { break };
            for i in 0..count {
                let Some(o) = p.parse_object().and_then(|o| o.as_i64()) else { return Err("bad xref".into()) };
                let Some(_g) = p.parse_object().and_then(|o| o.as_i64()) else { return Err("bad xref".into()) };
                let Some(Obj::Op(kind)) = p.parse_object() else { return Err("bad xref".into()) };
                if kind == "n" && o > 0 {
                    self.xref.entry((first + i) as u32).or_insert(Entry::Offset(o as u64));
                }
            }
        }
        let mut tp = Parser::new(&buf, tpos + 7, true);
        match tp.parse_object() {
            Some(Obj::Dict(d)) => Ok(d),
            _ => Err("bad trailer".into()),
        }
    }

    fn read_xref_stream(&mut self, off: u64) -> Result<Dict, String> {
        let obj = self.read_indirect_at(off, None).ok_or("bad xref stream")?.1;
        let Obj::Stream(s) = obj else { return Err("xref is not a stream".into()) };
        let data = self.decode(&s).data;
        let w: Vec<usize> = s
            .dict
            .get("W")
            .and_then(|o| o.as_array())
            .map(|a| a.iter().map(|x| x.as_i64().unwrap_or(0).max(0) as usize).collect())
            .unwrap_or_default();
        if w.len() < 3 || w.iter().any(|&x| x > 8) {
            return Err("bad W".into());
        }
        let size = s.dict.get("Size").and_then(|o| o.as_i64()).unwrap_or(0);
        let index: Vec<i64> = match s.dict.get("Index").and_then(|o| o.as_array()) {
            Some(a) => a.iter().filter_map(|x| x.as_i64()).collect(),
            None => vec![0, size],
        };
        let rl = w[0] + w[1] + w[2];
        if rl == 0 {
            return Err("bad W".into());
        }
        let num = |b: &[u8]| b.iter().fold(0u64, |a, &x| a << 8 | x as u64);
        let mut pos = 0;
        for pair in index.chunks(2) {
            if pair.len() < 2 {
                break;
            }
            for i in 0..pair[1] {
                if pos + rl > data.len() {
                    break;
                }
                let r = &data[pos..pos + rl];
                pos += rl;
                let t = if w[0] == 0 { 1 } else { num(&r[..w[0]]) };
                let f2 = num(&r[w[0]..w[0] + w[1]]);
                let f3 = num(&r[w[0] + w[1]..]);
                let n = (pair[0] + i) as u32;
                match t {
                    1 => {
                        self.xref.entry(n).or_insert(Entry::Offset(f2));
                    }
                    2 => {
                        self.xref.entry(n).or_insert(Entry::InStream(f2 as u32, f3 as u32));
                    }
                    _ => {}
                }
            }
        }
        Ok(s.dict.clone())
    }

    // ---------- recovery ----------

    /// Rebuild the xref by scanning the whole file for "N G obj". Streams the
    /// file in blocks so even a recovery pass stays small.
    fn recover(&mut self) -> Result<(), String> {
        self.recovered = true;
        self.xref.clear();
        self.trailer.clear();
        *self.objstm.borrow_mut() = None;
        const BLOCK: usize = 256 * 1024;
        let mut off = 0u64;
        let mut trailers: Vec<Dict> = Vec::new();
        let mut xref_streams: Vec<u32> = Vec::new();
        while off < self.len {
            let buf = self.read_at(off, BLOCK + 64);
            let scan_end = if off + (BLOCK as u64) < self.len { BLOCK } else { buf.len() };
            let mut i = 0;
            while i < scan_end {
                let b = buf[i];
                if b == b'o' && buf[i..].starts_with(b"obj") && i > 0 {
                    // look back for "N G "
                    if let Some((num, start)) = back_header(&buf, i) {
                        self.xref.insert(num, Entry::Offset(off + start as u64));
                        // peek for /Type /XRef or /Type /ObjStm
                        let peek = &buf[i..(i + 300).min(buf.len())];
                        if find(peek, b"/XRef").is_some() {
                            xref_streams.push(num);
                        }
                    }
                    i += 3;
                } else if b == b't' && buf[i..].starts_with(b"trailer") {
                    let mut p = Parser::new(&buf, i + 7, true);
                    if let Some(Obj::Dict(d)) = p.parse_object() {
                        trailers.push(d);
                    }
                    i += 7;
                } else {
                    i += 1;
                }
            }
            off += BLOCK as u64;
        }
        for t in trailers.into_iter().rev() {
            for (k, v) in t {
                self.trailer.entry(k).or_insert(v);
            }
        }
        for n in xref_streams.iter().rev() {
            if let Obj::Stream(s) = self.get(*n) {
                for (k, v) in &s.dict {
                    if matches!(k.as_str(), "Root" | "Info" | "Encrypt" | "ID") {
                        self.trailer.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                }
            }
        }
        // Compressed objects: index every object stream.
        let nums: Vec<u32> = self.xref.keys().copied().collect();
        for n in nums {
            if let Obj::Stream(s) = self.get(n) {
                if s.dict.get("Type").and_then(|o| o.as_name()) == Some("ObjStm") {
                    if let Some(list) = self.parse_objstm(&s) {
                        for (idx, (num, _)) in list.iter().enumerate() {
                            self.xref.entry(*num).or_insert(Entry::InStream(n, idx as u32));
                        }
                    }
                }
            }
        }
        if !self.trailer.contains_key("Root") {
            // last resort: find a Catalog
            let nums: Vec<u32> = self.xref.keys().copied().collect();
            for n in nums {
                if let Some(d) = self.get(n).as_dict() {
                    if d.get("Type").and_then(|o| o.as_name()) == Some("Catalog") {
                        self.trailer.insert("Root".into(), Obj::Ref(n, 0));
                    }
                }
            }
        }
        if self.root_ok() { Ok(()) } else { Err("not a readable PDF".into()) }
    }

    // ---------- objects ----------

    /// Parse "N G obj ... endobj" at `off`. Returns (object number, object).
    fn read_indirect_at(&self, off: u64, want: Option<u32>) -> Option<(u32, Obj)> {
        let mut size = 8 * 1024usize;
        loop {
            let buf = self.read_at(off, size);
            let at_eof = buf.len() < size;
            let mut p = Parser::new(&buf, 0, false);
            let num = p.parse_object()?.as_i64()? as u32;
            p.parse_object()?.as_i64()?;
            if !p.peek_keyword(b"obj") {
                return None;
            }
            p.skip_ws();
            p.pos += 3;
            if want.is_some_and(|w| w != num) {
                return None;
            }
            p.refs = true;
            let obj = p.parse_object()?;
            // dictionary may have been cut by the chunk; retry bigger
            if !at_eof && p.pos + 16 >= buf.len() {
                size *= 4;
                continue;
            }
            if let Obj::Dict(d) = &obj {
                if p.peek_keyword(b"stream") {
                    p.skip_ws();
                    p.pos += 6;
                    if buf.get(p.pos) == Some(&13) {
                        p.pos += 1;
                    }
                    if buf.get(p.pos) == Some(&10) {
                        p.pos += 1;
                    }
                    let data_off = off + p.pos as u64;
                    let len = d.get("Length").map(|l| self.resolve(l)).and_then(|l| l.as_i64());
                    let raw = self.read_stream_data(data_off, len);
                    return Some((num, Obj::Stream(Rc::new(Stream { dict: d.clone(), raw }))));
                }
            }
            return Some((num, obj));
        }
    }

    fn read_stream_data(&self, off: u64, len: Option<i64>) -> Vec<u8> {
        if let Some(l) = len {
            if l >= 0 && off + l as u64 <= self.len {
                let after = self.read_at(off + l as u64, 24);
                let mut p = Parser::new(&after, 0, false);
                if p.peek_keyword(b"endstream") {
                    return self.read_at(off, l as usize);
                }
            }
        }
        // Length wrong or missing: scan for "endstream".
        let mut out = Vec::new();
        let mut pos = off;
        loop {
            let chunk = self.read_at(pos, 64 * 1024);
            if chunk.is_empty() {
                break;
            }
            let from = out.len().saturating_sub(9);
            out.extend_from_slice(&chunk);
            if let Some(i) = find(&out[from..], b"endstream") {
                out.truncate(from + i);
                break;
            }
            pos += chunk.len() as u64;
        }
        while matches!(out.last(), Some(10 | 13)) {
            out.pop();
        }
        out
    }

    pub fn get(&self, num: u32) -> Obj {
        match self.xref.get(&num) {
            Some(Entry::Offset(off)) => {
                if let Some((_, o)) = self.read_indirect_at(*off, Some(num)) {
                    return o;
                }
                Obj::Null
            }
            Some(Entry::InStream(stm, idx)) => {
                let list = self.objstm_list(*stm);
                if let Some(list) = list {
                    if let Some((n, o)) = list.get(*idx as usize) {
                        if *n == num {
                            return o.clone();
                        }
                    }
                    if let Some((_, o)) = list.iter().find(|(n, _)| *n == num) {
                        return o.clone();
                    }
                }
                Obj::Null
            }
            None => Obj::Null,
        }
    }

    fn objstm_list(&self, stm: u32) -> Option<Rc<Vec<(u32, Obj)>>> {
        if let Some((n, l)) = &*self.objstm.borrow() {
            if *n == stm {
                return Some(l.clone());
            }
        }
        let Obj::Stream(s) = self.get(stm) else { return None };
        let list = Rc::new(self.parse_objstm(&s)?);
        *self.objstm.borrow_mut() = Some((stm, list.clone()));
        Some(list)
    }

    fn parse_objstm(&self, s: &Stream) -> Option<Vec<(u32, Obj)>> {
        let n = s.dict.get("N")?.as_i64()?.max(0) as usize;
        let first = s.dict.get("First")?.as_i64()?.max(0) as usize;
        let data = self.decode(s).data;
        let mut hp = Parser::new(&data, 0, false);
        let mut heads = Vec::with_capacity(n);
        for _ in 0..n {
            let num = hp.parse_object()?.as_i64()? as u32;
            let off = hp.parse_object()?.as_i64()? as usize;
            heads.push((num, off));
        }
        let mut out = Vec::with_capacity(n);
        for (num, off) in heads {
            let mut p = Parser::new(&data, first + off, true);
            out.push((num, p.parse_object().unwrap_or(Obj::Null)));
        }
        Some(out)
    }

    /// Follow indirect references until a direct object is reached.
    pub fn resolve(&self, o: &Obj) -> Obj {
        let mut cur = o.clone();
        for _ in 0..32 {
            match cur {
                Obj::Ref(n, _) => cur = self.get(n),
                other => return other,
            }
        }
        Obj::Null
    }

    pub fn dict_get(&self, d: &Dict, key: &str) -> Obj {
        d.get(key).map(|o| self.resolve(o)).unwrap_or(Obj::Null)
    }

    pub fn decode(&self, s: &Stream) -> filter::Decoded {
        let filters = filter::filter_names(s.dict.get("Filter").or_else(|| s.dict.get("F")).map(|o| self.resolve(o)).as_ref());
        let parms: Vec<Dict> = match s.dict.get("DecodeParms").or_else(|| s.dict.get("DP")).map(|o| self.resolve(o)) {
            Some(Obj::Dict(d)) => vec![d],
            Some(Obj::Array(a)) => a.iter().map(|x| self.resolve(x).as_dict().cloned().unwrap_or_default()).collect(),
            _ => vec![],
        };
        filter::apply(&s.raw, &filters, &parms)
    }

    // ---------- pages ----------

    pub fn page_count(&self) -> usize {
        let Some(root) = self.trailer.get("Root").map(|r| self.resolve(r)) else { return 0 };
        let Some(rd) = root.as_dict() else { return 0 };
        let pages = self.dict_get(rd, "Pages");
        let Some(pd) = pages.as_dict() else { return 0 };
        match self.dict_get(pd, "Count").as_i64() {
            Some(c) if c > 0 => c as usize,
            _ => self.count_leaves(&pages, 0),
        }
    }

    fn count_leaves(&self, node: &Obj, depth: u32) -> usize {
        let Some(d) = node.as_dict() else { return 0 };
        if depth > 64 {
            return 0;
        }
        match self.dict_get(d, "Kids") {
            Obj::Array(kids) => kids.iter().map(|k| self.count_leaves(&self.resolve(k), depth + 1)).sum(),
            _ => 1,
        }
    }

    /// Fetch page `index` (0-based) by walking /Kids with /Count to skip subtrees.
    pub fn page(&self, index: usize) -> Option<Page> {
        let root = self.resolve(self.trailer.get("Root")?);
        let pages = self.dict_get(root.as_dict()?, "Pages");
        let mut inherited = Dict::new();
        let mut node = pages;
        let mut obj: Option<(u32, u16)> = None;
        let mut remaining = index;
        for _ in 0..64 {
            let d = node.as_dict()?.clone();
            for k in ["Resources", "MediaBox", "CropBox", "Rotate"] {
                if let Some(v) = d.get(k) {
                    inherited.insert(k.to_string(), v.clone());
                }
            }
            let kids = match self.dict_get(&d, "Kids") {
                Obj::Array(k) => k,
                _ => {
                    // leaf
                    let mut dict = d;
                    for (k, v) in inherited {
                        dict.entry(k).or_insert(v);
                    }
                    let mb = self.dict_get(&dict, "MediaBox");
                    let media_box = mb
                        .as_array()
                        .filter(|a| a.len() >= 4)
                        .map(|a| {
                            let v: Vec<f64> = a.iter().map(|x| self.resolve(x).as_f64().unwrap_or(0.0)).collect();
                            [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])]
                        })
                        .unwrap_or([0.0, 0.0, 612.0, 792.0]);
                    let rotate = self.dict_get(&dict, "Rotate").as_i64().unwrap_or(0).rem_euclid(360);
                    return Some(Page { index, dict, media_box, rotate, obj });
                }
            };
            let mut next = None;
            let mut next_obj = None;
            for k in kids {
                let kd = self.resolve(&k);
                let Some(kdd) = kd.as_dict() else { continue };
                let is_tree = kdd.contains_key("Kids");
                let count = if is_tree {
                    match self.dict_get(kdd, "Count").as_i64() {
                        Some(c) if c >= 0 => c as usize,
                        _ => self.count_leaves(&kd, 0),
                    }
                } else {
                    1
                };
                if remaining < count {
                    next = Some(kd);
                    next_obj = match k { Obj::Ref(n, g) => Some((n, g)), _ => None };
                    break;
                }
                remaining -= count;
            }
            node = next?;
            obj = next_obj;
        }
        None
    }

    /// Decoded, concatenated content stream bytes for a page.
    pub fn page_contents(&self, page: &Page) -> Vec<u8> {
        let mut out = Vec::new();
        let c = self.dict_get(&page.dict, "Contents");
        let parts: Vec<Obj> = match c {
            Obj::Array(a) => a.iter().map(|x| self.resolve(x)).collect(),
            Obj::Null => vec![],
            other => vec![other],
        };
        for p in parts {
            if let Obj::Stream(s) = p {
                out.extend_from_slice(&self.decode(&s).data);
                out.push(b'\n');
            }
        }
        out
    }

    pub fn is_encrypted(&self) -> bool {
        self.trailer.contains_key("Encrypt")
    }

    /// Resolves a page object reference `(obj_num, gen)` to its 0-based page index.
    pub fn page_index_of(&self, target_num: u32, target_gen: u16) -> Option<usize> {
        let root = self.resolve(self.trailer.get("Root")?);
        let pages = self.dict_get(root.as_dict()?, "Pages");
        let mut idx = 0usize;
        self.find_page_ref(&pages, (target_num, target_gen), &mut idx, 0)
    }

    fn find_page_ref(&self, node: &Obj, target: (u32, u16), idx: &mut usize, depth: usize) -> Option<usize> {
        if depth > 64 {
            return None;
        }
        let d = node.as_dict()?;
        let Obj::Array(kids) = self.dict_get(d, "Kids") else { return None };
        for k in kids {
            let kd = self.resolve(&k);
            let Some(kdd) = kd.as_dict() else { continue };
            if kdd.contains_key("Kids") {
                if let Some(found) = self.find_page_ref(&kd, target, idx, depth + 1) {
                    return Some(found);
                }
            } else {
                if matches!(k, Obj::Ref(n, g) if (n, g) == target) {
                    return Some(*idx);
                }
                *idx += 1;
            }
        }
        None
    }

    /// Resolves a PDF named destination from `/Dests` or `/Names -> /Dests`.
    pub fn named_dest(&self, name: &str) -> Option<Obj> {
        let root = self.resolve(self.trailer.get("Root")?);
        let rd = root.as_dict()?;
        if let Some(dests) = self.dict_get(rd, "Dests").as_dict() {
            if let Some(v) = dests.get(name) {
                return Some(self.resolve(v));
            }
        }
        let names = self.dict_get(rd, "Names");
        let dest_tree = self.dict_get(names.as_dict()?, "Dests");
        self.search_name_tree(&dest_tree, name.as_bytes(), 0)
    }

    fn search_name_tree(&self, node: &Obj, key: &[u8], depth: usize) -> Option<Obj> {
        if depth > 64 {
            return None;
        }
        let d = node.as_dict()?;
        if let Obj::Array(arr) = self.dict_get(d, "Limits") {
            if arr.len() >= 2 {
                if let (Some(lo), Some(hi)) = (self.resolve(&arr[0]).as_str(), self.resolve(&arr[1]).as_str()) {
                    if key < lo || key > hi {
                        return None;
                    }
                }
            }
        }
        if let Obj::Array(names) = self.dict_get(d, "Names") {
            for pair in names.chunks_exact(2) {
                if self.resolve(&pair[0]).as_str() == Some(key) {
                    return Some(self.resolve(&pair[1]));
                }
            }
        }
        if let Obj::Array(kids) = self.dict_get(d, "Kids") {
            for k in kids {
                let kd = self.resolve(&k);
                if let Some(found) = self.search_name_tree(&kd, key, depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}
fn rfind(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).rposition(|w| w == n)
}

/// Given the index of "obj" in `buf`, read back "N G " and return (N, start of N).
fn back_header(buf: &[u8], obj_at: usize) -> Option<(u32, usize)> {
    let mut i = obj_at;
    let skip_ws = |i: &mut usize| {
        while *i > 0 && crate::object::is_white(buf[*i - 1]) {
            *i -= 1;
        }
    };
    let digits = |i: &mut usize| -> Option<usize> {
        let end = *i;
        while *i > 0 && buf[*i - 1].is_ascii_digit() {
            *i -= 1;
        }
        if *i == end { None } else { Some(*i) }
    };
    skip_ws(&mut i);
    let gend = i;
    digits(&mut i)?;
    if gend == i || i == obj_at {
        return None;
    }
    let before_gen = i;
    skip_ws(&mut i);
    if i == before_gen {
        return None;
    }
    let nend = i;
    let nstart = digits(&mut i)?;
    if i > 0 && !crate::object::is_white(buf[i - 1]) && !crate::object::is_delim(buf[i - 1]) {
        // part of a longer word like "endobj"; ignore
        if buf[i - 1].is_ascii_alphabetic() {
            return None;
        }
    }
    let num: u32 = std::str::from_utf8(&buf[nstart..nend]).ok()?.parse().ok()?;
    Some((num, nstart))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    fn tmp(name: &str, data: &[u8]) -> String {
        let p = std::env::temp_dir().join(format!("azaro_test_{}_{}", std::process::id(), name));
        std::fs::write(&p, data).unwrap();
        p.to_string_lossy().into_owned()
    }

    /// Build a classic PDF with `n` pages, each with its own content stream.
    fn classic(n: usize, nested: bool) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = vec![];
        let mut add = |out: &mut Vec<u8>, body: String| {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", offs.len(), body).as_bytes());
        };
        add(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i * 2)).collect();
        if nested {
            // two-level tree: Pages -> two Pages nodes
            let half = n / 2;
            let a: Vec<String> = kids[..half].iter().cloned().collect();
            let b: Vec<String> = kids[half..].iter().cloned().collect();
            let (na, nb) = (3 + n * 2, 4 + n * 2);
            add(&mut out, format!("<< /Type /Pages /Kids [{} 0 R {} 0 R] /Count {} /MediaBox [0 0 300 400] >>", na, nb, n));
            for i in 0..n {
                let parent = if i < half { na } else { nb };
                add(&mut out, format!("<< /Type /Page /Parent {} 0 R /Contents {} 0 R >>", parent, 4 + i * 2));
                let c = format!("BT /F1 12 Tf ({}) Tj ET", i);
                add(&mut out, format!("<< /Length {} >>\nstream\n{}\nendstream", c.len(), c));
            }
            add(&mut out, format!("<< /Type /Pages /Parent 2 0 R /Kids [{}] /Count {} >>", a.join(" "), half));
            add(&mut out, format!("<< /Type /Pages /Parent 2 0 R /Kids [{}] /Count {} /Rotate 90 >>", b.join(" "), n - half));
        } else {
            add(&mut out, format!("<< /Type /Pages /Kids [{}] /Count {} /MediaBox [0 0 612 792] >>", kids.join(" "), n));
            for i in 0..n {
                add(&mut out, format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>", 4 + i * 2));
                let c = format!("BT /F1 12 Tf ({}) Tj ET", i);
                add(&mut out, format!("<< /Length {} >>\nstream\n{}\nendstream", c.len(), c));
            }
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1).as_bytes());
        for o in &offs {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", offs.len() + 1, xref).as_bytes());
        out
    }

    #[test]
    fn classic_flat() {
        let path = tmp("flat", &classic(5, false));
        let d = Document::open(&path).unwrap();
        assert!(!d.recovered);
        assert_eq!(d.page_count(), 5);
        let p = d.page(3).unwrap();
        assert_eq!(p.media_box, [0.0, 0.0, 612.0, 792.0]);
        assert!(String::from_utf8_lossy(&d.page_contents(&p)).contains("(3)"));
        assert!(d.page(5).is_none());
    }

    #[test]
    fn nested_tree_inherits() {
        let path = tmp("nested", &classic(6, true));
        let d = Document::open(&path).unwrap();
        assert_eq!(d.page_count(), 6);
        let p0 = d.page(0).unwrap();
        let p5 = d.page(5).unwrap();
        assert_eq!(p0.rotate, 0);
        assert_eq!(p5.rotate, 90);
        assert_eq!(p5.media_box, [0.0, 0.0, 300.0, 400.0]);
        assert!(String::from_utf8_lossy(&d.page_contents(&p5)).contains("(5)"));
    }

    #[test]
    fn broken_xref_is_recovered() {
        let mut data = classic(4, false);
        let n = data.len();
        // corrupt startxref value
        let s = rfind(&data, b"startxref").unwrap();
        data.splice(s + 10..n - 7, b"99999".iter().copied());
        let path = tmp("broken", &data);
        let d = Document::open(&path).unwrap();
        assert!(d.recovered);
        assert_eq!(d.page_count(), 4);
        assert!(String::from_utf8_lossy(&d.page_contents(&d.page(2).unwrap())).contains("(2)"));
    }

    #[test]
    fn wrong_stream_length_is_tolerated() {
        let mut data = classic(2, false);
        let s = String::from_utf8_lossy(&data).replace("/Length 23", "/Length 5");
        data = s.into_bytes();
        // offsets stay valid because only digits count changed by 0 chars
        let path = tmp("badlen", &data);
        let d = Document::open(&path).unwrap();
        let c = d.page_contents(&d.page(1).unwrap());
        assert!(String::from_utf8_lossy(&c).contains("(1)"));
    }

    /// PDF 1.5 style: xref stream, page objects inside a compressed object stream.
    #[test]
    fn xref_stream_and_objstm() {
        let zl = |b: &[u8]| {
            let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
            e.write_all(b).unwrap();
            e.finish().unwrap()
        };
        let mut out = b"%PDF-1.5\n".to_vec();
        // objstm (obj 4) holds obj 1 catalog, 2 pages, 3 page
        let bodies = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Contents 5 0 R >>"];
        let mut head = String::new();
        let mut body = String::new();
        for (i, b) in bodies.iter().enumerate() {
            head += &format!("{} {} ", i + 1, body.len());
            body += b;
            body += " ";
        }
        let first = head.len();
        let objstm = zl(format!("{}{}", head, body).as_bytes());
        let o4 = out.len();
        out.extend_from_slice(format!("4 0 obj\n<< /Type /ObjStm /N 3 /First {} /Filter /FlateDecode /Length {} >>\nstream\n", first, objstm.len()).as_bytes());
        out.extend_from_slice(&objstm);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        let o5 = out.len();
        let c = zl(b"0 0 m 10 10 l S");
        out.extend_from_slice(format!("5 0 obj\n<< /Filter /FlateDecode /Length {} >>\nstream\n", c.len()).as_bytes());
        out.extend_from_slice(&c);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        let o6 = out.len();
        // xref stream obj 6, W [1 2 1], entries 0..=6
        let mut rows: Vec<u8> = vec![];
        let mut row = |t: u8, a: u16, b: u8| {
            rows.push(t);
            rows.extend_from_slice(&a.to_be_bytes());
            rows.push(b);
        };
        row(0, 0, 255);
        row(2, 4, 0);
        row(2, 4, 1);
        row(2, 4, 2);
        row(1, o4 as u16, 0);
        row(1, o5 as u16, 0);
        row(1, o6 as u16, 0);
        let xs = zl(&rows);
        out.extend_from_slice(format!("6 0 obj\n<< /Type /XRef /Size 7 /W [1 2 1] /Root 1 0 R /Filter /FlateDecode /Length {} >>\nstream\n", xs.len()).as_bytes());
        out.extend_from_slice(&xs);
        out.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{}\n%%EOF\n", o6).as_bytes());
        let path = tmp("xrefstm", &out);
        let d = Document::open(&path).unwrap();
        assert!(!d.recovered);
        assert_eq!(d.page_count(), 1);
        let p = d.page(0).unwrap();
        assert_eq!(p.media_box, [0.0, 0.0, 100.0, 200.0]);
        assert_eq!(d.page_contents(&p), b"0 0 m 10 10 l S\n");
    }

    #[test]
    fn png_predictor_up() {
        let mut parms = Dict::new();
        parms.insert("Predictor".into(), Obj::Int(12));
        parms.insert("Columns".into(), Obj::Int(3));
        // row1: type 2 (up) over zero row: 1 2 3; row2: type 2: +1 +1 +1
        let out = filter::predictor(vec![2, 1, 2, 3, 2, 1, 1, 1], &parms);
        assert_eq!(out, vec![1, 2, 3, 2, 3, 4]);
    }

    #[test]
    fn ascii85_and_hex() {
        assert_eq!(filter::ascii_hex(b"48 65 6C6c 6F>"), b"Hello");
        assert_eq!(filter::ascii85(b"87cURDZ~>"), b"Hello");
    }
}
