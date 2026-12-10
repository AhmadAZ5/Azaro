// Optional live Azaro Rema layered character compositor and mood state for Azaro Zwake Main.

use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BodyKind {
    #[default]
    Clothed,
    Bare,
}

impl BodyKind {
    fn from_str(s: &str) -> Self {
        if s == "bare" { Self::Bare } else { Self::Clothed }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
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
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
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
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct WardrobeLook {
    pub body: BodyKind,
    pub hair_style: HairStyle,
    pub hair_color: HairColor,
    pub outfit: OutfitKind,
    pub hat: bool,
}

impl WardrobeLook {
    pub fn load(main_dir: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(main_dir.join("desk.json")) else {
            return Self::default();
        };
        Self::from_json_str(&raw)
    }

    pub fn from_json_str(raw: &str) -> Self {
        let Ok(v) = serde_json::from_str::<Value>(raw) else {
            return Self::default();
        };
        let outfit = &v["outfit"];
        Self {
            body: BodyKind::from_str(outfit["body"].as_str().unwrap_or("")),
            hair_style: HairStyle::from_str(outfit["hair_style"].as_str().unwrap_or("")),
            hair_color: HairColor::from_str(outfit["hair_color"].as_str().unwrap_or("")),
            outfit: OutfitKind::from_str(outfit["outfit"].as_str().unwrap_or("")),
            hat: outfit["coat"].as_str() == Some("trench"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemaMood {
    Calm,
    Thinking,
    Talking,
    Happy,
    Worried,
    NeedsYou,
}

impl RemaMood {
    pub fn label(self) -> &'static str {
        match self {
            Self::Calm => "READY",
            Self::Thinking => "THINKING",
            Self::Talking => "SPEAKING",
            Self::Happy => "DONE",
            Self::Worried => "ERROR",
            Self::NeedsYou => "NEEDS YOU",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlinkState {
    Open,
    Half,
    Closed,
}

#[derive(Debug, Clone)]
pub struct RemaAnim {
    pub elapsed: f32,
    pub mood: RemaMood,
    pub reaction_ttl: f32,
    pub desk_mtime: Option<SystemTime>,
    pub poll_accum: f32,
}

impl Default for RemaAnim {
    fn default() -> Self {
        Self {
            elapsed: 0.0,
            mood: RemaMood::Calm,
            reaction_ttl: 0.0,
            desk_mtime: None,
            poll_accum: 0.0,
        }
    }
}

impl RemaAnim {
    pub fn tick(&mut self, dt: f32, is_thinking: bool, is_talking: bool, needs_you: bool) {
        let dt = dt.clamp(0.0, 0.25);
        self.elapsed += dt;
        self.poll_accum += dt;
        if needs_you {
            self.mood = RemaMood::NeedsYou;
        } else if is_talking {
            self.mood = RemaMood::Talking;
        } else if is_thinking {
            self.mood = RemaMood::Thinking;
        } else if self.reaction_ttl > 0.0 {
            self.reaction_ttl = (self.reaction_ttl - dt).max(0.0);
            if self.reaction_ttl == 0.0 {
                self.mood = RemaMood::Calm;
            }
        } else {
            self.mood = RemaMood::Calm;
        }
    }

    pub fn on_reply_ok(&mut self) {
        self.mood = RemaMood::Happy;
        self.reaction_ttl = 3.2;
    }

    pub fn on_reply_err(&mut self) {
        self.mood = RemaMood::Worried;
        self.reaction_ttl = 4.0;
    }

    pub fn blink(&self) -> BlinkState {
        let phase = self.elapsed % 4.2;
        if phase >= 4.11 {
            BlinkState::Closed
        } else if phase >= 4.04 || matches!(self.mood, RemaMood::Worried) {
            BlinkState::Half
        } else {
            BlinkState::Open
        }
    }

    pub fn mouth_open(&self) -> bool {
        matches!(self.mood, RemaMood::Talking) && ((self.elapsed * 5.0) as u32).is_multiple_of(2)
    }

    pub fn bob_px(&self) -> i32 {
        let (speed, amp) = match self.mood {
            RemaMood::Happy => (5.2, 3.0),
            RemaMood::Talking => (4.0, 2.0),
            RemaMood::Thinking | RemaMood::NeedsYou => (2.6, 1.5),
            _ => (1.8, 1.5),
        };
        ((self.elapsed * speed).sin() * amp).round() as i32
    }
}

pub struct RemaAssets {
    layers: HashMap<String, Pixmap>,
    cached_key: Option<(&'static str, &'static str, &'static str, WardrobeLook)>,
    cached_composite: Option<Pixmap>,
}

impl RemaAssets {
    pub fn empty() -> Self {
        Self {
            layers: HashMap::new(),
            cached_key: None,
            cached_composite: None,
        }
    }

    /// Loads Rema's PNG layers strictly when Azaro Rema is installed (`rema_exe` is `Some`).
    pub fn load_if_installed(rema_exe: Option<&Path>, main_dir: &Path) -> Self {
        let Some(exe) = rema_exe else {
            return Self::empty();
        };
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("art").join("variants").join("a"));
            dirs.push(dir.join("art"));
            if let Some(up) = dir.parent() {
                dirs.push(up.join("art").join("variants").join("a"));
                dirs.push(up.join("art"));
                if let Some(apps) = up.parent() {
                    dirs.push(apps.join("Azaro Rema").join("art").join("variants").join("a"));
                    dirs.push(apps.join("Azaro Rema").join("art"));
                }
            }
        }
        dirs.push(main_dir.join("maeve"));

        let mut layers = HashMap::new();
        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            for name in LAYER_FILES {
                if layers.contains_key(name) {
                    continue;
                }
                let p = dir.join(name);
                if p.is_file()
                    && let Ok(bytes) = fs::read(&p)
                    && let Ok(pm) = Pixmap::decode_png(&bytes)
                {
                    layers.insert(name.to_string(), pm);
                }
            }
        }
        Self {
            layers,
            cached_key: None,
            cached_composite: None,
        }
    }

    pub fn has_layers(&self) -> bool {
        self.layers.contains_key("head.png")
            && (self.layers.contains_key("body_clothed.png") || self.layers.contains_key("body_bare.png"))
    }

    fn effective_look(&self, look: &WardrobeLook) -> WardrobeLook {
        if look.body == BodyKind::Bare && !self.layers.contains_key("body_bare.png") {
            WardrobeLook { body: BodyKind::Clothed, ..look.clone() }
        } else {
            look.clone()
        }
    }

    pub fn composite(&mut self, mood: RemaMood, blink: BlinkState, mouth_open: bool, look: &WardrobeLook) -> Option<&Pixmap> {
        if !self.has_layers() {
            return None;
        }
        let eyes = match blink {
            BlinkState::Closed => "eyes_blink.png",
            BlinkState::Half => "eyes_half.png",
            BlinkState::Open => "eyes_open.png",
        };
        let brows = match mood {
            RemaMood::Happy | RemaMood::Talking | RemaMood::Thinking | RemaMood::NeedsYou => "brows_soft.png",
            RemaMood::Calm | RemaMood::Worried => "brows_neutral.png",
        };
        let mouth = match mood {
            RemaMood::Talking => {
                if mouth_open { "mouth_talk.png" } else { "mouth_happy.png" }
            }
            RemaMood::Happy => "mouth_happy.png",
            _ => "mouth_neutral.png",
        };
        let effective = self.effective_look(look);
        let key = (eyes, brows, mouth, effective.clone());
        if self.cached_key.as_ref() != Some(&key) {
            let mut pm = Pixmap::new(SPRITE_W, SPRITE_H)?;
            let paint = PixmapPaint::default();
            let back = if effective.hair_style == HairStyle::Ponytail { "back_hair_ponytail.png" } else { "back_hair.png" };
            let outfit = if effective.outfit == OutfitKind::Vest { "outfit_worn.png" } else { "outfit_og.png" };
            let front = if effective.hair_style == HairStyle::SideSwept { "front_hair_b.png" } else { "front_hair.png" };

            let mut stack = vec![back];
            if effective.body == BodyKind::Bare {
                stack.push("body_bare.png");
            } else {
                stack.push("body_clothed.png");
                stack.push(outfit);
            }
            stack.extend(["head.png", eyes, brows, mouth, front]);
            if effective.hat {
                stack.push("hat.png");
            }

            for name in stack {
                if let Some(layer) = self.layers.get(name) {
                    if is_hair_layer(name) && effective.hair_color != HairColor::Copper {
                        let mut tinted = layer.clone();
                        tint_hair(&mut tinted, effective.hair_color);
                        pm.draw_pixmap(0, 0, tinted.as_ref(), &paint, Transform::identity(), None);
                    } else if name == "outfit_og.png" && effective.outfit == OutfitKind::Turtleneck {
                        let mut tinted = layer.clone();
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
}

fn is_hair_layer(name: &str) -> bool {
    matches!(name, "back_hair.png" | "back_hair_ponytail.png" | "front_hair.png" | "front_hair_b.png")
}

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

/// Blends a premultiplied RGBA Pixmap onto a `0x00RRGGBB` canvas buffer inside `clip` with bilinear scaling.
pub fn blit_pixmap_fit(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    pm: &Pixmap,
    dst: (i32, i32, i32, i32),
    clip: (i32, i32, i32, i32),
) {
    let (dx, dy, dw, dh) = dst;
    if dw <= 0 || dh <= 0 {
        return;
    }
    let sw = pm.width() as i32;
    let sh = pm.height() as i32;
    let src = pm.data();
    let x0 = dx.max(clip.0).max(0);
    let y0 = dy.max(clip.1).max(0);
    let x1 = (dx + dw).min(clip.0 + clip.2).min(bw as i32);
    let y1 = (dy + dh).min(clip.1 + clip.3).min(bh as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    for py in y0..y1 {
        let v = ((py - dy) as f32 + 0.5) * sh as f32 / dh as f32 - 0.5;
        let sy0 = (v.floor() as i32).clamp(0, sh - 1);
        let sy1 = (sy0 + 1).min(sh - 1);
        let fy = (v - sy0 as f32).clamp(0.0, 1.0);
        let row_off = py as usize * bw;

        for px in x0..x1 {
            let u = ((px - dx) as f32 + 0.5) * sw as f32 / dw as f32 - 0.5;
            let sx0 = (u.floor() as i32).clamp(0, sw - 1);
            let sx1 = (sx0 + 1).min(sw - 1);
            let fx = (u - sx0 as f32).clamp(0.0, 1.0);

            let sample = |x: i32, y: i32| -> [f32; 4] {
                let i = (y as usize * sw as usize + x as usize) * 4;
                [src[i] as f32, src[i + 1] as f32, src[i + 2] as f32, src[i + 3] as f32]
            };
            let p00 = sample(sx0, sy0);
            let p10 = sample(sx1, sy0);
            let p01 = sample(sx0, sy1);
            let p11 = sample(sx1, sy1);

            let lerp = |k: usize| -> f32 {
                let top = p00[k] + (p10[k] - p00[k]) * fx;
                let bot = p01[k] + (p11[k] - p01[k]) * fx;
                top + (bot - top) * fy
            };
            let a = lerp(3);
            if a <= 0.5 {
                continue;
            }
            let sr = lerp(0);
            let sg = lerp(1);
            let sb = lerp(2);
            let ia = (255.0 - a) / 255.0;
            let bg = buf[row_off + px as usize];
            let br = ((bg >> 16) & 255) as f32;
            let bg_c = ((bg >> 8) & 255) as f32;
            let bb = (bg & 255) as f32;

            let out_r = (sr + br * ia).round().clamp(0.0, 255.0) as u32;
            let out_g = (sg + bg_c * ia).round().clamp(0.0, 255.0) as u32;
            let out_b = (sb + bb * ia).round().clamp(0.0, 255.0) as u32;
            buf[row_off + px as usize] = (out_r << 16) | (out_g << 8) | out_b;
        }
    }
}
