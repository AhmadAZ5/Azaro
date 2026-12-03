//! Stream filters: Flate, LZW, ASCIIHex, ASCII85, RunLength, plus PNG/TIFF predictors.
//! Image codecs (DCT and friends) are handled later by the renderer.

use crate::object::{Dict, Obj};
use std::io::Read;

pub fn flate(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut d = flate2::read::ZlibDecoder::new(data);
    if d.read_to_end(&mut out).is_ok() {
        return out;
    }
    // Damaged stream: keep whatever decoded before the error, then try raw deflate.
    if out.is_empty() && data.len() > 2 {
        let mut d = flate2::read::DeflateDecoder::new(&data[2..]);
        let _ = d.read_to_end(&mut out);
    }
    out
}

pub fn ascii_hex(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut hi: Option<u8> = None;
    for &c in data {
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

pub fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut group = [0u32; 5];
    let mut n = 0;
    let mut i = 0;
    if data.starts_with(b"<~") {
        i = 2;
    }
    while i < data.len() {
        let c = data[i];
        i += 1;
        match c {
            b'~' => break,
            b'z' if n == 0 => out.extend_from_slice(&[0, 0, 0, 0]),
            b'!'..=b'u' => {
                group[n] = (c - b'!') as u32;
                n += 1;
                if n == 5 {
                    let v = group.iter().fold(0u32, |a, &d| a.wrapping_mul(85).wrapping_add(d));
                    out.extend_from_slice(&v.to_be_bytes());
                    n = 0;
                }
            }
            _ => {}
        }
    }
    if n > 1 {
        for g in group.iter_mut().skip(n) {
            *g = 84;
        }
        let v = group.iter().fold(0u32, |a, &d| a.wrapping_mul(85).wrapping_add(d));
        out.extend_from_slice(&v.to_be_bytes()[..n - 1]);
    }
    out
}

pub fn run_length(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let l = data[i] as usize;
        i += 1;
        if l == 128 {
            break;
        }
        if l < 128 {
            let end = (i + l + 1).min(data.len());
            out.extend_from_slice(&data[i..end]);
            i = end;
        } else if let Some(&b) = data.get(i) {
            out.resize(out.len() + 257 - l, b);
            i += 1;
        }
    }
    out
}

pub fn lzw(data: &[u8], early_change: bool) -> Vec<u8> {
    let early = early_change as usize;
    let mut table: Vec<(u32, u8)> = Vec::new(); // (prefix code or u32::MAX, byte)
    let mut out = Vec::new();
    let (mut bits, mut nbits) = (0u32, 0u32);
    let mut width = 9u32;
    let mut prev: Option<usize> = None;
    let mut scratch = Vec::new();

    fn expand(table: &[(u32, u8)], code: usize, buf: &mut Vec<u8>) {
        buf.clear();
        if code < 256 {
            buf.push(code as u8);
            return;
        }
        let mut c = code;
        while c >= 258 {
            let (p, b) = table[c - 258];
            buf.push(b);
            c = p as usize;
        }
        buf.push(c as u8);
        buf.reverse();
    }

    for &byte in data {
        bits = bits << 8 | byte as u32;
        nbits += 8;
        while nbits >= width {
            let code = ((bits >> (nbits - width)) & ((1 << width) - 1)) as usize;
            nbits -= width;
            if code == 256 {
                table.clear();
                width = 9;
                prev = None;
                continue;
            }
            if code == 257 {
                return out;
            }
            if let Some(p) = prev {
                let next = 258 + table.len();
                let first;
                if code < next {
                    expand(&table, code, &mut scratch);
                    first = scratch[0];
                } else {
                    expand(&table, p, &mut scratch);
                    first = scratch[0];
                    scratch.push(first);
                }
                table.push((p as u32, first));
                out.extend_from_slice(&scratch);
            } else {
                expand(&table, code, &mut scratch);
                out.extend_from_slice(&scratch);
            }
            prev = Some(code);
            let size = 258 + table.len() + early;
            width = match size {
                0..=511 => 9,
                512..=1023 => 10,
                1024..=2047 => 11,
                _ => 12,
            };
        }
    }
    out
}

pub fn predictor(data: Vec<u8>, parms: &Dict) -> Vec<u8> {
    let get = |k: &str, d: i64| parms.get(k).and_then(|o| o.as_i64()).unwrap_or(d);
    let pred = get("Predictor", 1);
    if pred < 2 {
        return data;
    }
    let colors = get("Colors", 1).max(1) as usize;
    let bpc = get("BitsPerComponent", 8).max(1) as usize;
    let columns = get("Columns", 1).max(1) as usize;
    let bpp = (colors * bpc).div_ceil(8).max(1);
    let row = (colors * bpc * columns).div_ceil(8);

    if pred == 2 {
        // TIFF predictor, 8 bit only
        if bpc != 8 {
            return data;
        }
        let mut data = data;
        for r in data.chunks_mut(row) {
            for i in bpp..r.len() {
                r[i] = r[i].wrapping_add(r[i - bpp]);
            }
        }
        return data;
    }

    let stride = row + 1;
    let rows = data.len().div_ceil(stride);
    let mut out = vec![0u8; rows * row];
    let mut prev = vec![0u8; row];
    let mut cur = vec![0u8; row];
    for (ri, chunk) in data.chunks(stride).enumerate() {
        let ft = chunk[0];
        cur.iter_mut().for_each(|b| *b = 0);
        let n = (chunk.len() - 1).min(row);
        cur[..n].copy_from_slice(&chunk[1..1 + n]);
        for i in 0..row {
            let a = if i >= bpp { cur[i - bpp] as i32 } else { 0 };
            let b = prev[i] as i32;
            let c = if i >= bpp { prev[i - bpp] as i32 } else { 0 };
            let add = match ft {
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
                }
                _ => 0,
            };
            cur[i] = cur[i].wrapping_add(add as u8);
        }
        out[ri * row..(ri + 1) * row].copy_from_slice(&cur);
        std::mem::swap(&mut prev, &mut cur);
    }
    out
}

/// Result of applying a filter chain. `stopped_at` names an image codec
/// we leave undecoded (DCTDecode, JPXDecode, CCITTFaxDecode, JBIG2Decode).
pub struct Decoded {
    pub data: Vec<u8>,
    pub stopped_at: Option<String>,
}

pub fn apply(raw: &[u8], filters: &[String], parms: &[Dict]) -> Decoded {
    let mut data = raw.to_vec();
    for (i, f) in filters.iter().enumerate() {
        let empty = Dict::new();
        let p = parms.get(i).unwrap_or(&empty);
        data = match f.as_str() {
            "FlateDecode" | "Fl" => predictor(flate(&data), p),
            "LZWDecode" | "LZW" => {
                let early = p.get("EarlyChange").and_then(|o| o.as_i64()).unwrap_or(1) != 0;
                predictor(lzw(&data, early), p)
            }
            "ASCIIHexDecode" | "AHx" => ascii_hex(&data),
            "ASCII85Decode" | "A85" => ascii85(&data),
            "RunLengthDecode" | "RL" => run_length(&data),
            "Crypt" => data,
            other => {
                return Decoded { data, stopped_at: Some(other.to_string()) };
            }
        };
    }
    Decoded { data, stopped_at: None }
}

pub fn filter_names(o: Option<&Obj>) -> Vec<String> {
    match o {
        Some(Obj::Name(n)) => vec![n.clone()],
        Some(Obj::Array(a)) => a.iter().filter_map(|x| x.as_name().map(String::from)).collect(),
        _ => vec![],
    }
}
