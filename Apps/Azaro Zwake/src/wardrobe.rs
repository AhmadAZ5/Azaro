// Rema layered character compositor, private/placeholder PNG loader, and live wardrobe editor.
// Layered character rig and wardrobe slot layout inspired by Maeve's Academy (thank you to its creator).
// Original fallback pixel art is MIT; any private local game art stays outside git and is not MIT.
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

pub const PORTRAIT_W: usize = 44;
pub const PORTRAIT_H: usize = 52;

pub const SLOT_NAMES: [&str; 8] = [
    "Body",
    "Hair Style",
    "Hair Color",
    "Outfit",
    "Coat",
    "Glasses",
    "Pin",
    "Mood",
];

pub const LAYER_FILES: [&str; 18] = [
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

type Rgb = (u8, u8, u8);
type Grid = Vec<Option<Rgb>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    Clothed,
    Bare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HairStyle {
    Long,
    Ponytail,
    SideSwept,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HairColor {
    Copper,
    Auburn,
    Chestnut,
    Blonde,
    Raven,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutfitKind {
    Blouse,
    Vest,
    Turtleneck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoatKind {
    Blazer,
    Trench,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlassesKind {
    None,
    Gold,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinKind {
    Yellow,
    Aqua,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoodKind {
    Warm,
    Calm,
    Focused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutfitConfig {
    pub body: BodyKind,
    pub hair_style: HairStyle,
    pub hair_color: HairColor,
    pub outfit: OutfitKind,
    pub coat: CoatKind,
    pub glasses: GlassesKind,
    pub pin: PinKind,
    pub mood: MoodKind,
}

impl Default for OutfitConfig {
    fn default() -> Self {
        Self {
            body: BodyKind::Clothed,
            hair_style: HairStyle::Long,
            hair_color: HairColor::Copper,
            outfit: OutfitKind::Blouse,
            coat: CoatKind::Blazer,
            glasses: GlassesKind::None,
            pin: PinKind::Yellow,
            mood: MoodKind::Warm,
        }
    }
}

fn cycle_slice<T: Copy + PartialEq>(all: &[T], current: T, delta: i32) -> T {
    let idx = all.iter().position(|&x| x == current).unwrap_or(0) as i32;
    let next = (idx + delta).rem_euclid(all.len() as i32) as usize;
    all[next]
}

impl OutfitConfig {
    pub fn from_json(v: &Value) -> Self {
        let mut cfg = Self::default();
        if !v.is_object() {
            return cfg;
        }
        cfg.body = match v["body"].as_str().unwrap_or("") {
            "bare" => BodyKind::Bare,
            _ => BodyKind::Clothed,
        };
        cfg.hair_style = match v["hair_style"].as_str().unwrap_or("") {
            "ponytail" => HairStyle::Ponytail,
            "sideswept" => HairStyle::SideSwept,
            _ => HairStyle::Long,
        };
        cfg.hair_color = match v["hair_color"].as_str().unwrap_or("") {
            "auburn" => HairColor::Auburn,
            "chestnut" => HairColor::Chestnut,
            "blonde" => HairColor::Blonde,
            "raven" => HairColor::Raven,
            _ => HairColor::Copper,
        };
        cfg.outfit = match v["outfit"].as_str().unwrap_or("") {
            "vest" => OutfitKind::Vest,
            "turtleneck" => OutfitKind::Turtleneck,
            _ => OutfitKind::Blouse,
        };
        cfg.coat = match v["coat"].as_str().unwrap_or("") {
            "trench" => CoatKind::Trench,
            "none" => CoatKind::None,
            _ => CoatKind::Blazer,
        };
        cfg.glasses = match v["glasses"].as_str().unwrap_or("") {
            "gold" => GlassesKind::Gold,
            "dark" => GlassesKind::Dark,
            _ => GlassesKind::None,
        };
        cfg.pin = match v["pin"].as_str().unwrap_or("") {
            "aqua" => PinKind::Aqua,
            "none" => PinKind::None,
            _ => PinKind::Yellow,
        };
        cfg.mood = match v["mood"].as_str().unwrap_or("") {
            "calm" => MoodKind::Calm,
            "focused" => MoodKind::Focused,
            _ => MoodKind::Warm,
        };
        cfg
    }

    pub fn to_json(&self) -> Value {
        json!({
            "body": match self.body { BodyKind::Clothed => "clothed", BodyKind::Bare => "bare" },
            "hair_style": match self.hair_style { HairStyle::Long => "long", HairStyle::Ponytail => "ponytail", HairStyle::SideSwept => "sideswept" },
            "hair_color": match self.hair_color { HairColor::Copper => "copper", HairColor::Auburn => "auburn", HairColor::Chestnut => "chestnut", HairColor::Blonde => "blonde", HairColor::Raven => "raven" },
            "outfit": match self.outfit { OutfitKind::Blouse => "blouse", OutfitKind::Vest => "vest", OutfitKind::Turtleneck => "turtleneck" },
            "coat": match self.coat { CoatKind::Blazer => "blazer", CoatKind::Trench => "trench", CoatKind::None => "none" },
            "glasses": match self.glasses { GlassesKind::None => "none", GlassesKind::Gold => "gold", GlassesKind::Dark => "dark" },
            "pin": match self.pin { PinKind::Yellow => "yellow", PinKind::Aqua => "aqua", PinKind::None => "none" },
            "mood": match self.mood { MoodKind::Warm => "warm", MoodKind::Calm => "calm", MoodKind::Focused => "focused" },
        })
    }

    pub fn cycle(&mut self, slot: usize, delta: i32) {
        match slot {
            0 => self.body = cycle_slice(&[BodyKind::Clothed, BodyKind::Bare], self.body, delta),
            1 => self.hair_style = cycle_slice(&[HairStyle::Long, HairStyle::Ponytail, HairStyle::SideSwept], self.hair_style, delta),
            2 => self.hair_color = cycle_slice(&[HairColor::Copper, HairColor::Auburn, HairColor::Chestnut, HairColor::Blonde, HairColor::Raven], self.hair_color, delta),
            3 => self.outfit = cycle_slice(&[OutfitKind::Blouse, OutfitKind::Vest, OutfitKind::Turtleneck], self.outfit, delta),
            4 => self.coat = cycle_slice(&[CoatKind::Blazer, CoatKind::Trench, CoatKind::None], self.coat, delta),
            5 => self.glasses = cycle_slice(&[GlassesKind::None, GlassesKind::Gold, GlassesKind::Dark], self.glasses, delta),
            6 => self.pin = cycle_slice(&[PinKind::Yellow, PinKind::Aqua, PinKind::None], self.pin, delta),
            7 => self.mood = cycle_slice(&[MoodKind::Warm, MoodKind::Calm, MoodKind::Focused], self.mood, delta),
            _ => {}
        }
    }

    pub fn slot_label(&self, slot: usize) -> &'static str {
        match slot {
            0 => match self.body { BodyKind::Clothed => "Clothed", BodyKind::Bare => "Bare" },
            1 => match self.hair_style { HairStyle::Long => "Long", HairStyle::Ponytail => "Ponytail", HairStyle::SideSwept => "SideSwept" },
            2 => match self.hair_color { HairColor::Copper => "Copper", HairColor::Auburn => "Auburn", HairColor::Chestnut => "Chestnut", HairColor::Blonde => "Blonde", HairColor::Raven => "Raven" },
            3 => match self.outfit { OutfitKind::Blouse => "Blouse", OutfitKind::Vest => "Vest", OutfitKind::Turtleneck => "Turtleneck" },
            4 => match self.coat { CoatKind::Blazer => "Blazer", CoatKind::Trench => "Trench", CoatKind::None => "None" },
            5 => match self.glasses { GlassesKind::None => "None", GlassesKind::Gold => "Gold", GlassesKind::Dark => "Dark" },
            6 => match self.pin { PinKind::Yellow => "Yellow", PinKind::Aqua => "Aqua", PinKind::None => "None" },
            7 => match self.mood { MoodKind::Warm => "Warm", MoodKind::Calm => "Calm", MoodKind::Focused => "Focused" },
            _ => "",
        }
    }
}

#[derive(Debug, Clone)]
pub struct WardrobeEditor {
    pub row: usize,
    pub preview: OutfitConfig,
}

impl WardrobeEditor {
    pub fn new(current: OutfitConfig) -> Self {
        Self { row: 0, preview: current }
    }
}

#[derive(Default)]
pub struct LayerCache {
    layers: HashMap<String, Raw>,
    pub warnings: Vec<String>,
    base_size: Option<(u32, u32)>,
}

impl LayerCache {
    pub fn load(dirs: &[&Path]) -> Self {
        let mut cache = Self::default();
        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            for file in LAYER_FILES {
                if cache.layers.contains_key(file) {
                    continue;
                }
                let path = dir.join(file);
                if !path.is_file() {
                    continue;
                }
                match decode_raw(&path, cache.base_size) {
                    Ok(raw) => {
                        cache.base_size.get_or_insert((raw.w as u32, raw.h as u32));
                        cache.layers.insert(file.into(), raw);
                    }
                    Err(why) => cache.warnings.push(format!("{file}: {why}")),
                }
            }
        }
        cache
    }

    pub fn has_custom_art(&self) -> bool {
        self.layers.contains_key("head.png") && self.layers.contains_key("eyes_open.png")
    }
}

/// One full-resolution RGBA layer
pub struct Raw {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

fn decode_raw(path: &Path, expected_size: Option<(u32, u32)>) -> Result<Raw, String> {
    let file = File::open(path).map_err(|e| format!("cannot open: {e}"))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| format!("bad PNG: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or_else(|| "image too large".to_string())?];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("corrupt frame: {e}"))?;
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    if let Some(exp) = expected_size
        && exp != (w, h)
    {
        return Err(format!("wrong size {w}x{h}, expected {}x{}", exp.0, exp.1));
    }
    let bytes = &buf[..info.buffer_size()];
    let px = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => bytes.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        _ => return Err("unsupported PNG color type".into()),
    };
    Ok(Raw { w: w as usize, h: h as usize, px })
}

/// The original MIT portrait, drawn at full portrait size
pub fn compose_mit(cfg: &OutfitConfig, tick: usize, talking: bool) -> Grid {
    crate::portrait::render(cfg, tick, talking)
}

/// The layers to stack for this outfit, back to front
fn sprite_stack<'a>(cfg: &OutfitConfig, cache: &'a LayerCache, tick: usize, talking: bool) -> Vec<&'a Raw> {
    let get = |key: &str, fallback: &str| cache.layers.get(key).or_else(|| cache.layers.get(fallback));
    let back = if cfg.hair_style == HairStyle::Ponytail { "back_hair_ponytail.png" } else { "back_hair.png" };
    let body = if cfg.body == BodyKind::Bare { "body_bare.png" } else { "body_clothed.png" };
    let outfit = if cfg.outfit == OutfitKind::Vest { "outfit_worn.png" } else { "outfit_og.png" };
    let eyes = match tick % 24 {
        0 => "eyes_blink.png",
        1 => "eyes_half.png",
        _ => "eyes_open.png",
    };
    let brows = if cfg.mood == MoodKind::Warm { "brows_soft.png" } else { "brows_neutral.png" };
    let mouth = if talking && tick % 4 < 2 {
        "mouth_talk.png"
    } else if cfg.mood == MoodKind::Warm {
        "mouth_happy.png"
    } else {
        "mouth_neutral.png"
    };
    let front = if cfg.hair_style == HairStyle::SideSwept { "front_hair_b.png" } else { "front_hair.png" };
    let mut stack = vec![get(back, "back_hair.png"), get(body, "body_clothed.png")];
    if cfg.body == BodyKind::Clothed {
        stack.push(get(outfit, "outfit_og.png"));
    }
    stack.extend([cache.layers.get("head.png"), get(eyes, "eyes_open.png"), get(brows, "brows_neutral.png"), get(mouth, "mouth_neutral.png"), get(front, "front_hair.png")]);
    if cfg.coat == CoatKind::Trench {
        stack.push(cache.layers.get("hat.png"));
    }
    stack.into_iter().flatten().collect()
}

/// Head and bust crop of the sprite sheet (fractions of the canvas): x0, x1, y0, y1
const SPRITE_CROP: (f32, f32, f32, f32) = (0.234, 0.908, 0.0, 0.609);

/// Aspect (width / height) of the sprite crop, 1.0 when there is no custom art
fn sprite_aspect(cache: &LayerCache) -> f32 {
    let (w, h) = cache.base_size.unwrap_or((1, 1));
    ((SPRITE_CROP.1 - SPRITE_CROP.0) * w as f32) / ((SPRITE_CROP.3 - SPRITE_CROP.2) * h as f32)
}

/// Stacks the full resolution layers with real alpha, then averages them down to a `tw` x `th` grid
fn compose_sprite(cfg: &OutfitConfig, cache: &LayerCache, tick: usize, talking: bool, tw: usize, th: usize) -> Grid {
    let stack = sprite_stack(cfg, cache, tick, talking);
    let mut grid = vec![None; tw * th];
    let Some(first) = stack.first() else { return grid };
    let (w, h) = (first.w, first.h);
    let (x0, x1) = ((SPRITE_CROP.0 * w as f32) as usize, (SPRITE_CROP.1 * w as f32) as usize);
    let (y0, y1) = ((SPRITE_CROP.2 * h as f32) as usize, (SPRITE_CROP.3 * h as f32) as usize);
    for gy in 0..th {
        let sy0 = y0 + gy * (y1 - y0) / th;
        let sy1 = (y0 + (gy + 1) * (y1 - y0) / th).max(sy0 + 1);
        for gx in 0..tw {
            let sx0 = x0 + gx * (x1 - x0) / tw;
            let sx1 = (x0 + (gx + 1) * (x1 - x0) / tw).max(sx0 + 1);
            let (mut r, mut g, mut b, mut a, mut n) = (0f32, 0f32, 0f32, 0f32, 0f32);
            for sy in sy0..sy1.min(h) {
                for sx in sx0..sx1.min(w) {
                    // premultiplied "over" across the stack
                    let (mut pr, mut pg, mut pb, mut pa) = (0f32, 0f32, 0f32, 0f32);
                    for layer in &stack {
                        let i = (sy * layer.w + sx) * 4;
                        let la = layer.px[i + 3] as f32 / 255.0;
                        if la == 0.0 {
                            continue;
                        }
                        let keep = 1.0 - la;
                        pr = layer.px[i] as f32 * la + pr * keep;
                        pg = layer.px[i + 1] as f32 * la + pg * keep;
                        pb = layer.px[i + 2] as f32 * la + pb * keep;
                        pa = la + pa * keep;
                    }
                    (r, g, b, a, n) = (r + pr, g + pg, b + pb, a + pa, n + 1.0);
                }
            }
            if n > 0.0 && a / n >= 0.5 {
                grid[gy * tw + gx] = Some(((r / a) as u8, (g / a) as u8, (b / a) as u8));
            }
        }
    }
    grid
}

/// Procedural portrait, or the custom sprite at the default grid size
pub fn compose(cfg: &OutfitConfig, cache: &LayerCache, tick: usize, talking: bool) -> Grid {
    if cache.has_custom_art() {
        compose_sprite(cfg, cache, tick, talking, PORTRAIT_W, PORTRAIT_H)
    } else {
        compose_mit(cfg, tick, talking)
    }
}

/// Draws a `gw` x `gh` pixel grid as half blocks, box-averaging it down when the area is too small
fn draw_pixels(grid: &[Option<Rgb>], gw: usize, gh: usize, area: Rect, buffer: &mut Buffer) {
    if area.width == 0 || area.height == 0 || gw == 0 || gh == 0 {
        return;
    }
    let scale = gw.div_ceil(area.width as usize).max(gh.div_ceil(area.height as usize * 2)).max(1);
    let (pw, ph) = (gw.div_ceil(scale), gh.div_ceil(scale));
    let cols = pw as u16;
    let rows = ph.div_ceil(2) as u16;
    let left = area.x + area.width.saturating_sub(cols) / 2;
    let px = |ox: usize, oy: usize| -> Option<Color> {
        let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
        for y in oy * scale..((oy + 1) * scale).min(gh) {
            for x in ox * scale..((ox + 1) * scale).min(gw) {
                if let Some((pr, pg, pb)) = grid.get(y * gw + x).copied().flatten() {
                    (r, g, b, n) = (r + pr as u32, g + pg as u32, b + pb as u32, n + 1);
                }
            }
        }
        (n * 2 >= (scale * scale) as u32 && n > 0).then(|| Color::Rgb((r / n) as u8, (g / n) as u8, (b / n) as u8))
    };
    for row in 0..rows.min(area.height) {
        for column in 0..cols.min(area.width) {
            let cell = &mut buffer[(left + column, area.y + row)];
            match (px(column as usize, row as usize * 2), px(column as usize, row as usize * 2 + 1)) {
                (Some(top), Some(bottom)) => cell.set_char('▀').set_fg(top).set_bg(bottom),
                (Some(top), None) => cell.set_char('▀').set_fg(top),
                (None, Some(bottom)) => cell.set_char('▄').set_fg(bottom),
                (None, None) => continue,
            };
        }
    }
}

pub fn draw_rema(cfg: &OutfitConfig, cache: &LayerCache, tick: usize, talking: bool, area: Rect, buffer: &mut Buffer) {
    if cache.has_custom_art() {
        // size the sprite to the space we have, up to the source detail, so she is as sharp as the window allows
        let aspect = sprite_aspect(cache);
        let (avail_w, avail_h) = (area.width as f32, area.height as f32 * 2.0);
        let (mut tw, mut th) = (avail_w, avail_w / aspect);
        if th > avail_h {
            (tw, th) = (avail_h * aspect, avail_h);
        }
        let (tw, th) = ((tw as usize).clamp(1, 160), (th as usize).clamp(1, 160 * 2));
        let grid = compose_sprite(cfg, cache, tick, talking, tw, th);
        draw_pixels(&grid, tw, th, area, buffer);
    } else {
        draw_pixels(&compose_mit(cfg, tick, talking), PORTRAIT_W, PORTRAIT_H, area, buffer);
    }
}

pub fn draw_editor(frame: &mut Frame, editor: &WardrobeEditor, cache: &LayerCache, tick: usize) {
    let area = frame.area();
    let width = area.width.min(76).max(32);
    let height = area.height.min(30).max(12);
    let popup = Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    };
    frame.render_widget(Clear, popup);
    let yellow = Color::Rgb(255, 246, 1);
    let aqua = Color::Rgb(0, 241, 231);
    let grey = Color::Rgb(118, 118, 118);
    let white = Color::Rgb(235, 235, 235);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(yellow))
        .title(Line::from(Span::styled(" Rema Wardrobe ", Style::new().fg(Color::Black).bg(yellow).bold())));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [body_area, footer] = Layout::vertical([Constraint::Min(5), Constraint::Length(1)]).areas(inner);
    let [list_area, preview_area] = Layout::horizontal([Constraint::Min(24), Constraint::Length(if width >= 74 && height >= 30 { 46 } else { 24 })]).areas(body_area);

    let rows: Vec<Line> = SLOT_NAMES
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let selected = i == editor.row;
            let val = editor.preview.slot_label(i);
            let style = if selected { Style::new().fg(yellow).bold().reversed() } else { Style::new().fg(white) };
            Line::from(vec![
                Span::styled(format!(" {:<11} ", name), style),
                Span::styled(format!("< {val} >"), Style::new().fg(aqua)),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(rows), list_area);

    let p_block = Block::bordered()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(aqua))
        .title(Line::from(Span::styled(" Preview ", Style::new().fg(aqua))));
    let p_inner = p_block.inner(preview_area);
    frame.render_widget(p_block, preview_area);
    draw_rema(&editor.preview, cache, tick, false, p_inner, frame.buffer_mut());

    frame.render_widget(
        Paragraph::new(" Up/Down slot   Left/Right change   Enter save   Esc cancel").style(Style::new().fg(grey)),
        footer,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::scratch;

    #[test]
    fn default_outfit_is_clothed_and_corrupt_json_falls_back() {
        let def = OutfitConfig::default();
        assert_eq!(def.body, BodyKind::Clothed);
        assert_eq!(OutfitConfig::from_json(&Value::Null), def);
        assert_eq!(OutfitConfig::from_json(&json!({"body": "bogus", "hair_color": 99})), def);

        let mut custom = OutfitConfig::default();
        custom.body = BodyKind::Bare;
        custom.glasses = GlassesKind::Gold;
        custom.hair_color = HairColor::Auburn;
        let round = OutfitConfig::from_json(&custom.to_json());
        assert_eq!(round, custom);
    }

    #[test]
    fn cycling_every_slot_wraps_without_panicking() {
        let mut cfg = OutfitConfig::default();
        for slot in 0..SLOT_NAMES.len() {
            let start = cfg.slot_label(slot);
            for _ in 0..8 {
                cfg.cycle(slot, 1);
            }
            for _ in 0..8 {
                cfg.cycle(slot, -1);
            }
            assert_eq!(cfg.slot_label(slot), start);
        }
    }

    #[test]
    fn mit_compositor_changes_on_outfit_and_bad_png_falls_back() {
        let def = OutfitConfig::default();
        let mut bare = OutfitConfig::default();
        bare.body = BodyKind::Bare;
        bare.glasses = GlassesKind::Gold;
        let g1 = compose_mit(&def, 2, false);
        let g2 = compose_mit(&bare, 2, false);
        assert_eq!(g1.len(), PORTRAIT_W * PORTRAIT_H);
        assert_ne!(g1, g2);

        let root = scratch();
        std::fs::write(root.join("head.png"), b"not a real png").unwrap();
        let cache = LayerCache::load(&[&root]);
        assert!(!cache.has_custom_art());
        assert_eq!(cache.warnings.len(), 1);
        assert!(cache.warnings[0].contains("head.png"));
        assert_eq!(compose(&def, &cache, 2, false), g1);
    }

    #[test]
    fn placeholder_readme_lists_all_slots_when_present() {
        let readme = Path::new("../../Apps/Azaro Rema/art/README.md");
        if readme.is_file() {
            let text = std::fs::read_to_string(readme).unwrap();
            for slot in SLOT_NAMES {
                assert!(text.contains(slot), "missing slot {slot} in art/README.md");
            }
            for layer in LAYER_FILES {
                assert!(text.contains(layer), "missing layer {layer} in art/README.md");
            }
        }
    }
}
