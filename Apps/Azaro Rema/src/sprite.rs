// Full-resolution layered sprite compositor for Azaro Rema.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use tiny_skia::{Color, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

use crate::mood::{BlinkState, FaceMood, FramePose, OverlayKind};

pub const SPRITE_W: u32 = 534;
pub const SPRITE_H: u32 = 690;

const LAYER_FILES: [&str; 18] = [
    "back_hair.png",
    "back_hair_ponytail.png",
    "body_clothed.png",
    "body_bare.png",
    "outfit_og.png",
    "outfit_worn.png",
    "head.png",
    "eyes_open.png",
    "eyes_half.png",
    "eyes_blink.png",
    "brows_neutral.png",
    "brows_soft.png",
    "mouth_neutral.png",
    "mouth_happy.png",
    "mouth_talk.png",
    "front_hair.png",
    "front_hair_b.png",
    "hat.png",
];

pub const WARDROBE_ROWS: [&str; 5] = ["Body", "Hair Style", "Hair Color", "Outfit", "Hat"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BodyKind {
    #[default]
    Clothed,
    Bare,
}

impl BodyKind {
    fn from_str(s: &str) -> Self {
        match s {
            "bare" => Self::Bare,
            _ => Self::Clothed,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clothed => "clothed",
            Self::Bare => "bare",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Clothed => "Clothed",
            Self::Bare => "Bare",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HairStyle {
    #[default]
    Long,
    Ponytail,
    SideSwept,
}

impl HairStyle {
    fn from_str(s: &str) -> Self {
        match s {
            "ponytail" => Self::Ponytail,
            "sideswept" => Self::SideSwept,
            _ => Self::Long,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Long => "long",
            Self::Ponytail => "ponytail",
            Self::SideSwept => "sideswept",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Long => "Long",
            Self::Ponytail => "Ponytail",
            Self::SideSwept => "SideSwept",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HairColor {
    #[default]
    Copper,
    Auburn,
    Chestnut,
    Blonde,
    Raven,
}

impl HairColor {
    fn from_str(s: &str) -> Self {
        match s {
            "auburn" => Self::Auburn,
            "chestnut" => Self::Chestnut,
            "blonde" => Self::Blonde,
            "raven" => Self::Raven,
            _ => Self::Copper,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Copper => "copper",
            Self::Auburn => "auburn",
            Self::Chestnut => "chestnut",
            Self::Blonde => "blonde",
            Self::Raven => "raven",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Copper => "Copper",
            Self::Auburn => "Auburn",
            Self::Chestnut => "Chestnut",
            Self::Blonde => "Blonde",
            Self::Raven => "Raven",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OutfitKind {
    #[default]
    Blouse,
    Vest,
    Turtleneck,
}

impl OutfitKind {
    fn from_str(s: &str) -> Self {
        match s {
            "vest" => Self::Vest,
            "turtleneck" => Self::Turtleneck,
            _ => Self::Blouse,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blouse => "blouse",
            Self::Vest => "vest",
            Self::Turtleneck => "turtleneck",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Blouse => "Blouse",
            Self::Vest => "Vest",
            Self::Turtleneck => "Turtleneck",
        }
    }
}

fn cycle_slice<T: Copy + PartialEq>(all: &[T], current: T, delta: i32) -> T {
    let idx = all.iter().position(|&x| x == current).unwrap_or(0) as i32;
    let next = (idx + delta).rem_euclid(all.len() as i32) as usize;
    all[next]
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WardrobeLook {
    pub body: BodyKind,
    pub hair_style: HairStyle,
    pub hair_color: HairColor,
    pub outfit: OutfitKind,
    pub hat: bool,
}

impl WardrobeLook {
    pub fn load(main_dir: Option<&Path>) -> Self {
        let Some(dir) = main_dir else { return Self::default() };
        let Ok(raw) = fs::read_to_string(dir.join("desk.json")) else { return Self::default() };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else { return Self::default() };
        let outfit = &v["outfit"];
        Self {
            body: BodyKind::from_str(outfit["body"].as_str().unwrap_or("")),
            hair_style: HairStyle::from_str(outfit["hair_style"].as_str().unwrap_or("")),
            hair_color: HairColor::from_str(outfit["hair_color"].as_str().unwrap_or("")),
            outfit: OutfitKind::from_str(outfit["outfit"].as_str().unwrap_or("")),
            hat: outfit["coat"].as_str() == Some("trench"),
        }
    }

    /// Updates only the wardrobe fields Rema controls inside desk.json, leaving everything else intact.
    pub fn save_to_desk(&self, main_dir: &Path) -> Result<(), String> {
        let path = main_dir.join("desk.json");
        let mut root = if path.exists() {
            let raw = fs::read_to_string(&path).map_err(|e| format!("Cannot read desk.json: {e}"))?;
            let v: serde_json::Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid desk.json: {e}"))?;
            if !v.is_object() {
                return Err("desk.json root is not an object".into());
            }
            v
        } else {
            serde_json::json!({})
        };
        if !root["outfit"].is_object() {
            root["outfit"] = serde_json::json!({});
        }
        if let Some(o) = root["outfit"].as_object_mut() {
            o.insert("body".into(), serde_json::json!(self.body.as_str()));
            o.insert("hair_style".into(), serde_json::json!(self.hair_style.as_str()));
            o.insert("hair_color".into(), serde_json::json!(self.hair_color.as_str()));
            o.insert("outfit".into(), serde_json::json!(self.outfit.as_str()));
            if self.hat {
                o.insert("coat".into(), serde_json::json!("trench"));
            } else if o.get("coat").and_then(|c| c.as_str()) == Some("trench") || !o.contains_key("coat") {
                o.insert("coat".into(), serde_json::json!("none"));
            }
        }
        fs::create_dir_all(main_dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
        let tmp = main_dir.join("desk.json.tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    pub fn cycle(&mut self, row: usize, delta: i32) {
        match row {
            0 => self.body = cycle_slice(&[BodyKind::Clothed, BodyKind::Bare], self.body, delta),
            1 => self.hair_style = cycle_slice(&[HairStyle::Long, HairStyle::Ponytail, HairStyle::SideSwept], self.hair_style, delta),
            2 => self.hair_color = cycle_slice(&[HairColor::Copper, HairColor::Auburn, HairColor::Chestnut, HairColor::Blonde, HairColor::Raven], self.hair_color, delta),
            3 => self.outfit = cycle_slice(&[OutfitKind::Blouse, OutfitKind::Vest, OutfitKind::Turtleneck], self.outfit, delta),
            4 => self.hat = !self.hat,
            _ => {}
        }
    }

    pub fn row_label(&self, row: usize) -> &'static str {
        match row {
            0 => self.body.label(),
            1 => self.hair_style.label(),
            2 => self.hair_color.label(),
            3 => self.outfit.label(),
            4 => if self.hat { "On" } else { "Off" },
            _ => "",
        }
    }
}

pub struct SpriteAssets {
    layers: HashMap<String, Pixmap>,
    cached_key: Option<(FaceMood, BlinkState, bool, WardrobeLook)>,
    cached_composite: Option<Pixmap>,
}

fn find_art_dirs(main_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.join("art").join("variants").join("a"));
        dirs.push(dir.join("..").join("art").join("variants").join("a"));
        dirs.push(dir.join("..").join("..").join("art").join("variants").join("a"));
        dirs.push(dir.join("art"));
        dirs.push(dir.join("..").join("art"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("art").join("variants").join("a"));
        dirs.push(cwd.join("..").join("Azaro Rema").join("art").join("variants").join("a"));
        dirs.push(cwd.join("art"));
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("art").join("variants").join("a"));
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("art"));
    if let Some(m) = main_dir {
        dirs.push(m.join("maeve"));
    }
    dirs
}

fn decode_premul_png(path: &Path) -> Option<Pixmap> {
    let file = File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::EXPAND);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let mut pm = Pixmap::new(info.width, info.height)?;
    let dst = pm.data_mut();
    match info.color_type {
        png::ColorType::Rgba => {
            for (d, s) in dst.chunks_exact_mut(4).zip(bytes.chunks_exact(4)) {
                let a = s[3] as u16;
                d[0] = ((s[0] as u16 * a + 127) / 255) as u8;
                d[1] = ((s[1] as u16 * a + 127) / 255) as u8;
                d[2] = ((s[2] as u16 * a + 127) / 255) as u8;
                d[3] = s[3];
            }
        }
        png::ColorType::Rgb => {
            for (d, s) in dst.chunks_exact_mut(4).zip(bytes.chunks_exact(3)) {
                d[0] = s[0];
                d[1] = s[1];
                d[2] = s[2];
                d[3] = 255;
            }
        }
        _ => return None,
    }
    Some(pm)
}

impl SpriteAssets {
    pub fn load(main_dir: Option<&Path>) -> Self {
        let mut layers = HashMap::new();
        for dir in find_art_dirs(main_dir) {
            if !dir.is_dir() {
                continue;
            }
            for name in LAYER_FILES {
                if layers.contains_key(name) {
                    continue;
                }
                let p = dir.join(name);
                if p.is_file()
                    && let Some(pm) = decode_premul_png(&p)
                {
                    layers.insert(name.to_string(), pm);
                }
            }
        }
        Self { layers, cached_key: None, cached_composite: None }
    }

    pub fn layer_names(pose: &FramePose, look: &WardrobeLook) -> Vec<&'static str> {
        let back = if look.hair_style == HairStyle::Ponytail { "back_hair_ponytail.png" } else { "back_hair.png" };
        let outfit = if look.outfit == OutfitKind::Vest { "outfit_worn.png" } else { "outfit_og.png" };
        let eyes = match pose.mood {
            FaceMood::Giggle => "eyes_blink.png",
            FaceMood::Sleepy | FaceMood::Worried => match pose.blink {
                BlinkState::Closed => "eyes_blink.png",
                _ => "eyes_half.png",
            },
            _ => match pose.blink {
                BlinkState::Closed => "eyes_blink.png",
                BlinkState::Half => "eyes_half.png",
                BlinkState::Open => "eyes_open.png",
            },
        };
        let brows = match pose.mood {
            FaceMood::Happy | FaceMood::Talking | FaceMood::Sleepy | FaceMood::Giggle => "brows_soft.png",
            FaceMood::Calm | FaceMood::Worried => "brows_neutral.png",
        };
        let mouth = match pose.mood {
            FaceMood::Talking => if pose.mouth_open { "mouth_talk.png" } else { "mouth_happy.png" },
            FaceMood::Happy | FaceMood::Giggle => "mouth_happy.png",
            FaceMood::Calm | FaceMood::Sleepy | FaceMood::Worried => "mouth_neutral.png",
        };
        let front = if look.hair_style == HairStyle::SideSwept { "front_hair_b.png" } else { "front_hair.png" };
        let mut stack = vec![back];
        if look.body == BodyKind::Bare {
            stack.push("body_bare.png");
        } else {
            stack.push("body_clothed.png");
            stack.push(outfit);
        }
        stack.extend(["head.png", eyes, brows, mouth, front]);
        if look.hat {
            stack.push("hat.png");
        }
        stack
    }

    fn effective_look(&self, look: &WardrobeLook) -> WardrobeLook {
        if look.body == BodyKind::Bare && !self.layers.contains_key("body_bare.png") {
            // Keep her dressed with the outfit on when the optional bare art is absent.
            WardrobeLook { body: BodyKind::Clothed, ..look.clone() }
        } else {
            look.clone()
        }
    }

    fn composite(&mut self, pose: &FramePose, look: &WardrobeLook) -> Option<&Pixmap> {
        let key = (pose.mood, pose.blink, pose.mouth_open, look.clone());
        if self.cached_key.as_ref() != Some(&key) {
            let mut pm = Pixmap::new(SPRITE_W, SPRITE_H)?;
            let paint = PixmapPaint::default();
            let effective = self.effective_look(look);
            for name in Self::layer_names(pose, &effective) {
                if let Some(layer) = self.layers.get(name) {
                    if is_hair_layer(name) && effective.hair_color != HairColor::Copper {
                        let mut tinted = layer.clone();
                        tint_hair(&mut tinted, effective.hair_color);
                        pm.draw_pixmap(0, 0, tinted.as_ref(), &paint, Transform::identity(), None);
                    } else if name == "outfit_og.png" && effective.outfit == OutfitKind::Turtleneck {
                        let mut tinted = layer.clone();
                        // Turtleneck shares outfit_og art, so tint it distinctly from the white Blouse.
                        tint_multiply(&mut tinted, (154, 142, 184));
                        pm.draw_pixmap(0, 0, tinted.as_ref(), &paint, Transform::identity(), None);
                    } else {
                        pm.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
                    }
                }
            }
            self.cached_composite = Some(pm);
            self.cached_key = Some(key);
        }
        self.cached_composite.as_ref()
    }

    pub fn draw(&mut self, canvas: &mut Pixmap, pose: &FramePose, look: &WardrobeLook, dest_x: f32, dest_y: f32, dest_h: f32, time: f32) {
        if !pose.visible {
            return;
        }
        let base_scale = dest_h / SPRITE_H as f32;
        let dest_w = SPRITE_W as f32 * base_scale;
        let Some(sprite) = self.composite(pose, look) else { return };

        // Pivot at bottom-center so paper-doll sway and squash anchor on the screen edge.
        let pivot_x = dest_x + dest_w * 0.5 + pose.dx;
        let pivot_y = dest_y + dest_h + pose.dy;
        let xform = Transform::from_translate(-(SPRITE_W as f32) * 0.5, -(SPRITE_H as f32))
            .post_scale(base_scale * pose.scale_x, base_scale * pose.scale_y)
            .post_rotate(pose.tilt_rad * 180.0 / PI)
            .post_translate(pivot_x, pivot_y);

        let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
        canvas.draw_pixmap(0, 0, sprite.as_ref(), &paint, xform, None);
        draw_overlay(canvas, pose.overlay, dest_x + pose.dx, dest_y + pose.dy, dest_w, dest_h, time);
    }
}

fn is_hair_layer(name: &str) -> bool {
    matches!(name, "back_hair.png" | "back_hair_ponytail.png" | "front_hair.png" | "front_hair_b.png")
}

/// Recolors premultiplied hair pixels using luminance relative to Copper's 0.28 midtone so outlines and highlights stay crisp.
fn tint_hair(pm: &mut Pixmap, color: HairColor) {
    let target = match color {
        HairColor::Copper => return,
        HairColor::Auburn => (170.0f32, 44.0f32, 34.0f32),
        HairColor::Chestnut => (136.0, 80.0, 52.0),
        HairColor::Blonde => (235.0, 195.0, 92.0),
        HairColor::Raven => (46.0, 50.0, 66.0),
    };
    let hi = (
        target.0 + (255.0 - target.0) * 0.45,
        target.1 + (255.0 - target.1) * 0.45,
        target.2 + (255.0 - target.2) * 0.45,
    );
    tint_premul_pixels(pm, |r, g, b| {
        let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
        let t = (lum / 0.28).clamp(0.0, 2.0);
        if t <= 1.0 {
            (target.0 * t, target.1 * t, target.2 * t)
        } else {
            let k = t - 1.0;
            (target.0 + (hi.0 - target.0) * k, target.1 + (hi.1 - target.1) * k, target.2 + (hi.2 - target.2) * k)
        }
    });
}

fn tint_multiply(pm: &mut Pixmap, rgb: (u8, u8, u8)) {
    let (tr, tg, tb) = (rgb.0 as f32 / 255.0, rgb.1 as f32 / 255.0, rgb.2 as f32 / 255.0);
    tint_premul_pixels(pm, |r, g, b| (r * tr, g * tg, b * tb));
}

fn tint_premul_pixels(pm: &mut Pixmap, f: impl Fn(f32, f32, f32) -> (f32, f32, f32)) {
    for p in pm.data_mut().chunks_exact_mut(4) {
        let a = p[3];
        if a == 0 {
            continue;
        }
        // Unpremultiply before tinting and clamp RGB <= alpha after re-premultiplying so tiny-skia invariants hold.
        let af = a as f32;
        let r = (p[0] as f32 * 255.0 / af).min(255.0);
        let g = (p[1] as f32 * 255.0 / af).min(255.0);
        let b = (p[2] as f32 * 255.0 / af).min(255.0);
        let (nr, ng, nb) = f(r, g, b);
        p[0] = ((nr.clamp(0.0, 255.0) * af / 255.0).round() as u8).min(a);
        p[1] = ((ng.clamp(0.0, 255.0) * af / 255.0).round() as u8).min(a);
        p[2] = ((nb.clamp(0.0, 255.0) * af / 255.0).round() as u8).min(a);
    }
}

fn draw_overlay(canvas: &mut Pixmap, kind: OverlayKind, x: f32, y: f32, w: f32, h: f32, t: f32) {
    match kind {
        OverlayKind::None => {}
        OverlayKind::Sparkles => {
            let spots = [
                (0.18, 0.22, 1.0, Color::from_rgba8(255, 246, 1, 255)),
                (0.84, 0.16, 0.85, Color::from_rgba8(0, 241, 231, 255)),
                (0.12, 0.42, 0.72, Color::from_rgba8(255, 246, 1, 245)),
                (0.88, 0.38, 0.78, Color::from_rgba8(0, 241, 231, 245)),
            ];
            for (i, (rx, ry, s, col)) in spots.iter().enumerate() {
                let pulse = 0.7 + 0.35 * (t * 6.0 + i as f32 * 1.4).sin();
                let rise = ((t * 1.2 + i as f32 * 0.3) % 1.0) * (h * 0.04);
                draw_sparkle(canvas, x + w * rx, y + h * ry - rise, (h * 0.036) * s * pulse, *col);
            }
        }
        OverlayKind::Hearts => {
            for (rx, ry, phase) in [(0.22, 0.20, 0.0), (0.78, 0.17, 0.45), (0.50, 0.08, 0.22)] {
                let p = (t * 0.8 + phase) % 1.0;
                let hx = x + w * rx + (p * PI * 2.0).sin() * (w * 0.025);
                let hy = y + h * ry - p * (h * 0.08);
                draw_heart(canvas, hx, hy, h * 0.028, ((1.0 - p * 0.7) * 255.0) as u8);
            }
        }
        OverlayKind::Zzz => {
            for i in 0..3 {
                let p = (t * 0.45 + i as f32 * 0.33) % 1.0;
                let zx = x + w * 0.72 + p * (w * 0.14);
                let zy = y + h * 0.22 - p * (h * 0.14);
                let sz = (h * 0.032) * (0.7 + 0.4 * p);
                draw_z(canvas, zx, zy, sz, ((1.0 - p * 0.65) * 255.0) as u8);
            }
        }
        OverlayKind::Sweat => {
            let bob = (t * 5.0).sin().abs() * (h * 0.015);
            draw_sweat_drop(canvas, x + w * 0.73, y + h * 0.21 + bob, h * 0.042);
        }
    }
}

fn fill_and_outline(canvas: &mut Pixmap, path: &tiny_skia::Path, fill: Color, outline: Color, stroke_w: f32) {
    let mut p_fill = Paint::default();
    p_fill.set_color(fill);
    p_fill.anti_alias = true;
    canvas.fill_path(path, &p_fill, FillRule::Winding, Transform::identity(), None);

    let mut p_line = Paint::default();
    p_line.set_color(outline);
    p_line.anti_alias = true;
    canvas.stroke_path(path, &p_line, &Stroke { width: stroke_w.max(1.2), ..Stroke::default() }, Transform::identity(), None);
}

fn draw_sparkle(canvas: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let inner = r * 0.28;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - r);
    pb.line_to(cx + inner, cy - inner);
    pb.line_to(cx + r, cy);
    pb.line_to(cx + inner, cy + inner);
    pb.line_to(cx, cy + r);
    pb.line_to(cx - inner, cy + inner);
    pb.line_to(cx - r, cy);
    pb.line_to(cx - inner, cy - inner);
    pb.close();
    if let Some(path) = pb.finish() {
        fill_and_outline(canvas, &path, col, Color::from_rgba8(11, 11, 11, 220), r * 0.14);
    }
}

fn draw_heart(canvas: &mut Pixmap, cx: f32, cy: f32, r: f32, alpha: u8) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy + r * 0.85);
    pb.cubic_to(cx - r * 1.4, cy + r * 0.05, cx - r * 0.9, cy - r * 1.0, cx, cy - r * 0.3);
    pb.cubic_to(cx + r * 0.9, cy - r * 1.0, cx + r * 1.4, cy + r * 0.05, cx, cy + r * 0.85);
    pb.close();
    if let Some(path) = pb.finish() {
        fill_and_outline(canvas, &path, Color::from_rgba8(255, 88, 122, alpha), Color::from_rgba8(18, 12, 16, alpha), r * 0.16);
    }
}

fn draw_z(canvas: &mut Pixmap, x: f32, y: f32, s: f32, alpha: u8) {
    let mut pb = PathBuilder::new();
    pb.move_to(x, y);
    pb.line_to(x + s, y);
    pb.line_to(x, y + s * 1.1);
    pb.line_to(x + s, y + s * 1.1);
    if let Some(path) = pb.finish() {
        let mut bg = Paint::default();
        bg.set_color(Color::from_rgba8(11, 11, 11, alpha));
        bg.anti_alias = true;
        canvas.stroke_path(&path, &bg, &Stroke { width: (s * 0.34).max(2.5), ..Stroke::default() }, Transform::identity(), None);

        let mut fg = Paint::default();
        fg.set_color(Color::from_rgba8(0, 241, 231, alpha));
        fg.anti_alias = true;
        canvas.stroke_path(&path, &fg, &Stroke { width: (s * 0.18).max(1.5), ..Stroke::default() }, Transform::identity(), None);
    }
}

fn draw_sweat_drop(canvas: &mut Pixmap, cx: f32, cy: f32, h: f32) {
    let w = h * 0.56;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - h * 0.5);
    pb.cubic_to(cx + w * 0.85, cy + h * 0.05, cx + w * 0.55, cy + h * 0.5, cx, cy + h * 0.5);
    pb.cubic_to(cx - w * 0.55, cy + h * 0.5, cx - w * 0.85, cy + h * 0.05, cx, cy - h * 0.5);
    pb.close();
    if let Some(path) = pb.finish() {
        fill_and_outline(canvas, &path, Color::from_rgba8(0, 241, 231, 235), Color::from_rgba8(11, 11, 11, 240), h * 0.12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_variant_a_layers_and_selects_mood_faces() {
        let assets = SpriteAssets::load(None);
        assert!(assets.layers.contains_key("head.png") && assets.layers.contains_key("eyes_open.png"), "variant a layers should load");
        let look = WardrobeLook::default();
        let base = FramePose {
            mood: FaceMood::Calm,
            blink: BlinkState::Open,
            mouth_open: false,
            overlay: OverlayKind::None,
            dx: 0.0,
            dy: 0.0,
            tilt_rad: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            visible: true,
        };
        assert!(SpriteAssets::layer_names(&base, &look).contains(&"mouth_neutral.png"));
        assert!(SpriteAssets::layer_names(&FramePose { mood: FaceMood::Happy, ..base }, &look).contains(&"mouth_happy.png"));
        assert!(SpriteAssets::layer_names(&FramePose { mood: FaceMood::Talking, mouth_open: true, ..base }, &look).contains(&"mouth_talk.png"));
        assert!(SpriteAssets::layer_names(&FramePose { mood: FaceMood::Giggle, ..base }, &look).contains(&"eyes_blink.png"));
        assert!(SpriteAssets::layer_names(&FramePose { mood: FaceMood::Sleepy, ..base }, &look).contains(&"eyes_half.png"));
        assert!(SpriteAssets::layer_names(&FramePose { mood: FaceMood::Worried, ..base }, &look).contains(&"brows_neutral.png"));
    }

    #[test]
    fn wardrobe_look_loads_saves_and_tints_without_clobbering() {
        let dir = PathBuf::from(option_env!("CARGO_TARGET_DIR").unwrap_or(r"D:\Dev\cargo-target"))
            .join(format!("azaro_rema_wardrobe_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let seed = serde_json::json!({
            "tasks": [{"text": "keep me", "state": "half", "note": ""}],
            "reminders": [{"when": "2026-12-08", "text": "quiz", "done": false}],
            "rooms": [{"name": "uni", "path": "D:\\Uni", "status": "ok"}],
            "events": [{"date": "2026-12-08", "time": "09:00", "title": "Lab", "source": "ics"}],
            "outfit": {"body": "bare", "glasses": "gold", "coat": "trench", "hair_color": "chestnut", "hair_style": "ponytail", "outfit": "turtleneck"}
        });
        fs::write(dir.join("desk.json"), serde_json::to_string_pretty(&seed).unwrap()).unwrap();

        let mut look = WardrobeLook::load(Some(&dir));
        assert_eq!(look.body, BodyKind::Bare);
        assert_eq!(look.hair_style, HairStyle::Ponytail);
        assert_eq!(look.hair_color, HairColor::Chestnut);
        assert_eq!(look.outfit, OutfitKind::Turtleneck);
        assert!(look.hat);

        look.cycle(2, 1); // Chestnut -> Blonde
        look.cycle(4, 1); // Hat On -> Off
        look.save_to_desk(&dir).unwrap();

        let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join("desk.json")).unwrap()).unwrap();
        assert_eq!(saved["tasks"][0]["text"], "keep me");
        assert_eq!(saved["reminders"][0]["text"], "quiz");
        assert_eq!(saved["rooms"][0]["name"], "uni");
        assert_eq!(saved["events"][0]["title"], "Lab");
        assert_eq!(saved["outfit"]["body"], "bare");
        assert_eq!(saved["outfit"]["glasses"], "gold");
        assert_eq!(saved["outfit"]["hair_color"], "blonde");
        assert_eq!(saved["outfit"]["coat"], "none");

        // Switching Body to Clothed saves "clothed" and keeps Outfit untouched.
        look.cycle(0, 1);
        assert_eq!(look.body, BodyKind::Clothed);
        assert_eq!(look.outfit, OutfitKind::Turtleneck);
        look.save_to_desk(&dir).unwrap();
        assert_eq!(WardrobeLook::load(Some(&dir)).body, BodyKind::Clothed);

        // Corrupt or missing body value defaults safely to Clothed.
        fs::write(dir.join("desk.json"), r#"{"outfit":{"body":"bogus"}}"#).unwrap();
        assert_eq!(WardrobeLook::load(Some(&dir)).body, BodyKind::Clothed);
        fs::write(dir.join("desk.json"), r#"{"outfit":{}}"#).unwrap();
        assert_eq!(WardrobeLook::load(Some(&dir)).body, BodyKind::Clothed);

        // Corrupt desk.json must never be overwritten.
        fs::write(dir.join("desk.json"), "{broken json").unwrap();
        assert!(look.save_to_desk(&dir).is_err());
        assert_eq!(fs::read_to_string(dir.join("desk.json")).unwrap(), "{broken json");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bare_skips_outfit_layer_and_falls_back_to_clothed_when_bare_art_is_missing() {
        let base = FramePose {
            mood: FaceMood::Calm, blink: BlinkState::Open, mouth_open: false,
            overlay: OverlayKind::None, dx: 0.0, dy: 0.0, tilt_rad: 0.0, scale_x: 1.0, scale_y: 1.0, visible: true,
        };
        let mut bare_look = WardrobeLook { body: BodyKind::Bare, outfit: OutfitKind::Vest, ..WardrobeLook::default() };
        let bare_layers = SpriteAssets::layer_names(&base, &bare_look);
        assert!(bare_layers.contains(&"body_bare.png"));
        assert!(!bare_layers.contains(&"body_clothed.png"));
        assert!(!bare_layers.contains(&"outfit_worn.png"));

        bare_look.cycle(0, 1);
        assert_eq!(bare_look.body, BodyKind::Clothed);
        assert_eq!(bare_look.outfit, OutfitKind::Vest);

        let solid = |r, g, b| {
            let mut pm = Pixmap::new(SPRITE_W, SPRITE_H).unwrap();
            pm.fill(Color::from_rgba8(r, g, b, 255));
            pm
        };
        let mut layers = HashMap::new();
        layers.insert("body_clothed.png".into(), solid(10, 20, 30));
        layers.insert("outfit_og.png".into(), solid(40, 50, 60));

        let mut without_bare = SpriteAssets { layers: layers.clone(), cached_key: None, cached_composite: None };
        let clothed = WardrobeLook::default();
        let bare = WardrobeLook { body: BodyKind::Bare, ..WardrobeLook::default() };
        let px_clothed = without_bare.composite(&base, &clothed).unwrap().data().to_vec();
        let px_fallback = without_bare.composite(&base, &bare).unwrap().data().to_vec();
        assert_eq!(px_fallback, px_clothed);

        layers.insert("body_bare.png".into(), solid(200, 120, 90));
        let mut with_bare = SpriteAssets { layers, cached_key: None, cached_composite: None };
        let px_bare = with_bare.composite(&base, &bare).unwrap().data().to_vec();
        assert_ne!(px_bare, px_clothed);
        assert_eq!(&px_bare[..4], &[200, 120, 90, 255]);
    }

    #[test]
    fn copper_untouched_and_tinting_preserves_alpha_and_distinguishes_looks() {
        let mut assets = SpriteAssets::load(None);
        let base = FramePose {
            mood: FaceMood::Calm, blink: BlinkState::Open, mouth_open: false,
            overlay: OverlayKind::None, dx: 0.0, dy: 0.0, tilt_rad: 0.0, scale_x: 1.0, scale_y: 1.0, visible: true,
        };
        let copper = WardrobeLook::default();
        let blonde = WardrobeLook { hair_color: HairColor::Blonde, ..WardrobeLook::default() };
        let turtle = WardrobeLook { outfit: OutfitKind::Turtleneck, ..WardrobeLook::default() };

        let px_copper = assets.composite(&base, &copper).unwrap().data().to_vec();
        let px_blonde = assets.composite(&base, &blonde).unwrap().data().to_vec();
        let px_turtle = assets.composite(&base, &turtle).unwrap().data().to_vec();
        assert_ne!(px_copper, px_blonde);
        assert_ne!(px_copper, px_turtle);

        // Premultiplied alpha invariant holds for every pixel after tinting.
        for chunk in px_blonde.chunks_exact(4).chain(px_turtle.chunks_exact(4)) {
            assert!(chunk[0] <= chunk[3] && chunk[1] <= chunk[3] && chunk[2] <= chunk[3]);
        }
    }
}
