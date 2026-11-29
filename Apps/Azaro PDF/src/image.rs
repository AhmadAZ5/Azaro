//! Image XObjects and inline images to RGBA pixmaps: Flate (and the other
//! stream filters) or DCT data, Gray, RGB, CMYK, Indexed, 1 to 16 bits,
//! stencil masks, SMask and explicit Mask alpha.

use crate::document::Document;
use crate::filter::Decoded;
use crate::object::{Dict, Obj, Stream};
use tiny_skia::{Pixmap, PremultipliedColorU8};

enum Cs {
    Gray,
    Rgb,
    Cmyk,
    /// Separation or DeviceN without a usable tint transform: tint 1 is full ink (black)
    Ink,
    Indexed(Box<Cs>, Vec<u8>),
}

impl Cs {
    fn n(&self) -> usize {
        match self {
            Cs::Rgb => 3,
            Cs::Cmyk => 4,
            _ => 1,
        }
    }
}

fn space(doc: &Document, o: &Obj, res: &Dict) -> Cs {
    match doc.resolve(o) {
        Obj::Name(n) => match n.as_str() {
            "DeviceGray" | "G" | "CalGray" => Cs::Gray,
            "DeviceRGB" | "RGB" | "CalRGB" => Cs::Rgb,
            "DeviceCMYK" | "CMYK" => Cs::Cmyk,
            // a named resource (inline images use these)
            other => match doc.dict_get(res, "ColorSpace").as_dict().and_then(|d| d.get(other)) {
                Some(o) if !matches!(doc.resolve(o), Obj::Name(_)) => space(doc, o, res),
                _ => Cs::Gray,
            },
        },
        Obj::Array(a) => match a.first().and_then(|x| x.as_name()).unwrap_or("") {
            "ICCBased" => match a.get(1).map(|x| doc.resolve(x)) {
                Some(Obj::Stream(s)) => match doc.dict_get(&s.dict, "N").as_i64() {
                    Some(1) => Cs::Gray,
                    Some(4) => Cs::Cmyk,
                    _ => Cs::Rgb,
                },
                _ => Cs::Rgb,
            },
            "CalRGB" | "Lab" => Cs::Rgb,
            "CalGray" => Cs::Gray,
            "Indexed" | "I" => {
                let base = a.get(1).map(|b| space(doc, b, res)).unwrap_or(Cs::Rgb);
                let lut = match a.get(3).map(|x| doc.resolve(x)) {
                    Some(Obj::Str(s)) => s,
                    Some(Obj::Stream(s)) => doc.decode(&s).data,
                    _ => vec![],
                };
                Cs::Indexed(Box::new(base), lut)
            }
            "DeviceN" if a.get(1).map(|x| doc.resolve(x)).and_then(|x| x.as_array().map(|v| v.len())) == Some(4) => Cs::Cmyk,
            "Separation" | "DeviceN" => Cs::Ink,
            _ => Cs::Gray,
        },
        _ => Cs::Gray,
    }
}

/// Unpacked samples of one image, before colour conversion.
struct Raw {
    w: usize,
    h: usize,
    n: usize,
    bpc: usize,
    data: Vec<u8>,
}

impl Raw {
    fn row_bytes(&self) -> usize {
        (self.w * self.n * self.bpc).div_ceil(8)
    }
    fn max(&self) -> u32 {
        if self.bpc >= 8 { 255 } else { (1 << self.bpc) - 1 }
    }
    /// Sample `k` of row `y`; 16 bit samples are cut to their high byte.
    fn get(&self, y: usize, k: usize) -> u32 {
        let base = y * self.row_bytes();
        match self.bpc {
            8 => *self.data.get(base + k).unwrap_or(&0) as u32,
            16 => *self.data.get(base + 2 * k).unwrap_or(&0) as u32,
            b => {
                let bit = k * b;
                let byte = *self.data.get(base + bit / 8).unwrap_or(&0) as u32;
                (byte >> (8 - b - bit % 8)) & self.max()
            }
        }
    }
}

fn is_dct(d: &Decoded) -> bool {
    matches!(d.stopped_at.as_deref(), Some("DCTDecode" | "DCT"))
}

/// Samples plus the colour space they are in. A JPEG decides its own component count.
fn unpack(doc: &Document, dict: &Dict, dec: Decoded, res: &Dict) -> Option<(Raw, Cs)> {
    let int = |k: &str| doc.dict_get(dict, k).as_i64().unwrap_or(0).max(0) as usize;
    let mask = matches!(doc.dict_get(dict, "ImageMask"), Obj::Bool(true));
    if is_dct(&dec) {
        let mut j = jpeg_decoder::Decoder::new(&dec.data[..]);
        let data = j.decode().ok()?;
        let info = j.info()?;
        let (n, bpc, cs) = match info.pixel_format {
            jpeg_decoder::PixelFormat::L8 => (1, 8, Cs::Gray),
            jpeg_decoder::PixelFormat::L16 => (1, 16, Cs::Gray),
            jpeg_decoder::PixelFormat::RGB24 => (3, 8, Cs::Rgb),
            // jpeg-decoder already undoes the Adobe inversion, so this is plain CMYK
            jpeg_decoder::PixelFormat::CMYK32 => (4, 8, Cs::Cmyk),
        };
        return Some((Raw { w: info.width as usize, h: info.height as usize, n, bpc, data }, cs));
    }
    if dec.stopped_at.is_some() {
        return None; // JPX, CCITT and JBIG2 are not decoded yet
    }
    let (w, h) = (int("Width"), int("Height"));
    let bpc = if mask { 1 } else { doc.dict_get(dict, "BitsPerComponent").as_i64().unwrap_or(8) as usize };
    if w == 0 || h == 0 || !matches!(bpc, 1 | 2 | 4 | 8 | 16) {
        return None;
    }
    let cs = if mask { Cs::Gray } else { space(doc, dict.get("ColorSpace").unwrap_or(&Obj::Name("DeviceGray".into())), res) };
    Some((Raw { w, h, n: cs.n(), bpc, data: dec.data }, cs))
}

/// Normalised 0..1 component values after the /Decode array.
fn decode_ranges(doc: &Document, dict: &Dict, n: usize) -> Vec<(f32, f32)> {
    let d: Vec<f32> = doc.dict_get(dict, "Decode").as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|v| v as f32).collect()).unwrap_or_default();
    (0..n).map(|i| if d.len() >= 2 * (i + 1) { (d[2 * i], d[2 * i + 1]) } else { (0.0, 1.0) }).collect()
}

/// One 0..255 alpha plane for an SMask or explicit Mask stream, scaled to `w` x `h`.
fn alpha_plane(doc: &Document, s: &Stream, res: &Dict, w: usize, h: usize, stencil: bool) -> Option<Vec<u8>> {
    let (raw, _) = unpack(doc, &s.dict, doc.decode(s), res)?;
    let dr = decode_ranges(doc, &s.dict, 1)[0];
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let sy = y * raw.h / h;
        for x in 0..w {
            let v = raw.get(sy, (x * raw.w / w) * raw.n) as f32 / raw.max() as f32;
            let v = dr.0 + v * (dr.1 - dr.0);
            // explicit masks follow stencil rules: sample 0 is painted
            let a = if stencil { if v < 0.5 { 1.0 } else { 0.0 } } else { v };
            out[y * w + x] = (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
    Some(out)
}

fn premul(r: u8, g: u8, b: u8, a: u8) -> PremultipliedColorU8 {
    let m = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
    PremultipliedColorU8::from_rgba(m(r), m(g), m(b), a).unwrap()
}

/// Builds the image as a pixmap no larger than about `dev_w` x `dev_h`, its size on
/// the device, so a big scan shown small never sits in memory at full resolution.
/// shortcut: the JPEG and the Flate data are still decoded whole before scaling, upgrade to row by row decoding in the band step of phase 3.
pub fn to_pixmap(doc: &Document, dict: &Dict, dec: Decoded, res: &Dict, fill: [f32; 3], dev_w: f64, dev_h: f64) -> Option<Pixmap> {
    let stencil = matches!(doc.dict_get(dict, "ImageMask"), Obj::Bool(true));
    let (raw, cs) = unpack(doc, dict, dec, res)?;
    if raw.w.saturating_mul(raw.h) > 400_000_000 {
        return None;
    }
    let step = |src: usize, dev: f64| ((src as f64 / dev.max(1.0)).floor() as usize).max(1);
    let (ow, oh) = (raw.w.div_ceil(step(raw.w, dev_w)), raw.h.div_ceil(step(raw.h, dev_h)));
    let mut pm = Pixmap::new(ow as u32, oh as u32)?;
    let alpha = match doc.dict_get(dict, "SMask") {
        Obj::Stream(s) => alpha_plane(doc, &s, res, ow, oh, false),
        _ => match doc.dict_get(dict, "Mask") {
            Obj::Stream(s) => alpha_plane(doc, &s, res, ow, oh, true),
            _ => None,
        },
    };
    let dr = decode_ranges(doc, dict, raw.n);
    let maxv = raw.max() as f32;
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let fill = [q(fill[0]), q(fill[1]), q(fill[2])];
    let px = pm.pixels_mut();
    let mut c = [0f32; 4];
    for y in 0..oh {
        let sy = y * raw.h / oh;
        for x in 0..ow {
            let sx = x * raw.w / ow;
            let a = alpha.as_ref().map(|p| p[y * ow + x]).unwrap_or(255);
            px[y * ow + x] = if stencil {
                let v = dr[0].0 + raw.get(sy, sx) as f32 / maxv * (dr[0].1 - dr[0].0);
                if v < 0.5 { premul(fill[0], fill[1], fill[2], a) } else { PremultipliedColorU8::TRANSPARENT }
            } else if let Cs::Indexed(base, lut) = &cs {
                let bn = base.n();
                let i = raw.get(sy, sx) as usize * bn;
                for (k, ck) in c.iter_mut().enumerate().take(bn) {
                    *ck = *lut.get(i + k).unwrap_or(&0) as f32 / 255.0;
                }
                let [r, g, b] = to_rgb(base, &c);
                premul(q(r), q(g), q(b), a)
            } else {
                for (k, ck) in c.iter_mut().enumerate().take(raw.n) {
                    let v = raw.get(sy, sx * raw.n + k) as f32 / maxv;
                    *ck = dr[k].0 + v * (dr[k].1 - dr[k].0);
                }
                let [r, g, b] = to_rgb(&cs, &c);
                premul(q(r), q(g), q(b), a)
            };
        }
    }
    Some(pm)
}

fn to_rgb(cs: &Cs, c: &[f32; 4]) -> [f32; 3] {
    match cs {
        Cs::Rgb => [c[0], c[1], c[2]],
        Cs::Cmyk => [(1.0 - c[0]) * (1.0 - c[3]), (1.0 - c[1]) * (1.0 - c[3]), (1.0 - c[2]) * (1.0 - c[3])],
        Cs::Ink => [1.0 - c[0]; 3],
        _ => [c[0]; 3],
    }
}
