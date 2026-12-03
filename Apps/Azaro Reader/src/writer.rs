//! Incremental save: the original bytes stay untouched and the new annotations,
//! their appearance streams and the updated page dictionaries are appended, with a
//! new cross reference section (table or stream, matching the file) pointing back
//! to the old one through /Prev.

use crate::annot::Annot;
use crate::document::Document;
use crate::object::{Dict, Obj};
use std::collections::BTreeMap;
use std::fmt::Write;

fn ser(o: &Obj, out: &mut String) {
    match o {
        Obj::Null | Obj::Op(_) | Obj::Stream(_) => out.push_str("null"),
        Obj::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Obj::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Obj::Real(r) => {
            let s = format!("{r:.5}");
            out.push_str(s.trim_end_matches('0').trim_end_matches('.'));
        }
        Obj::Str(s) => {
            out.push('<');
            for b in s {
                let _ = write!(out, "{b:02X}");
            }
            out.push('>');
        }
        Obj::Name(n) => {
            out.push('/');
            for b in n.bytes() {
                if b > 32 && b < 127 && !b"()<>[]{}/%#".contains(&b) {
                    out.push(b as char);
                } else {
                    let _ = write!(out, "#{b:02X}");
                }
            }
        }
        Obj::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                ser(x, out);
            }
            out.push(']');
        }
        Obj::Dict(d) => ser_dict(d, out),
        Obj::Ref(n, g) => {
            let _ = write!(out, "{n} {g} R");
        }
    }
}

fn ser_dict(d: &Dict, out: &mut String) {
    out.push_str("<<");
    let mut keys: Vec<&String> = d.keys().collect();
    keys.sort();
    for k in keys {
        out.push(' ');
        ser(&Obj::Name(k.clone()), out);
        out.push(' ');
        ser(&d[k], out);
    }
    out.push_str(" >>");
}

fn last_startxref(bytes: &[u8]) -> Option<usize> {
    let tail = &bytes[bytes.len().saturating_sub(2048)..];
    let p = tail.windows(9).rposition(|w| w == b"startxref")?;
    let num: String = tail[p + 9..].iter().skip_while(|b| b.is_ascii_whitespace()).take_while(|b| b.is_ascii_digit()).map(|&b| b as char).collect();
    num.parse().ok()
}

/// Writes `src` plus `annots` to `dst` (which may be `src` itself).
pub fn save(doc: &Document, src: &str, dst: &str, annots: &[Annot]) -> Result<(), String> {
    if doc.is_encrypted() {
        return Err("saving password protected PDFs is not supported yet".into());
    }
    if doc.recovered {
        return Err("this file is damaged, so edits cannot be appended to it safely".into());
    }
    let mut out = std::fs::read(src).map_err(|e| e.to_string())?;
    let prev = last_startxref(&out).ok_or("no startxref in the file")?;
    let xref_stream = !out.get(prev..).is_some_and(|s| s.iter().skip_while(|b| b.is_ascii_whitespace()).take(4).eq(b"xref".iter()));
    let mut next = doc.trailer.get("Size").and_then(|o| o.as_i64()).ok_or("no /Size in the trailer")? as u32;
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let mut offsets: BTreeMap<u32, (u16, usize)> = BTreeMap::new();

    let mut by_page: BTreeMap<usize, Vec<&Annot>> = BTreeMap::new();
    for a in annots {
        by_page.entry(a.page).or_default().push(a);
    }
    for (pi, list) in by_page {
        let page = doc.page(pi).ok_or("page not found")?;
        let pref = page.obj.ok_or("page has no object number")?;
        let mut refs = match doc.dict_get(&page.dict, "Annots") {
            Obj::Array(a) => a,
            _ => vec![],
        };
        for a in list {
            let content = a.content();
            let (ap, an) = (next, next + 1);
            next += 2;
            let mut s = String::new();
            ser_dict(&a.resources(), &mut s);
            let [x0, y0, x1, y1] = a.rect;
            offsets.insert(ap, (0, out.len()));
            out.extend_from_slice(
                format!("{ap} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [{x0:.2} {y0:.2} {x1:.2} {y1:.2}] /Resources {s} /Length {} >>\nstream\n{content}\nendstream\nendobj\n", content.len() + 1).as_bytes(),
            );
            offsets.insert(an, (0, out.len()));
            out.extend_from_slice(format!("{an} 0 obj\n{}\nendobj\n", a.pdf_dict(pref, ap)).as_bytes());
            refs.push(Obj::Ref(an, 0));
        }
        let mut dict = page.dict.clone();
        dict.insert("Annots".into(), Obj::Array(refs));
        let mut s = String::new();
        ser_dict(&dict, &mut s);
        offsets.insert(pref.0, (pref.1, out.len()));
        out.extend_from_slice(format!("{} {} obj\n{s}\nendobj\n", pref.0, pref.1).as_bytes());
    }

    let mut trailer = format!("/Prev {prev} /Root ");
    ser(doc.trailer.get("Root").ok_or("no /Root")?, &mut trailer);
    for k in ["Info", "ID"] {
        if let Some(v) = doc.trailer.get(k) {
            trailer += &format!(" /{k} ");
            ser(v, &mut trailer);
        }
    }
    // consecutive object numbers share one subsection
    let runs = |nums: &[u32]| {
        let mut r: Vec<(u32, u32)> = Vec::new();
        for &n in nums {
            match r.last_mut() {
                Some((s, c)) if *s + *c == n => *c += 1,
                _ => r.push((n, 1)),
            }
        }
        r
    };
    let xref_at = out.len();
    if xref_stream {
        let me = next;
        next += 1;
        offsets.insert(me, (0, xref_at));
        let nums: Vec<u32> = offsets.keys().copied().collect();
        let mut data = Vec::new();
        for (_, (g, off)) in &offsets {
            data.push(1u8);
            data.extend_from_slice(&(*off as u32).to_be_bytes());
            data.extend_from_slice(&g.to_be_bytes());
        }
        let index: Vec<String> = runs(&nums).iter().map(|(s, c)| format!("{s} {c}")).collect();
        out.extend_from_slice(format!("{me} 0 obj\n<< /Type /XRef /Size {next} /W [1 4 2] /Index [{}] {trailer} /Length {} >>\nstream\n", index.join(" "), data.len()).as_bytes());
        out.extend_from_slice(&data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
    } else {
        let nums: Vec<u32> = offsets.keys().copied().collect();
        // the free head entry for object 0 is optional in an update, but some readers expect it
        let mut s = String::from("xref\n0 1\n0000000000 65535 f\r\n");
        for (start, count) in runs(&nums) {
            s += &format!("{start} {count}\n");
            for n in start..start + count {
                let (g, off) = offsets[&n];
                s += &format!("{off:010} {g:05} n\r\n");
            }
        }
        s += &format!("trailer\n<< /Size {next} {trailer} >>\n");
        out.extend_from_slice(s.as_bytes());
    }
    out.extend_from_slice(format!("startxref\n{xref_at}\n%%EOF\n").as_bytes());
    // write next to the target and rename, so a failed write never leaves a half file
    let tmp = format!("{dst}.azaro-tmp");
    std::fs::write(&tmp, &out).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dst).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annot::{Annot, Kind};

    fn base_pdf(name: &str) -> std::path::PathBuf {
        let content = "BT ET";
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = vec![];
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".to_string(),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), content),
        ];
        for (i, b) in bodies.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, b).as_bytes());
        }
        let x = out.len();
        out.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for o in &offs {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", x).as_bytes());
        let p = std::env::temp_dir().join(format!("azaro_w_{name}_{}.pdf", std::process::id()));
        std::fs::write(&p, out).unwrap();
        p
    }

    /// Page dictionary inside an object stream, xref stream: the update must use an xref stream too.
    #[test]
    fn xref_stream_file_gets_xref_stream_update() {
        let mut out = b"%PDF-1.5\n".to_vec();
        let bodies = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>"];
        let (mut head, mut body) = (String::new(), String::new());
        for (i, b) in bodies.iter().enumerate() {
            head += &format!("{} {} ", i + 1, body.len());
            body += b;
            body += " ";
        }
        let o4 = out.len();
        let stm = format!("{head}{body}");
        out.extend_from_slice(format!("4 0 obj\n<< /Type /ObjStm /N 3 /First {} /Length {} >>\nstream\n{stm}\nendstream\nendobj\n", head.len(), stm.len()).as_bytes());
        let o5 = out.len();
        let mut rows = vec![0u8, 0, 0, 255];
        for (t, a, b) in [(2u8, 4u16, 0u8), (2, 4, 1), (2, 4, 2), (1, o4 as u16, 0), (1, o5 as u16, 0)] {
            rows.push(t);
            rows.extend_from_slice(&a.to_be_bytes());
            rows.push(b);
        }
        out.extend_from_slice(format!("5 0 obj\n<< /Type /XRef /Size 6 /W [1 2 1] /Root 1 0 R /Length {} >>\nstream\n", rows.len()).as_bytes());
        out.extend_from_slice(&rows);
        out.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{o5}\n%%EOF\n").as_bytes());
        let p = std::env::temp_dir().join(format!("azaro_ws_{}.pdf", std::process::id()));
        std::fs::write(&p, out).unwrap();
        let path = p.to_str().unwrap();
        let d = Document::open(path).unwrap();
        let a = Annot::shape(&d.page(0).unwrap(), Kind::Square, (10.0, 10.0), (50.0, 50.0));
        save(&d, path, path, &[a]).unwrap();
        drop(d);
        let bytes = std::fs::read(&p).unwrap();
        assert!(String::from_utf8_lossy(&bytes[bytes.len() - 400..]).contains("/Type /XRef"));
        let d = Document::open(path).unwrap();
        assert!(!d.recovered);
        let page = d.page(0).unwrap();
        assert_eq!(d.dict_get(&page.dict, "Annots").as_array().map(|a| a.len()), Some(1));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn saved_text_box_survives_reopen_and_draws() {
        let p = base_pdf("text");
        let path = p.to_str().unwrap();
        let d = Document::open(path).unwrap();
        let a = Annot::free_text(&d.page(0).unwrap(), (10.0, 10.0), 20.0, "HHH (ok)\\\nHH");
        assert!(a.rect[2] - a.rect[0] > 50.0);
        save(&d, path, path, &[a]).unwrap();
        drop(d);
        let d = Document::open(path).unwrap();
        assert!(!d.recovered);
        let page = d.page(0).unwrap();
        let first = d.resolve(&d.dict_get(&page.dict, "Annots").as_array().unwrap()[0]);
        let dict = first.as_dict().unwrap();
        assert_eq!(d.dict_get(dict, "Subtype").as_name(), Some("FreeText"));
        assert!(!dict.contains_key("C"), "a /C would paint a box behind the text");
        let pm = crate::render::render_page(&d, &page, 1.0).unwrap();
        let dark = |y0: u32, y1: u32| (y0..y1).any(|y| (10..90).any(|x| pm.pixel(x, y).unwrap().red() < 100));
        assert!(dark(12, 32) && dark(36, 56), "both lines are drawn");
        assert!(!dark(70, 100), "and nothing far below them");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn saved_highlight_survives_reopen_and_draws() {
        let p = base_pdf("highlight");
        let path = p.to_str().unwrap();
        let original = std::fs::read(&p).unwrap();
        let d = Document::open(path).unwrap();
        let page = d.page(0).unwrap();
        let a = Annot::markup(&page, Kind::Highlight, &[[10.0, 10.0, 60.0, 30.0]]);
        save(&d, path, path, &[a]).unwrap();
        drop(d);
        let after = std::fs::read(&p).unwrap();
        assert!(after.starts_with(&original), "original bytes must stay untouched");
        let d = Document::open(path).unwrap();
        assert!(!d.recovered);
        let page = d.page(0).unwrap();
        let annots = d.dict_get(&page.dict, "Annots");
        let first = d.resolve(&annots.as_array().unwrap()[0]);
        assert_eq!(d.dict_get(first.as_dict().unwrap(), "Subtype").as_name(), Some("Highlight"));
        let pm = crate::render::render_page(&d, &page, 1.0).unwrap();
        let px = pm.pixel(30, 20).unwrap();
        assert!(px.blue() < 50 && px.red() > 200, "highlight should tint the page yellow");
        let _ = std::fs::remove_file(&p);
    }
}
