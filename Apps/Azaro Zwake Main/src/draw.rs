// Pixel renderer and click hit-map for Azaro Zwake Main using the Azaro palette.

use crate::font::Fonts;
use crate::rema_view::{RemaMood, SPRITE_H, SPRITE_W, blit_pixmap_fit};
use crate::state::{BoardTab, InlineKind, MainState, MsgRole, PendingGate, local_hour, time_of_day_greeting};
use azaro_zwake::rema;
use azaro_zwake::rema::TaskState;

pub const BG: u32 = 0x000000;
pub const CHROME: u32 = 0x0B0B0B;
pub const SURFACE: u32 = 0x121212;
pub const SURFACE_ALT: u32 = 0x181818;
pub const BORDER: u32 = 0x262626;
pub const HOVER: u32 = 0x1E1E1E;
pub const FG: u32 = 0xEDEDED;
pub const MUTED: u32 = 0x9A9A9A;
pub const DIM: u32 = 0x5A5A5A;
pub const YELLOW: u32 = 0xFFF601;
pub const YELLOW_LIGHT: u32 = 0xFFFB8F;
pub const YELLOW_SHADE: u32 = 0xD9A400;
pub const YELLOW_DARK: u32 = 0xA87B00;
pub const AQUA: u32 = 0x00F1E7;
pub const AQUA_LIGHT: u32 = 0xA0FFF9;
pub const AQUA_SHADE: u32 = 0x00A8A2;
pub const AQUA_DARK: u32 = 0x00706C;
pub const GREEN: u32 = 0x3DFF7A;
pub const RED: u32 = 0xFF4D5E;

pub const COMPASS_32: &str = include_str!("../../../brand/logo/apps/zwake-main/zwake-main32.txt");
pub const COMPASS_24: &str = include_str!("../../../brand/logo/apps/zwake-main/zwake-main24.txt");

#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HitAction {
    AdvanceIntro,
    TimerToggle,
    TimerReset,
    TimerPreset(u64),
    SyncCal,
    OpenRemaUi,
    StopActive,
    SendInput,
    GateAllow,
    GateDeny,
    SelectTab(BoardTab),
    PrevMonth,
    NextMonth,
    SelectDay(u32),
    StartInline(InlineKind),
    SubmitInline,
    CancelInline,
    TogglePlan(usize),
    DeletePlan(usize),
    ToggleWeek(usize),
    DeleteWeek(usize),
    DeleteEvent(usize),
    CycleTask(usize),
    DeleteTask(usize),
    ToggleReminder(usize),
    DeleteReminder(usize),
    ToggleStudy(usize),
    DeleteStudy(usize),
    OpenRoom(usize),
    DelegateRoom(usize),
    DeleteRoom(usize),
    OpenDropFolder,
    AskRemaPreset(String),
}

#[derive(Default)]
pub struct HitMap {
    pub items: Vec<(Rect, HitAction)>,
    pub chat_rect: Rect,
    pub board_rect: Rect,
}

impl HitMap {
    pub fn hit(&self, x: i32, y: i32) -> Option<HitAction> {
        self.items.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a.clone())
    }
}

pub fn logo_pixel_color(ch: u8) -> Option<u32> {
    match ch {
        b'K' => Some(BG),
        b'Y' => Some(YELLOW),
        b'y' => Some(YELLOW_SHADE),
        b'L' => Some(YELLOW_LIGHT),
        b'd' => Some(YELLOW_DARK),
        b'C' => Some(AQUA),
        b'c' => Some(AQUA_SHADE),
        b'A' => Some(AQUA_LIGHT),
        b'e' => Some(AQUA_DARK),
        b'R' => Some(RED),
        _ => None,
    }
}

fn grid_dims(grid: &str) -> (i32, i32) {
    let rows: Vec<&str> = grid.lines().filter(|l| !l.trim().is_empty()).collect();
    let h = rows.len() as i32;
    let w = rows.first().map_or(0, |r| r.len() as i32);
    (w, h)
}

fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 255) as f32;
        let cb = ((b >> shift) & 255) as f32;
        (ca + (cb - ca) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

impl Canvas<'_> {
    pub fn rect(&mut self, r: Rect, c: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let x0 = r.x.clamp(0, self.w as i32) as usize;
        let x1 = (r.x + r.w).clamp(0, self.w as i32) as usize;
        if x0 >= x1 {
            return;
        }
        for y in r.y.max(0)..(r.y + r.h).min(self.h as i32) {
            self.buf[y as usize * self.w + x0..y as usize * self.w + x1].fill(c);
        }
    }

    pub fn frame(&mut self, r: Rect, t: i32, c: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        self.rect(Rect { h: t, ..r }, c);
        self.rect(Rect { y: r.y + r.h - t, h: t, ..r }, c);
        self.rect(Rect { w: t, ..r }, c);
        self.rect(Rect { x: r.x + r.w - t, w: t, ..r }, c);
    }

    /// Crisp Azaro HUD corner ticks to give operations panels architectural flair.
    fn corners(&mut self, r: Rect, len: i32, c: u32) {
        if r.w < len * 2 || r.h < len * 2 {
            return;
        }
        self.rect(Rect { x: r.x, y: r.y, w: len, h: 2 }, c);
        self.rect(Rect { x: r.x, y: r.y, w: 2, h: len }, c);
        self.rect(Rect { x: r.x + r.w - len, y: r.y, w: len, h: 2 }, c);
        self.rect(Rect { x: r.x + r.w - 2, y: r.y, w: 2, h: len }, c);
        self.rect(Rect { x: r.x, y: r.y + r.h - 2, w: len, h: 2 }, c);
        self.rect(Rect { x: r.x, y: r.y + r.h - len, w: 2, h: len }, c);
        self.rect(Rect { x: r.x + r.w - len, y: r.y + r.h - 2, w: len, h: 2 }, c);
        self.rect(Rect { x: r.x + r.w - 2, y: r.y + r.h - len, w: 2, h: len }, c);
    }

    /// Draws a pixel-art grid at a whole-number scale factor so pixels never blur.
    pub fn pixel_grid(&mut self, grid: &str, x: i32, y: i32, scale: i32) {
        let scale = scale.max(1);
        for (ry, line) in grid.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            for (rx, ch) in line.bytes().enumerate() {
                if let Some(col) = logo_pixel_color(ch) {
                    self.rect(
                        Rect {
                            x: x + rx as i32 * scale,
                            y: y + ry as i32 * scale,
                            w: scale,
                            h: scale,
                        },
                        col,
                    );
                }
            }
        }
    }

    fn glyph(&mut self, fonts: &mut Fonts, c: char, bold: bool, x: i32, y: i32, fg: u32, clip: Rect) -> i32 {
        let space = (fonts.size * 0.28).round().max(3.0) as i32;
        if c == ' ' {
            return space;
        }
        let fallback_adv = fonts.em_w as i32 / 2;
        let Some(g) = fonts.glyph(c, bold) else { return fallback_adv };
        let cx0 = clip.x.max(0);
        let cy0 = clip.y.max(0);
        let cx1 = (clip.x + clip.w).min(self.w as i32);
        let cy1 = (clip.y + clip.h).min(self.h as i32);
        let (fr, fg_c, fb) = ((fg >> 16) & 255, (fg >> 8) & 255, fg & 255);
        for gy in 0..g.h as i32 {
            let py = y + gy;
            if py < cy0 || py >= cy1 {
                continue;
            }
            for gx in 0..g.w as i32 {
                let px = x + gx;
                if px < cx0 || px >= cx1 {
                    continue;
                }
                let a = g.alpha[gy as usize * g.w + gx as usize] as u32;
                if a == 0 {
                    continue;
                }
                let idx = py as usize * self.w + px as usize;
                if a == 255 {
                    self.buf[idx] = fg;
                } else {
                    let dst = self.buf[idx];
                    let (dr, dg, db) = ((dst >> 16) & 255, (dst >> 8) & 255, dst & 255);
                    let ia = 255 - a;
                    let r = (fr * a + dr * ia) / 255;
                    let g_c = (fg_c * a + dg * ia) / 255;
                    let b = (fb * a + db * ia) / 255;
                    self.buf[idx] = (r << 16) | (g_c << 8) | b;
                }
            }
        }
        g.adv
    }

    pub fn text(&mut self, fonts: &mut Fonts, s: &str, x: i32, y: i32, fg: u32, bold: bool, clip: Rect) -> i32 {
        let mut cx = x;
        for c in s.chars() {
            if c.is_control() {
                continue;
            }
            cx += self.glyph(fonts, c, bold, cx, y, fg, clip);
            if cx >= clip.x + clip.w {
                break;
            }
        }
        cx - x
    }

    fn text_centered(&mut self, fonts: &mut Fonts, s: &str, y: i32, fg: u32, bold: bool, area: Rect) {
        let tw = fonts.measure(s, bold);
        let tx = area.x + ((area.w - tw) / 2).max(4);
        self.text(fonts, s, tx, y, fg, bold, area);
    }

    fn button(&mut self, fonts: &mut Fonts, hits: &mut HitMap, r: Rect, label: &str, bg: u32, fg: u32, border: u32, bold: bool, action: HitAction) {
        self.rect(r, bg);
        self.frame(r, 1, border);
        let tw = fonts.measure(label, bold);
        let tx = r.x + ((r.w - tw) / 2).max(4);
        let ty = r.y + ((r.h - fonts.line_h as i32) / 2).max(1);
        self.text(fonts, label, tx, ty, fg, bold, r);
        hits.items.push((r, action));
    }
}

pub fn render(buf: &mut [u32], w: usize, h: usize, fonts: &mut Fonts, state: &mut MainState, mouse: (i32, i32)) -> HitMap {
    let mut c = Canvas { buf, w, h };
    c.rect(Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, BG);
    let mut hits = HitMap::default();
    if state.intro.active() {
        draw_intro(&mut c, fonts, &mut hits, state);
        return hits;
    }

    let wi = w as i32;
    let hi = h as i32;
    let lh = fonts.line_h as i32;
    let pad = 12;

    // Header bar with Operations Compass emblem, live status pulse, and day summary
    let head = Rect { x: 0, y: 0, w: wi, h: 48 };
    c.rect(head, CHROME);
    c.rect(Rect { x: 0, y: head.h - 1, w: wi, h: 1 }, BORDER);

    c.pixel_grid(COMPASS_24, pad, 12, 1);

    let bx = pad + 32;
    let badge = Rect { x: bx, y: 11, w: fonts.measure("AZARO ZWAKE MAIN", true) + 18, h: 26 };
    c.rect(badge, YELLOW);
    c.text(fonts, "AZARO ZWAKE MAIN", badge.x + 9, badge.y + (badge.h - lh) / 2, BG, true, badge);

    // Right-side header controls (from right edge inward)
    let mut rx = wi - pad;
    if state.rema_exe.is_some() {
        let lbl = "Rema UI";
        let bw = fonts.measure(lbl, true) + 18;
        rx -= bw;
        let br = Rect { x: rx, y: 11, w: bw, h: 26 };
        let bg = if br.contains(mouse.0, mouse.1) { HOVER } else { SURFACE };
        c.button(fonts, &mut hits, br, lbl, bg, AQUA, AQUA, true, HitAction::OpenRemaUi);
        rx -= 8;
    }

    let cal_lbl = if state.cal_syncing { "Syncing..." } else { "Sync Cal" };
    let cw = fonts.measure(cal_lbl, false) + 16;
    rx -= cw;
    let cr = Rect { x: rx, y: 11, w: cw, h: 26 };
    let cbg = if cr.contains(mouse.0, mouse.1) { HOVER } else { SURFACE };
    c.button(fonts, &mut hits, cr, cal_lbl, cbg, FG, BORDER, false, HitAction::SyncCal);
    rx -= 8;

    let timer_lbl = format!("{} {}", state.timer.display(), if state.timer.running { "PAUSE" } else { "START" });
    let tw = fonts.measure(&timer_lbl, true) + 18;
    rx -= tw;
    let tr = Rect { x: rx, y: 11, w: tw, h: 26 };
    let (tbg, tfg, tbr) = if state.timer.running { (SURFACE_ALT, GREEN, GREEN) } else { (SURFACE, YELLOW, BORDER) };
    c.button(fonts, &mut hits, tr, &timer_lbl, tbg, tfg, tbr, true, HitAction::TimerToggle);

    if state.rema_turn.is_some() || !state.room_jobs.is_empty() {
        let sw = fonts.measure("Stop", true) + 16;
        rx -= sw + 8;
        let sr = Rect { x: rx, y: 11, w: sw, h: 26 };
        c.button(fonts, &mut hits, sr, "Stop", SURFACE, RED, RED, true, HitAction::StopActive);
    }

    // Live status dot + status line + compact plan counter pill
    let hx = badge.x + badge.w + 12;
    let status_max_w = (rx - hx - 12).max(40);
    let dot_col = if state.gate.is_some() {
        YELLOW
    } else if state.rema_turn.is_some() || !state.room_jobs.is_empty() {
        AQUA
    } else if state.timer.running {
        GREEN
    } else {
        DIM
    };
    c.rect(Rect { x: hx, y: 20, w: 7, h: 7 }, dot_col);
    let status_clip = Rect { x: hx + 14, y: 0, w: (status_max_w - 14).max(20), h: head.h };
    let status_col = if state.gate.is_some() {
        YELLOW
    } else if state.rema_turn.is_some() || !state.room_jobs.is_empty() {
        AQUA
    } else {
        MUTED
    };
    let status_w = c.text(fonts, &state.status_line, hx + 14, (head.h - lh) / 2, status_col, false, status_clip);
    let (rem_plans, total_plans) = state.today_plan_counts();
    let pill_txt = if total_plans == 0 {
        format!("{} tasks", state.open_task_count())
    } else {
        format!("Plans {}/{} left", rem_plans, total_plans)
    };
    let pill_w = fonts.measure(&pill_txt, false) + 14;
    let pill_x = hx + 14 + status_w + 12;
    if pill_x + pill_w < rx - 8 {
        let pr = Rect { x: pill_x, y: 13, w: pill_w, h: 22 };
        c.rect(pr, SURFACE);
        c.frame(pr, 1, BORDER);
        c.text(fonts, &pill_txt, pr.x + 7, pr.y + (pr.h - lh) / 2, AQUA, false, pr);
    }

    let body_y = head.h + 8;
    let body_h = (hi - body_y - 8).max(120);
    let left_w = if wi >= 900 { (wi * 52) / 100 } else { (wi * 50) / 100 };
    let left_r = Rect { x: pad, y: body_y, w: (left_w - pad - 6).max(200), h: body_h };
    let right_x = left_r.x + left_r.w + 10;
    let right_r = Rect { x: right_x, y: body_y, w: (wi - right_x - pad).max(220), h: body_h };

    draw_chat_pane(&mut c, fonts, &mut hits, state, left_r, mouse);
    draw_board_pane(&mut c, fonts, &mut hits, state, right_r, mouse);
    hits
}

fn draw_intro(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState) {
    let wi = c.w as i32;
    let hi = c.h as i32;
    let lh = fonts.line_h as i32;
    let full = Rect { x: 0, y: 0, w: wi, h: hi };
    hits.items.push((full, HitAction::AdvanceIntro));

    let rise = state.intro.rise;
    let time = state.intro.elapsed;

    // Idea 2: Ocean color palette vertical fade gradient + subtle drifting pixel confetti dust
    let ocean_stops: [u32; 4] = [0x010409, 0x041B26, 0x073444, 0x02121A];
    let bg_fade = (0.35 + 0.65 * rise).clamp(0.0, 1.0);
    for y in 0..hi {
        let at = (y as f32 / hi.max(1) as f32) * (ocean_stops.len() - 1) as f32;
        let idx = (at as usize).min(ocean_stops.len() - 2);
        let base = mix_rgb(ocean_stops[idx], ocean_stops[idx + 1], at - idx as f32);
        let col = mix_rgb(BG, base, bg_fade);
        c.rect(Rect { x: 0, y, w: wi, h: 1 }, col);
    }

    // Subtle drifting ocean dust pixels
    let step = 28;
    for gy in (12..hi).step_by(step) {
        for gx in (14..wi).step_by(step) {
            let h = (gx as u32).wrapping_mul(374761393) ^ (gy as u32).wrapping_mul(668265263);
            if h % 11 != 0 {
                continue;
            }
            let drift_y = ((gy as f32 + time * (16.0 + (h % 19) as f32)) % hi as f32) as i32;
            let tint = if h % 2 == 0 { AQUA_DARK } else { YELLOW_DARK };
            let col = mix_rgb(0x041B26, tint, 0.35 + 0.35 * ((time * 2.0 + (h % 7) as f32).sin() * 0.5 + 0.5));
            c.rect(Rect { x: gx, y: drift_y, w: 3, h: 3 }, col);
        }
    }

    // Pixel splash logo: individual pixels rain down from the top like confetti, then flash cleanly
    let scale = if hi >= 680 { 4 } else { 3 };
    let (gw, gh) = grid_dims(COMPASS_32);
    let logo_w = gw * scale;
    let logo_h = gh * scale;
    let logo_x = (wi - logo_w) / 2;
    let logo_y = ((hi as f32 * 0.16) as i32).max(28);

    let flash = if rise >= 0.84 {
        let f = 1.0 - ((rise - 0.84) / 0.16).clamp(0.0, 1.0);
        f * 0.65
    } else {
        0.0
    };

    if rise >= 0.88 {
        let frame_t = ((rise - 0.88) / 0.12).clamp(0.0, 1.0);
        let pedestal = Rect { x: logo_x - 10, y: logo_y - 10, w: logo_w + 20, h: logo_h + 20 };
        c.frame(pedestal, 1, mix_rgb(0x041B26, AQUA_DARK, frame_t));
        c.corners(pedestal, 12, mix_rgb(0x041B26, YELLOW, frame_t));
    }

    for (ry, line) in COMPASS_32.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        for (rx, ch) in line.bytes().enumerate() {
            let Some(base_col) = logo_pixel_color(ch) else { continue };
            if ch == b'K' {
                continue;
            }
            let target_x = logo_x + rx as i32 * scale;
            let target_y = logo_y + ry as i32 * scale;
            let hash = (rx as u32 * 73856093) ^ (ry as u32 * 19349663);
            let delay = ((hash % 45) as f32) / 100.0; // 0.00..0.44
            let p = ((rise - delay) / 0.48).clamp(0.0, 1.0);
            if p <= 0.0 {
                continue;
            }
            let ease = 1.0 - (1.0 - p).powi(3);
            let start_y = -scale - ((hash % 90) as i32);
            let sway = ((1.0 - ease) * ((hash % 36) as f32 - 18.0) * (p * 5.0).cos()).round() as i32;
            let cur_x = target_x + sway;
            let cur_y = (start_y as f32 + (target_y - start_y) as f32 * ease).round() as i32;
            let col = if flash > 0.0 { mix_rgb(base_col, FG, flash) } else { base_col };
            c.rect(Rect { x: cur_x, y: cur_y, w: scale, h: scale }, col);
        }
    }

    // Centered title, time-based greeting, brief card, and soft blinking prompt
    let mut y = logo_y + logo_h + 24;
    let badge_lbl = "AZARO ZWAKE MAIN";
    let bw = fonts.measure(badge_lbl, true) + 26;
    let br = Rect { x: (wi - bw) / 2, y, w: bw, h: 28 };
    c.rect(br, YELLOW);
    c.text(fonts, badge_lbl, br.x + 13, br.y + (br.h - lh) / 2, BG, true, br);
    y += br.h + 10;

    let greeting = format!("{}, Eng.Awni", time_of_day_greeting(local_hour()));
    c.text_centered(fonts, &greeting, y, FG, true, full);
    y += lh + 6;
    c.text_centered(fonts, "ROOM OF OPERATIONS", y, AQUA, true, full);
    y += lh + 14;

    let (rem_plans, total_plans) = state.today_plan_counts();
    let open_tasks = state.open_task_count();
    let rooms = state.desk.rooms.len();
    let plan_part = if total_plans == 0 {
        "No plans scheduled today".to_string()
    } else {
        format!("{rem_plans} of {total_plans} plans left today")
    };
    let brief = format!("{plan_part}  ·  {open_tasks} open tasks  ·  {rooms} rooms");
    let card_w = (fonts.measure(&brief, false) + 48).clamp(320, wi - 48);
    let card_h = if state.show_rema_panel() { lh * 2 + 24 } else { lh + 18 };
    let card = Rect { x: (wi - card_w) / 2, y, w: card_w, h: card_h };
    c.rect(card, SURFACE);
    c.frame(card, 1, AQUA_DARK);
    c.rect(Rect { x: card.x, y: card.y, w: 3, h: card.h }, YELLOW);
    c.text_centered(fonts, &brief, card.y + 9, FG, false, card);
    if state.show_rema_panel() {
        c.text_centered(fonts, "Azaro Rema is installed and live beside chat", card.y + 9 + lh + 4, AQUA, false, card);
    }

    let prompt_y = (hi - lh - 20).max(card.y + card.h + 16);
    if rise < 0.98 {
        c.text_centered(fonts, "Press Enter or click to skip", prompt_y, MUTED, false, full);
    } else if ((time * 2.0) as u32).is_multiple_of(2) {
        c.text_centered(fonts, "Enter to Continue", prompt_y, YELLOW, true, full);
    }
}

fn mood_accent(mood: RemaMood) -> u32 {
    match mood {
        RemaMood::Calm | RemaMood::Thinking | RemaMood::Talking => AQUA,
        RemaMood::Happy => GREEN,
        RemaMood::Worried => RED,
        RemaMood::NeedsYou => YELLOW,
    }
}

fn draw_chat_pane(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &mut MainState, area: Rect, mouse: (i32, i32)) {
    c.rect(area, CHROME);
    c.frame(area, 1, BORDER);
    c.corners(area, 8, AQUA_DARK);
    let lh = fonts.line_h as i32;

    // Input box at bottom (full pane width so typing is never squeezed)
    let input_wrapped = fonts.wrap(&state.input, area.w - 110, false);
    let input_lines = input_wrapped.len().clamp(1, 5) as i32;
    let input_h = input_lines * lh + 18;
    let input_box = Rect { x: area.x + 8, y: area.y + area.h - input_h - 8, w: area.w - 16, h: input_h };

    // Pending approval / question banner above quick chips & input
    let chip_h = 28;
    let gate_h = if state.gate.is_some() { 74 } else { 0 };
    let gate_box = Rect { x: area.x + 8, y: input_box.y - chip_h - gate_h - if gate_h > 0 { 12 } else { 6 }, w: area.w - 16, h: gate_h };
    let chip_y = input_box.y - chip_h - 4;

    let title_r = Rect { x: area.x + 12, y: area.y + 8, w: area.w - 24, h: lh + 6 };
    let show_rema = state.show_rema_panel();
    let rem_label = if state.rema_turn.is_some() {
        "REMA · WORKING..."
    } else if show_rema {
        "REMA · LIVE DESK"
    } else {
        "REMA · OPERATIONS CHAT"
    };
    c.text(fonts, rem_label, title_r.x, title_r.y + 2, AQUA, true, title_r);

    let feed_top = title_r.y + title_r.h + 6;
    let feed_bottom = if gate_h > 0 { gate_box.y - 6 } else { chip_y - 6 };
    let body_h = (feed_bottom - feed_top).max(40);

    let feed = if show_rema {
        let stage_w = if area.w >= 480 { 164 } else { 114 };
        let stage = Rect { x: area.x + 8, y: feed_top, w: stage_w, h: body_h };
        draw_rema_stage(c, fonts, hits, state, stage, lh, mouse);
        Rect {
            x: stage.x + stage.w + 8,
            y: feed_top,
            w: (area.w - 16 - stage_w - 8).max(160),
            h: body_h,
        }
    } else {
        Rect { x: area.x + 8, y: feed_top, w: area.w - 16, h: body_h }
    };

    hits.chat_rect = feed;
    c.rect(feed, BG);
    c.frame(feed, 1, BORDER);

    // Pre-build visual message blocks bottom-up
    let wrap_w = (feed.w - 28).max(80);
    let mut blocks: Vec<(MsgRole, String, Vec<String>)> = state
        .chat
        .iter()
        .map(|m| (m.role, m.sender.clone(), fonts.wrap(&m.text, wrap_w, false)))
        .collect();
    if let Some(turn) = &state.rema_turn {
        let preview = if turn.draft.trim().is_empty() {
            format!("[{}]", turn.activity)
        } else {
            turn.draft.clone()
        };
        blocks.push((MsgRole::Rema, "Rema (live)".into(), fonts.wrap(&preview, wrap_w, false)));
    }

    let mut y = feed.y + feed.h - 8 + (state.chat_scroll as i32 * lh);
    for (role, sender, lines) in blocks.into_iter().rev() {
        let card_h = (lines.len() as i32 + 1) * lh + 14;
        y -= card_h + 6;
        if y + card_h < feed.y {
            break;
        }
        if y >= feed.y + feed.h {
            continue;
        }
        let card = Rect { x: feed.x + 6, y, w: feed.w - 12, h: card_h };
        let (bg, accent) = match role {
            MsgRole::You => (SURFACE_ALT, YELLOW),
            MsgRole::Rema => (SURFACE, AQUA),
            MsgRole::System => (CHROME, MUTED),
        };
        let draw_r = Rect {
            x: card.x,
            y: card.y.max(feed.y + 1),
            w: card.w,
            h: (card.y + card.h).min(feed.y + feed.h - 1) - card.y.max(feed.y + 1),
        };
        if draw_r.h <= 0 {
            continue;
        }
        c.rect(draw_r, bg);
        c.frame(draw_r, 1, BORDER);
        c.rect(Rect { x: draw_r.x, y: draw_r.y, w: 3, h: draw_r.h }, accent);
        let clip = Rect { x: feed.x + 1, y: feed.y + 1, w: feed.w - 2, h: feed.h - 2 };
        c.text(fonts, &sender, card.x + 10, card.y + 5, accent, true, clip);
        for (i, line) in lines.iter().enumerate() {
            let ly = card.y + 5 + (i as i32 + 1) * lh;
            c.text(fonts, line, card.x + 10, ly, FG, false, clip);
        }
    }

    if let Some(gate) = &state.gate {
        c.rect(gate_box, SURFACE_ALT);
        c.frame(gate_box, 1, YELLOW);
        let (hdr, body) = match gate {
            PendingGate::Approval { room, who, name, details, .. } => {
                let d = details.first().map(String::as_str).unwrap_or("");
                (format!("{room} ({who}) asks permission: {name}"), d.to_string())
            }
            PendingGate::Product { room, who, question, .. } => (format!("{room} ({who}) asks:"), question.clone()),
        };
        c.text(fonts, &hdr, gate_box.x + 10, gate_box.y + 6, YELLOW, true, gate_box);
        c.text(fonts, &body, gate_box.x + 10, gate_box.y + 6 + lh + 2, FG, false, Rect { w: gate_box.w - 170, ..gate_box });
        let allow_r = Rect { x: gate_box.x + gate_box.w - 148, y: gate_box.y + 22, w: 64, h: 28 };
        let deny_r = Rect { x: gate_box.x + gate_box.w - 76, y: gate_box.y + 22, w: 64, h: 28 };
        c.button(fonts, hits, allow_r, "Allow", YELLOW, BG, YELLOW, true, HitAction::GateAllow);
        c.button(fonts, hits, deny_r, "Deny", SURFACE, RED, RED, true, HitAction::GateDeny);
    }

    // Quick-action chips right above the chat input
    let mut cx = area.x + 8;
    let chips: [(&str, HitAction); 4] = [
        ("Plan Today", HitAction::AskRemaPreset(format!("Organize my plan for {} and this week.", state.selected_date))),
        ("Study", HitAction::AskRemaPreset("Prepare a focused study session from my study items.".into())),
        ("Check Tasks", HitAction::AskRemaPreset("Review my open tasks and reminders and highlight priorities.".into())),
        ("+ Room", HitAction::StartInline(InlineKind::Room)),
    ];
    for (lbl, act) in chips {
        let cw = fonts.measure(lbl, false) + 14;
        if cx + cw < area.x + area.w - 8 {
            let cr = Rect { x: cx, y: chip_y, w: cw, h: 22 };
            let bg = if cr.contains(mouse.0, mouse.1) { HOVER } else { SURFACE };
            c.button(fonts, hits, cr, lbl, bg, AQUA, BORDER, false, act);
        }
        cx += cw + 6;
    }

    c.rect(input_box, SURFACE);
    c.frame(input_box, 1, if state.draft.is_none() { AQUA } else { BORDER });
    let send_r = Rect { x: input_box.x + input_box.w - 76, y: input_box.y + 6, w: 68, h: input_box.h - 12 };
    let text_clip = Rect { x: input_box.x + 8, y: input_box.y + 6, w: input_box.w - 92, h: input_box.h - 12 };
    if state.input.is_empty() {
        let ph = if state.gate.is_some() { "Type a reply or click Allow/Deny..." } else { "Ask Rema to plan, study, check tasks, or run a room..." };
        c.text(fonts, ph, text_clip.x, text_clip.y + 2, DIM, false, text_clip);
    } else {
        for (i, line) in input_wrapped.iter().rev().take(5).collect::<Vec<_>>().into_iter().rev().enumerate() {
            c.text(fonts, line, text_clip.x, text_clip.y + i as i32 * lh, FG, false, text_clip);
        }
    }
    let sbg = if send_r.contains(mouse.0, mouse.1) { YELLOW } else { SURFACE_ALT };
    let sfg = if send_r.contains(mouse.0, mouse.1) { BG } else { YELLOW };
    c.button(fonts, hits, send_r, "Send", sbg, sfg, YELLOW, true, HitAction::SendInput);
}

fn draw_rema_stage(
    c: &mut Canvas,
    fonts: &mut Fonts,
    hits: &mut HitMap,
    state: &mut MainState,
    stage: Rect,
    lh: i32,
    mouse: (i32, i32),
) {
    let mood = state.rema_anim.mood;
    let accent = mood_accent(mood);
    let hovered = stage.contains(mouse.0, mouse.1);

    c.rect(stage, BG);
    // Subtle horizon atmosphere glow behind Rema matching her current state
    let glow_h = (stage.h / 2).max(40);
    let glow_y = stage.y + stage.h - glow_h;
    for row in 0..glow_h {
        let t = row as f32 / glow_h as f32;
        let band_col = mix_rgb(BG, accent, t * 0.14);
        c.rect(Rect { x: stage.x + 1, y: glow_y + row, w: stage.w - 2, h: 1 }, band_col);
    }
    c.frame(stage, 1, if hovered { YELLOW } else { BORDER });
    c.corners(stage, 8, accent);

    // Reserve footer strip for mood badge inside the stage
    let footer_h = lh + 10;
    let sprite_area = Rect {
        x: stage.x + 4,
        y: stage.y + 6,
        w: stage.w - 8,
        h: (stage.h - footer_h - 10).max(40),
    };

    let blink = state.rema_anim.blink();
    let mouth_open = state.rema_anim.mouth_open();
    let bob = state.rema_anim.bob_px();
    let look = state.rema_look.clone();

    if let Some(pm) = state.rema_assets.composite(mood, blink, mouth_open, &look) {
        let aspect = SPRITE_W as f32 / SPRITE_H as f32;
        let max_w = sprite_area.w as f32;
        let max_h = sprite_area.h as f32;
        let mut draw_h = max_h;
        let mut draw_w = draw_h * aspect;
        if draw_w > max_w {
            draw_w = max_w;
            draw_h = draw_w / aspect;
        }
        let dw = draw_w.round() as i32;
        let dh = draw_h.round() as i32;
        let dx = sprite_area.x + (sprite_area.w - dw) / 2;
        let dy = sprite_area.y + (sprite_area.h - dh) + bob;
        blit_pixmap_fit(
            c.buf,
            c.w,
            c.h,
            pm,
            (dx, dy, dw, dh),
            (sprite_area.x, sprite_area.y, sprite_area.w, sprite_area.h),
        );
    }

    let badge = Rect { x: stage.x + 6, y: stage.y + stage.h - footer_h - 4, w: stage.w - 12, h: footer_h };
    c.rect(badge, SURFACE);
    c.frame(badge, 1, accent);
    c.rect(Rect { x: badge.x + 6, y: badge.y + (badge.h - 6) / 2, w: 6, h: 6 }, accent);
    c.text(
        fonts,
        mood.label(),
        badge.x + 16,
        badge.y + (badge.h - lh) / 2,
        accent,
        true,
        Rect { x: badge.x + 14, w: badge.w - 18, ..badge },
    );

    hits.items.push((stage, HitAction::OpenRemaUi));
}

fn draw_board_pane(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32)) {
    c.rect(area, CHROME);
    c.frame(area, 1, BORDER);
    c.corners(area, 8, YELLOW_DARK);
    let lh = fonts.line_h as i32;

    // Tab strip
    let mut tx = area.x + 8;
    let ty = area.y + 8;
    for tab in BoardTab::ALL {
        let lbl = tab.label();
        let tw = fonts.measure(lbl, state.tab == tab) + 16;
        let tr = Rect { x: tx, y: ty, w: tw, h: 26 };
        let active = state.tab == tab;
        let bg = if active { YELLOW } else if tr.contains(mouse.0, mouse.1) { HOVER } else { SURFACE };
        let fg = if active { BG } else { FG };
        c.button(fonts, hits, tr, lbl, bg, fg, if active { YELLOW } else { BORDER }, active, HitAction::SelectTab(tab));
        tx += tw + 6;
    }

    // Inline draft bar if editing a new entry
    let draft_h = if state.draft.is_some() { 54 } else { 0 };
    let content_top = ty + 34;
    let content = Rect {
        x: area.x + 8,
        y: content_top,
        w: area.w - 16,
        h: (area.y + area.h - content_top - draft_h - 8).max(40),
    };
    hits.board_rect = content;
    c.rect(content, BG);
    c.frame(content, 1, BORDER);

    match state.tab {
        BoardTab::Today => draw_today_tab(c, fonts, hits, state, content, mouse, lh),
        BoardTab::Tasks => draw_tasks_tab(c, fonts, hits, state, content, mouse, lh),
        BoardTab::Study => draw_study_tab(c, fonts, hits, state, content, mouse, lh),
        BoardTab::Rooms => draw_rooms_tab(c, fonts, hits, state, content, mouse, lh),
        BoardTab::More => draw_more_tab(c, fonts, hits, state, content, lh),
    }

    if let Some(draft) = &state.draft {
        let dr = Rect { x: area.x + 8, y: content.y + content.h + 6, w: area.w - 16, h: 46 };
        c.rect(dr, SURFACE_ALT);
        c.frame(dr, 1, YELLOW);
        c.text(fonts, draft.kind.hint(), dr.x + 8, dr.y + 4, MUTED, false, dr);
        let box_clip = Rect { x: dr.x + 8, y: dr.y + 22, w: dr.w - 134, h: lh + 4 };
        c.text(fonts, &draft.text, box_clip.x, box_clip.y, FG, false, box_clip);
        let add_r = Rect { x: dr.x + dr.w - 118, y: dr.y + 10, w: 54, h: 26 };
        let can_r = Rect { x: dr.x + dr.w - 58, y: dr.y + 10, w: 50, h: 26 };
        c.button(fonts, hits, add_r, "Add", YELLOW, BG, YELLOW, true, HitAction::SubmitInline);
        c.button(fonts, hits, can_r, "Esc", SURFACE, MUTED, BORDER, false, HitAction::CancelInline);
    }
}

fn draw_today_tab(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32), lh: i32) {
    let mut y = area.y + 8 - (state.board_scroll as i32 * lh);
    let clip = Rect { x: area.x + 2, y: area.y + 2, w: area.w - 4, h: area.h - 4 };
    let today = rema::today_ymd();

    // Month header + quick Ask Rema button
    let mh = format!("{} {}", rema::month_name(state.cal_month), state.cal_year);
    if y >= area.y - 24 && y < area.y + area.h {
        c.button(fonts, hits, Rect { x: area.x + 8, y, w: 26, h: 22 }, "<", SURFACE, FG, BORDER, true, HitAction::PrevMonth);
        c.text(fonts, &mh, area.x + 42, y + 2, YELLOW, true, clip);
        c.button(fonts, hits, Rect { x: area.x + 170, y, w: 26, h: 22 }, ">", SURFACE, FG, BORDER, true, HitAction::NextMonth);
        let ask_r = Rect { x: area.x + area.w - 148, y, w: 140, h: 22 };
        c.button(
            fonts,
            hits,
            ask_r,
            "Plan Day & Week",
            SURFACE_ALT,
            AQUA,
            AQUA,
            true,
            HitAction::AskRemaPreset(format!("Prepare my plan for {} and this week based on my tasks, calendar, and reminders.", state.selected_date)),
        );
    }
    y += 28;

    // 7-column calendar grid
    let (first_wd, days) = rema::month_meta(state.cal_year, state.cal_month);
    let cell_w = ((area.w - 20) / 7).max(26);
    let days_hdr = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
    if y >= area.y - lh && y < area.y + area.h {
        for (i, d) in days_hdr.iter().enumerate() {
            c.text(fonts, d, area.x + 12 + i as i32 * cell_w, y, MUTED, false, clip);
        }
    }
    y += lh + 4;
    let mut col = first_wd as i32;
    for day in 1..=days {
        let ymd = format!("{:04}-{:02}-{:02}", state.cal_year, state.cal_month, day);
        let cell = Rect { x: area.x + 10 + col * cell_w, y, w: cell_w - 4, h: 22 };
        if cell.y + cell.h > area.y && cell.y < area.y + area.h {
            let selected = ymd == state.selected_date;
            let is_today = ymd == today;
            let active = state.desk.has_day_activity(&ymd);
            let bg = if selected { YELLOW } else if is_today { SURFACE_ALT } else if cell.contains(mouse.0, mouse.1) { HOVER } else { SURFACE };
            let fg = if selected { BG } else if is_today { YELLOW } else if active { AQUA } else { FG };
            let lbl = if active && !selected { format!("{day}*") } else { format!("{day}") };
            c.button(fonts, hits, cell, &lbl, bg, fg, if is_today { YELLOW } else { BORDER }, selected || is_today, HitAction::SelectDay(day));
        }
        col += 1;
        if col == 7 {
            col = 0;
            y += 25;
        }
    }
    if col > 0 {
        y += 28;
    }

    // Selected day events & day plan with completion bar
    y += 4;
    y = draw_section_hdr(c, fonts, hits, area, clip, y, &format!("Day Plan ({})", state.selected_date), "+ Plan", InlineKind::DayPlan, lh);
    let day_total = state.desk.plans.iter().filter(|p| p.date == state.selected_date).count();
    if day_total > 0 {
        let day_done = state.desk.plans.iter().filter(|p| p.date == state.selected_date && p.done).count();
        let bar = Rect { x: area.x + 10, y, w: area.w - 20, h: 5 };
        if bar.y + bar.h > area.y && bar.y < area.y + area.h {
            c.rect(bar, SURFACE_ALT);
            let fill = ((bar.w as f32) * (day_done as f32 / day_total as f32)).round() as i32;
            c.rect(Rect { w: fill, ..bar }, if day_done == day_total { GREEN } else { YELLOW });
        }
        y += 10;
    }
    let mut any_plan = false;
    for (idx, p) in state.desk.plans.iter().enumerate() {
        if p.date != state.selected_date {
            continue;
        }
        any_plan = true;
        let lbl = if p.slot.is_empty() { p.text.clone() } else { format!("{} · {}", p.slot, p.text) };
        y = draw_check_row(c, fonts, hits, area, clip, y, p.done, &lbl, HitAction::TogglePlan(idx), HitAction::DeletePlan(idx), lh, mouse);
    }
    if !any_plan {
        y = draw_empty_line(c, fonts, clip, area.x + 12, y, "No day plan items yet.", lh);
    }

    y += 6;
    y = draw_section_hdr(c, fonts, hits, area, clip, y, &format!("Calendar ({})", state.selected_date), "+ Event", InlineKind::Event, lh);
    let mut any_ev = false;
    for (idx, ev) in state.desk.events.iter().enumerate() {
        if ev.date != state.selected_date {
            continue;
        }
        any_ev = true;
        let lbl = format!("{} {} ({})", ev.time, ev.title, ev.source);
        if y >= area.y - lh && y < area.y + area.h {
            c.text(fonts, &lbl, area.x + 12, y + 2, AQUA, false, Rect { w: area.w - 44, ..clip });
            if ev.source == "Main" || ev.source.is_empty() {
                c.button(fonts, hits, Rect { x: area.x + area.w - 28, y, w: 20, h: 20 }, "x", SURFACE, MUTED, BORDER, false, HitAction::DeleteEvent(idx));
            }
        }
        y += lh + 6;
    }
    if !any_ev {
        y = draw_empty_line(c, fonts, clip, area.x + 12, y, "No events for this day.", lh);
    }

    y += 6;
    y = draw_section_hdr(c, fonts, hits, area, clip, y, "Week Plan", "+ Goal", InlineKind::WeekGoal, lh);
    if state.desk.week_goals.is_empty() {
        draw_empty_line(c, fonts, clip, area.x + 12, y, "No weekly goals yet.", lh);
    } else {
        for (idx, g) in state.desk.week_goals.iter().enumerate() {
            y = draw_check_row(c, fonts, hits, area, clip, y, g.done, &g.text, HitAction::ToggleWeek(idx), HitAction::DeleteWeek(idx), lh, mouse);
        }
    }
}

fn draw_tasks_tab(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32), lh: i32) {
    let mut y = area.y + 8 - (state.board_scroll as i32 * lh);
    let clip = Rect { x: area.x + 2, y: area.y + 2, w: area.w - 4, h: area.h - 4 };

    y = draw_section_hdr(c, fonts, hits, area, clip, y, "Tasks (click badge to cycle)", "+ Task", InlineKind::Task, lh);
    if state.desk.tasks.is_empty() {
        y = draw_empty_line(c, fonts, clip, area.x + 12, y, "No tasks yet.", lh);
    } else {
        for (idx, t) in state.desk.tasks.iter().enumerate() {
            let row = Rect { x: area.x + 8, y, w: area.w - 16, h: lh + 8 };
            if row.y + row.h > area.y && row.y < area.y + area.h {
                let bg = if row.contains(mouse.0, mouse.1) { HOVER } else { SURFACE };
                c.rect(row, bg);
                let col = match t.state {
                    TaskState::Empty => FG,
                    TaskState::Half => YELLOW,
                    TaskState::Done => GREEN,
                    TaskState::Removed => DIM,
                };
                let badge_r = Rect { x: row.x + 4, y: row.y + 2, w: 30, h: row.h - 4 };
                c.button(fonts, hits, badge_r, t.state.badge(), SURFACE_ALT, col, BORDER, true, HitAction::CycleTask(idx));
                let txt = if t.note.is_empty() { t.text.clone() } else { format!("{} · {}", t.text, t.note) };
                c.text(fonts, &txt, badge_r.x + 36, row.y + 4, col, false, Rect { w: row.w - 72, ..clip });
                c.button(fonts, hits, Rect { x: row.x + row.w - 24, y: row.y + 2, w: 20, h: 20 }, "x", SURFACE, MUTED, BORDER, false, HitAction::DeleteTask(idx));
            }
            y += lh + 10;
        }
    }

    y += 10;
    y = draw_section_hdr(c, fonts, hits, area, clip, y, "Reminders", "+ Remind", InlineKind::Reminder, lh);
    if state.desk.reminders.is_empty() {
        draw_empty_line(c, fonts, clip, area.x + 12, y, "No reminders yet.", lh);
    } else {
        for (idx, r) in state.desk.reminders.iter().enumerate() {
            let lbl = if r.when.is_empty() { r.text.clone() } else { format!("[{}] {}", r.when, r.text) };
            y = draw_check_row(c, fonts, hits, area, clip, y, r.done, &lbl, HitAction::ToggleReminder(idx), HitAction::DeleteReminder(idx), lh, mouse);
        }
    }
}

fn draw_study_tab(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32), lh: i32) {
    let mut y = area.y + 8 - (state.board_scroll as i32 * lh);
    let clip = Rect { x: area.x + 2, y: area.y + 2, w: area.w - 4, h: area.h - 4 };

    // Focus timer card with live progress bar
    let card = Rect { x: area.x + 8, y, w: area.w - 16, h: 84 };
    if card.y + card.h > area.y && card.y < area.y + area.h {
        c.rect(card, SURFACE);
        c.frame(card, 1, if state.timer.running { GREEN } else { BORDER });
        c.text(fonts, &format!("Focus Timer  {}", state.timer.display()), card.x + 12, card.y + 8, if state.timer.running { GREEN } else { YELLOW }, true, clip);

        let bar_bg = Rect { x: card.x + 12, y: card.y + 30, w: card.w - 24, h: 6 };
        c.rect(bar_bg, BG);
        if state.timer.total_secs > 0 {
            let frac = (state.timer.remaining as f32 / state.timer.total_secs as f32).clamp(0.0, 1.0);
            let fill_w = (bar_bg.w as f32 * frac).round() as i32;
            c.rect(Rect { w: fill_w, ..bar_bg }, if state.timer.running { GREEN } else { AQUA });
        }

        let mut bx = card.x + 12;
        let by = card.y + 46;
        let toggle_lbl = if state.timer.running { "Pause" } else { "Start" };
        c.button(fonts, hits, Rect { x: bx, y: by, w: 58, h: 24 }, toggle_lbl, YELLOW, BG, YELLOW, true, HitAction::TimerToggle);
        bx += 64;
        c.button(fonts, hits, Rect { x: bx, y: by, w: 54, h: 24 }, "Reset", SURFACE_ALT, FG, BORDER, false, HitAction::TimerReset);
        bx += 62;
        for mins in [15u64, 25, 45, 60] {
            if bx + 42 < card.x + card.w - 6 {
                c.button(fonts, hits, Rect { x: bx, y: by, w: 42, h: 24 }, &format!("{mins}m"), SURFACE_ALT, AQUA, BORDER, false, HitAction::TimerPreset(mins));
            }
            bx += 48;
        }
    }
    y += 94;

    y = draw_section_hdr(c, fonts, hits, area, clip, y, "Study Topics & Notes", "+ Study", InlineKind::Study, lh);
    if y >= area.y - 24 && y < area.y + area.h {
        c.button(
            fonts,
            hits,
            Rect { x: area.x + 10, y, w: 164, h: 22 },
            "Ask Rema: Study Plan",
            SURFACE_ALT,
            AQUA,
            AQUA,
            true,
            HitAction::AskRemaPreset("Help me prepare a study plan for my active study topics and upcoming exams.".into()),
        );
    }
    y += 28;

    if state.desk.study_items.is_empty() {
        draw_empty_line(c, fonts, clip, area.x + 12, y, "No study topics yet. Click + Study to add one.", lh);
    } else {
        for (idx, s) in state.desk.study_items.iter().enumerate() {
            let lbl = match (s.room.is_empty(), s.notes.is_empty()) {
                (true, true) => s.topic.clone(),
                (false, true) => format!("{} [{}]", s.topic, s.room),
                (true, false) => format!("{} · {}", s.topic, s.notes),
                (false, false) => format!("{} [{}] · {}", s.topic, s.room, s.notes),
            };
            y = draw_check_row(c, fonts, hits, area, clip, y, s.done, &lbl, HitAction::ToggleStudy(idx), HitAction::DeleteStudy(idx), lh, mouse);
        }
    }
}

fn draw_rooms_tab(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32), lh: i32) {
    let mut y = area.y + 8 - (state.board_scroll as i32 * lh);
    let clip = Rect { x: area.x + 2, y: area.y + 2, w: area.w - 4, h: area.h - 4 };

    y = draw_section_hdr(c, fonts, hits, area, clip, y, "Project Rooms (Delegate or Open)", "+ Room", InlineKind::Room, lh);
    if state.desk.rooms.is_empty() {
        y = draw_empty_line(c, fonts, clip, area.x + 12, y, "No rooms yet. Click + Room (name => folder).", lh);
    } else {
        for (idx, room) in state.desk.rooms.iter().enumerate() {
            let live_stage = state.room_jobs.iter().find(|j| j.room_name.eq_ignore_ascii_case(&room.name)).map(|j| j.stage.as_str());
            let row = Rect { x: area.x + 8, y, w: area.w - 16, h: lh * 2 + 12 };
            if row.y + row.h > area.y && row.y < area.y + area.h {
                c.rect(row, if row.contains(mouse.0, mouse.1) { HOVER } else { SURFACE });
                c.frame(row, 1, if live_stage.is_some() { AQUA } else { BORDER });
                let status = live_stage.unwrap_or(if room.status.is_empty() { "idle" } else { room.status.as_str() });
                let status_col = if live_stage.is_some() {
                    AQUA
                } else if status == "done" {
                    GREEN
                } else if status == "needs you" {
                    YELLOW
                } else {
                    MUTED
                };
                c.rect(Rect { x: row.x + 8, y: row.y + 9, w: 6, h: 6 }, status_col);
                c.text(fonts, &format!("{}  ·  {status}", room.name), row.x + 18, row.y + 4, YELLOW, true, Rect { w: row.w - 174, ..clip });
                c.text(fonts, &room.path, row.x + 18, row.y + 6 + lh, MUTED, false, Rect { w: row.w - 174, ..clip });
                c.button(fonts, hits, Rect { x: row.x + row.w - 150, y: row.y + 8, w: 66, h: 24 }, "Run", YELLOW, BG, YELLOW, true, HitAction::DelegateRoom(idx));
                c.button(fonts, hits, Rect { x: row.x + row.w - 78, y: row.y + 8, w: 48, h: 24 }, "Term", SURFACE_ALT, AQUA, BORDER, false, HitAction::OpenRoom(idx));
                c.button(fonts, hits, Rect { x: row.x + row.w - 24, y: row.y + 10, w: 18, h: 20 }, "x", SURFACE, MUTED, BORDER, false, HitAction::DeleteRoom(idx));
            }
            y += row.h + 6;
        }
    }

    y += 8;
    if y >= area.y - 24 && y < area.y + area.h {
        c.text(fonts, "DropPoint (drag files onto this window)", area.x + 10, y + 2, YELLOW, true, clip);
        c.button(fonts, hits, Rect { x: area.x + area.w - 100, y, w: 92, h: 22 }, "Open Folder", SURFACE_ALT, FG, BORDER, false, HitAction::OpenDropFolder);
    }
    y += 28;

    let drops = state.droppoint_files();
    if drops.is_empty() {
        draw_empty_line(c, fonts, clip, area.x + 12, y, "DropPoint is empty.", lh);
    } else {
        for f in drops {
            if y >= area.y - lh && y < area.y + area.h {
                c.text(fonts, &format!("· {f}"), area.x + 14, y, FG, false, clip);
            }
            y += lh + 4;
        }
    }
}

fn draw_more_tab(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, lh: i32) {
    let mut y = area.y + 12;
    let clip = Rect { x: area.x + 2, y: area.y + 2, w: area.w - 4, h: area.h - 4 };

    c.text(fonts, "Azaroify (Music)", area.x + 12, y, YELLOW, true, clip);
    y += lh + 4;
    let az_msg = if state.azaroify_exe.is_some() {
        "Azaroify detected and ready to dock here."
    } else {
        "Azaroify is not built yet. Its mini-player will dock right here later."
    };
    c.text(fonts, az_msg, area.x + 12, y, MUTED, false, clip);
    y += lh + 14;

    c.text(fonts, "Rema Animated Character", area.x + 12, y, YELLOW, true, clip);
    y += lh + 4;
    let rema_msg = if state.show_rema_panel() {
        "Azaro Rema is installed and live beside chat using her saved wardrobe look."
    } else if state.rema_exe.is_some() {
        "Azaro Rema is installed. Click Rema UI in the top bar anytime to wake her."
    } else {
        "Azaro Rema is not installed, so Zwake Main runs cleanly with Rema as chat only."
    };
    c.text(fonts, rema_msg, area.x + 12, y, MUTED, false, clip);
    y += lh + 14;

    c.text(fonts, "Calendar Feeds (.ics)", area.x + 12, y, YELLOW, true, clip);
    y += lh + 4;
    c.text(fonts, &format!("{} saved calendar link(s).", state.desk.cal_urls.len()), area.x + 12, y, FG, false, clip);
    c.button(fonts, hits, Rect { x: area.x + area.w - 110, y: y - 2, w: 100, h: 24 }, "+ Add ICS", SURFACE_ALT, AQUA, AQUA, true, HitAction::StartInline(InlineKind::CalUrl));
    y += lh + 16;

    c.text(fonts, "Remote Control & Mobile APK", area.x + 12, y, AQUA, true, clip);
    y += lh + 4;
    c.text(fonts, "Standalone operations state is ready for remote control and phone sync next.", area.x + 12, y, MUTED, false, clip);
}

fn draw_section_hdr(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, area: Rect, clip: Rect, y: i32, title: &str, btn_lbl: &str, kind: InlineKind, lh: i32) -> i32 {
    if y >= area.y - 24 && y < area.y + area.h {
        c.text(fonts, title, area.x + 10, y + 2, YELLOW, true, Rect { w: area.w - 92, ..clip });
        c.button(fonts, hits, Rect { x: area.x + area.w - 78, y, w: 70, h: 22 }, btn_lbl, SURFACE_ALT, AQUA, BORDER, true, HitAction::StartInline(kind));
    }
    y + lh + 10
}

fn draw_check_row(
    c: &mut Canvas,
    fonts: &mut Fonts,
    hits: &mut HitMap,
    area: Rect,
    clip: Rect,
    y: i32,
    done: bool,
    text: &str,
    toggle: HitAction,
    delete: HitAction,
    lh: i32,
    mouse: (i32, i32),
) -> i32 {
    let row = Rect { x: area.x + 8, y, w: area.w - 16, h: lh + 6 };
    if row.y + row.h > area.y && row.y < area.y + area.h {
        c.rect(row, if row.contains(mouse.0, mouse.1) { HOVER } else { SURFACE });
        let box_r = Rect { x: row.x + 4, y: row.y + 2, w: 28, h: row.h - 4 };
        c.button(fonts, hits, box_r, if done { "[x]" } else { "[ ]" }, SURFACE_ALT, if done { GREEN } else { FG }, BORDER, true, toggle);
        c.text(fonts, text, box_r.x + 34, row.y + 3, if done { MUTED } else { FG }, false, Rect { w: row.w - 68, ..clip });
        c.button(fonts, hits, Rect { x: row.x + row.w - 24, y: row.y + 2, w: 20, h: 18 }, "x", SURFACE, MUTED, BORDER, false, delete);
    }
    y + lh + 8
}

fn draw_empty_line(c: &mut Canvas, fonts: &mut Fonts, clip: Rect, x: i32, y: i32, msg: &str, lh: i32) -> i32 {
    if y >= clip.y - lh && y < clip.y + clip.h {
        c.text(fonts, msg, x, y, DIM, false, clip);
    }
    y + lh + 6
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    #[test]
    fn operations_compass_grids_are_square_and_strict_palette() {
        for (grid, side) in [(COMPASS_32, 32), (COMPASS_24, 24)] {
            let lines: Vec<&str> = grid.lines().filter(|l| !l.trim().is_empty()).collect();
            assert_eq!(lines.len(), side);
            assert!(lines.iter().all(|l| l.len() == side));
            assert!(grid.bytes().all(|b| b == b'.' || b.is_ascii_whitespace() || logo_pixel_color(b).is_some()));
        }
    }

    #[test]
    fn renders_intro_then_all_tabs_and_optional_rema_button_including_min_size() {
        let Some(mut fonts) = Fonts::load(14.0) else { return };
        let tmp = std::env::temp_dir().join(format!("azaro-main-draw-{}", std::process::id()));
        let data = tmp.join("data");
        let ws = data.join("main").join("workspace");
        let mut s = MainState::with_paths(data, ws, None, None, None, true, Arc::new(|| {}));
        let mut buf = vec![0u32; 1180 * 760];

        // Intro renders and exposes full-screen AdvanceIntro hit area
        let intro_hits = render(&mut buf, 1180, 760, &mut fonts, &mut s, (0, 0));
        assert_eq!(intro_hits.hit(100, 100), Some(HitAction::AdvanceIntro));
        assert!(s.intro.advance());
        assert!(s.intro.advance());
        assert!(!s.intro.active());

        // Without Azaro Rema installed, Rema UI button is omitted
        for tab in BoardTab::ALL {
            s.tab = tab;
            let hits = render(&mut buf, 1180, 760, &mut fonts, &mut s, (0, 0));
            assert!(!hits.items.iter().any(|(_, a)| *a == HitAction::OpenRemaUi));
        }

        // Minimum supported window size 760x520 renders cleanly
        let mut min_buf = vec![0u32; 760 * 520];
        let min_hits = render(&mut min_buf, 760, 520, &mut fonts, &mut s, (0, 0));
        assert!(min_hits.chat_rect.w >= 160);
        assert!(min_hits.board_rect.w >= 180);

        // With Azaro Rema installed, Rema UI button is shown
        s.rema_exe = Some(PathBuf::from("Azaro Rema.exe"));
        let hits = render(&mut buf, 1180, 760, &mut fonts, &mut s, (0, 0));
        assert!(hits.items.iter().any(|(_, a)| *a == HitAction::OpenRemaUi));
    }
}
