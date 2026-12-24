//! Minimal ZIP reader and writer, just enough for .docx packages.
//! Entries are kept in their stored form so untouched parts are copied byte for byte.

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use std::io::{Read, Write};

pub struct Entry {
    pub name: String,
    pub method: u16,
    pub flags: u16,
    pub time: u16,
    pub date: u16,
    pub crc: u32,
    pub size: u32,
    pub comp: Vec<u8>,
}

fn u16le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

pub fn read_zip(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let bad = || "not a valid .docx (damaged zip package)".to_owned();
    let tail_start = bytes.len().saturating_sub(65_557);
    let eocd = (tail_start..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| u32le(bytes, i) == Some(0x0605_4b50))
        .ok_or_else(bad)?;
    let count = u16le(bytes, eocd + 10).ok_or_else(bad)? as usize;
    let mut pos = u32le(bytes, eocd + 16).ok_or_else(bad)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if u32le(bytes, pos) != Some(0x0201_4b50) {
            return Err(bad());
        }
        let flags = u16le(bytes, pos + 8).ok_or_else(bad)?;
        let method = u16le(bytes, pos + 10).ok_or_else(bad)?;
        let time = u16le(bytes, pos + 12).ok_or_else(bad)?;
        let date = u16le(bytes, pos + 14).ok_or_else(bad)?;
        let crc = u32le(bytes, pos + 16).ok_or_else(bad)?;
        let csize = u32le(bytes, pos + 20).ok_or_else(bad)?;
        let size = u32le(bytes, pos + 24).ok_or_else(bad)?;
        let nlen = u16le(bytes, pos + 28).ok_or_else(bad)? as usize;
        let elen = u16le(bytes, pos + 30).ok_or_else(bad)? as usize;
        let clen = u16le(bytes, pos + 32).ok_or_else(bad)? as usize;
        let local = u32le(bytes, pos + 42).ok_or_else(bad)? as usize;
        let name = String::from_utf8_lossy(bytes.get(pos + 46..pos + 46 + nlen).ok_or_else(bad)?).into_owned();
        pos += 46 + nlen + elen + clen;

        if flags & 1 != 0 {
            return Err("this .docx is password protected".to_owned());
        }
        if csize == u32::MAX || size == u32::MAX {
            return Err("this .docx uses zip64, which is not supported".to_owned());
        }
        if u32le(bytes, local) != Some(0x0403_4b50) {
            return Err(bad());
        }
        let ln = u16le(bytes, local + 26).ok_or_else(bad)? as usize;
        let le = u16le(bytes, local + 28).ok_or_else(bad)? as usize;
        let start = local + 30 + ln + le;
        let comp = bytes.get(start..start + csize as usize).ok_or_else(bad)?.to_vec();
        out.push(Entry { name, method, flags: flags & 0x0800, time, date, crc, size, comp });
    }
    Ok(out)
}

/// Unpacks one entry, refusing anything that inflates past `cap` bytes.
pub fn inflate(e: &Entry, cap: u64) -> Result<Vec<u8>, String> {
    match e.method {
        0 => {
            if e.comp.len() as u64 > cap {
                return Err(format!("'{}' is too large", e.name));
            }
            Ok(e.comp.clone())
        }
        8 => {
            let mut out = Vec::new();
            DeflateDecoder::new(&e.comp[..])
                .take(cap + 1)
                .read_to_end(&mut out)
                .map_err(|_| format!("'{}' inside the .docx is damaged", e.name))?;
            if out.len() as u64 > cap {
                return Err(format!("'{}' inside the .docx is too large", e.name));
            }
            Ok(out)
        }
        m => Err(format!("'{}' uses unsupported zip method {m}", e.name)),
    }
}

/// A new deflated entry holding `data`.
pub fn new_entry(name: &str, data: &[u8]) -> Entry {
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data).expect("writing to memory cannot fail");
    Entry {
        name: name.to_owned(),
        method: 8,
        flags: 0x0800,
        time: 0,
        date: 0x21, // 1980-01-01
        crc: crc32(data),
        size: data.len() as u32,
        comp: enc.finish().expect("writing to memory cannot fail"),
    }
}

pub fn write_zip(entries: &[Entry]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut offsets = Vec::with_capacity(entries.len());
    for e in entries {
        offsets.push(out.len() as u32);
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&e.flags.to_le_bytes());
        out.extend_from_slice(&e.method.to_le_bytes());
        out.extend_from_slice(&e.time.to_le_bytes());
        out.extend_from_slice(&e.date.to_le_bytes());
        out.extend_from_slice(&e.crc.to_le_bytes());
        out.extend_from_slice(&(e.comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&e.size.to_le_bytes());
        out.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&e.comp);
    }
    let cd_start = out.len() as u32;
    for (e, off) in entries.iter().zip(&offsets) {
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&e.flags.to_le_bytes());
        out.extend_from_slice(&e.method.to_le_bytes());
        out.extend_from_slice(&e.time.to_le_bytes());
        out.extend_from_slice(&e.date.to_le_bytes());
        out.extend_from_slice(&e.crc.to_le_bytes());
        out.extend_from_slice(&(e.comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&e.size.to_le_bytes());
        out.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&[0u8; 8]); // extra len, comment len, disk, internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&off.to_le_bytes());
        out.extend_from_slice(e.name.as_bytes());
    }
    let cd_len = out.len() as u32 - cd_start;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_stored_and_deflated_entries() {
        let a = new_entry("a.txt", b"hello hello hello hello");
        let mut b = new_entry("b/c.txt", b"raw");
        b.method = 0;
        b.comp = b"raw".to_vec();
        let zip = write_zip(&[a, b]);
        let back = read_zip(&zip).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(inflate(&back[0], 1000).unwrap(), b"hello hello hello hello");
        assert_eq!(inflate(&back[1], 1000).unwrap(), b"raw");
        assert_eq!(back[0].crc, crc32(b"hello hello hello hello"));
    }

    #[test]
    fn rejects_garbage_and_oversized_inflate() {
        assert!(read_zip(b"not a zip at all, just text").is_err());
        let e = new_entry("big.txt", &vec![b'a'; 5000]);
        assert!(inflate(&e, 100).is_err());
    }

    #[test]
    fn crc32_matches_known_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
