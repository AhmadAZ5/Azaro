// Pixel renderer and click hit-map for Azaro Zwake Main using the Azaro palette.

use crate::font::Fonts;
use crate::state::{BoardTab, InlineKind, MainState, MsgRole, PendingGate};
use azaro_zwake::desk;
use azaro_zwake::desk::TaskState;

use azaro_zwake::theme::{self, Palette};
use std::cell::Cell;

thread_local! {
    static PALETTE: Cell<Palette> = Cell::new(theme::get_default_theme().palette());
}

/// The colours of the theme in use. Drawing runs on one thread, render sets this at the start of every frame
pub fn pal() -> Palette {
    PALETTE.with(Cell::get)
}

pub fn set_theme(name: &str) {
    let palette = theme::resolve(name).palette();
    PALETTE.with(|p| p.set(palette));
}

// Themed colours come from pal(), the default is warm dark greys like Claude's own dark theme, with one terracotta accent. The yellow and aqua below
// belong to the Zwake logo and the intro only
pub const YELLOW: u32 = 0xFFF601;
pub const YELLOW_LIGHT: u32 = 0xFFFB8F;
pub const YELLOW_SHADE: u32 = 0xD9A400;
pub const YELLOW_DARK: u32 = 0xA87B00;
pub const AQUA: u32 = 0x00F1E7;
pub const AQUA_LIGHT: u32 = 0xA0FFF9;
pub const AQUA_SHADE: u32 = 0x00A8A2;
pub const AQUA_DARK: u32 = 0x00706C;
pub const DANGER: u32 = 0xE5604F;
pub const GREEN: u32 = 0x78B27A;
/// Background of a dead session's card
const RED_CARD: u32 = 0x6B2323;
pub const RED: u32 = 0xFF4D5E;

pub const COMPASS_32: &str = include_str!("../../docs/icon/zwake32.txt");
pub const COMPASS_24: &str = include_str!("../../docs/icon/zwake24.txt");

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
    StopActive,
    SendInput,
    GateAllow,
    GateDeny,
    ToggleMenu,
    Noop,
    PlanYes,
    PlanNo,
    WelcomeDone,
    SelectTab(BoardTab),
    PickTheme(usize),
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
    AskDeskPreset(String),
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
        b'K' => Some(pal().bg),
        b'Y' => Some(YELLOW),
        b'y' => Some(YELLOW_SHADE),
        b'L' => Some(YELLOW_LIGHT),
        b'd' => Some(YELLOW_DARK),
        b'C' => Some(AQUA),
        b'c' => Some(AQUA_SHADE),
        b'A' => Some(AQUA_LIGHT),
        b'e' => Some(AQUA_DARK),
        b'R' => Some(RED),
        b'W' => Some(pal().fg),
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

    /// Blends one pixel over what is there, `cover` is 0 to 1
    fn blend_px(&mut self, x: i32, y: i32, color: u32, cover: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || cover <= 0.0 {
            return;
        }
        let i = y as usize * self.w + x as usize;
        self.buf[i] = mix_rgb(self.buf[i], color, cover);
    }

    /// A filled rectangle with round corners and soft edges
    pub fn round_rect(&mut self, r: Rect, radius: i32, color: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let radius = radius.min(r.w / 2).min(r.h / 2).max(0);
        for row in 0..r.h {
            let from_edge = row.min(r.h - 1 - row);
            let inset = if from_edge < radius {
                let rr = radius as f32;
                let d = rr - (from_edge as f32 + 0.5);
                rr - (rr * rr - d * d).max(0.0).sqrt()
            } else {
                0.0
            };
            let whole = inset.ceil() as i32;
            self.rect(Rect { x: r.x + whole, y: r.y + row, w: r.w - 2 * whole, h: 1 }, color);
            if whole as f32 > inset {
                let cover = whole as f32 - inset;
                self.blend_px(r.x + whole - 1, r.y + row, color, cover);
                self.blend_px(r.x + r.w - whole, r.y + row, color, cover);
            }
        }
    }

    /// A rounded box with a one pixel border
    pub fn card(&mut self, r: Rect, radius: i32, fill: u32, border: u32) {
        self.round_rect(r, radius, border);
        self.round_rect(Rect { x: r.x + 1, y: r.y + 1, w: r.w - 2, h: r.h - 2 }, (radius - 1).max(0), fill);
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
        // no outline, only a soft fill; a button whose fill is the page colour shows as plain text
        let _ = border;
        self.round_rect(r, 8, bg);
        let tw = fonts.measure(label, bold);
        let tx = r.x + ((r.w - tw) / 2).max(4);
        let ty = r.y + ((r.h - fonts.line_h as i32) / 2).max(1);
        self.text(fonts, label, tx, ty, fg, bold, r);
        hits.items.push((r, action));
    }
}

pub fn render(buf: &mut [u32], w: usize, h: usize, fonts: &mut Fonts, state: &mut MainState, mouse: (i32, i32)) -> HitMap {
    set_theme(&state.theme_name);
    let mut c = Canvas { buf, w, h };
    c.rect(Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, pal().bg);
    let mut hits = HitMap::default();
    if state.intro.active() {
        draw_intro(&mut c, fonts, &mut hits, state);
        return hits;
    }
    if state.welcome {
        draw_welcome(&mut c, fonts, &mut hits);
        return hits;
    }

    let wi = w as i32;
    let hi = h as i32;

    // Claude style: a quiet sidebar on the left, one centred conversation, everything else behind the sidebar rows
    let side_w = if wi >= 760 { 264 } else { 0 };
    if side_w > 0 {
        draw_sidebar(&mut c, fonts, &mut hits, state, Rect { x: 0, y: 0, w: side_w, h: hi }, mouse);
    }
    let body = Rect { x: side_w, y: 0, w: wi - side_w, h: hi };
    draw_chat_pane(&mut c, fonts, &mut hits, state, body, mouse);
    if side_w == 0 {
        // narrow window: no sidebar, so the menu gets a small button in the corner
        let r = Rect { x: wi - 88, y: 12, w: 76, h: 32 };
        pill(&mut c, fonts, &mut hits, r, "Menu", pal().surface, pal().fg, pal().border, false, HitAction::ToggleMenu, mouse);
    }
    if state.menu_open {
        draw_menu_drawer(&mut c, fonts, &mut hits, state, Rect { x: 0, y: 0, w: wi, h: hi }, mouse);
    }
    hits
}

/// A rounded button that lightens when the mouse is over it
fn pill(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, r: Rect, label: &str, fill: u32, fg: u32, border: u32, bold: bool, action: HitAction, mouse: (i32, i32)) {
    let fill = if r.contains(mouse.0, mouse.1) { mix_rgb(fill, 0xFFFFFF, 0.08) } else { fill };
    c.card(r, 10, fill, border);
    let tw = fonts.measure(label, bold);
    let tx = r.x + ((r.w - tw) / 2).max(4);
    let ty = r.y + ((r.h - fonts.line_h as i32) / 2).max(1);
    c.text(fonts, label, tx, ty, fg, bold, r);
    hits.items.push((r, action));
}

/// The part of `r` that lies inside `clip`, or None when nothing shows
fn clip_to(r: Rect, clip: Rect) -> Option<Rect> {
    let (x0, y0) = (r.x.max(clip.x), r.y.max(clip.y));
    let (x1, y1) = ((r.x + r.w).min(clip.x + clip.w), (r.y + r.h).min(clip.y + clip.h));
    (x1 > x0 && y1 > y0).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
}

/// The conversation: your messages in soft rounded bubbles, the desk as plain text, a big rounded message box at the bottom
fn draw_chat_pane(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &mut MainState, area: Rect, mouse: (i32, i32)) {
    let lh = fonts.line_h as i32;
    let col_w = (area.w - 64).clamp(300, 740);
    let col_x = area.x + (area.w - col_w) / 2;
    let busy = state.desk_turn.is_some() || !state.room_jobs.is_empty();

    // Message box: the text on top, the status and the round send button along the bottom
    let input_wrapped = fonts.wrap(&state.input, col_w - 44, false);
    let input_lines = input_wrapped.len().clamp(1, 6) as i32;
    let input_h = input_lines * lh + 28 + 48;
    let input_box = Rect { x: col_x, y: area.y + area.h - input_h - 24, w: col_w, h: input_h };

    // The plan or question waiting for you sits right above the box
    let waiting_gate = state.gate.is_some();
    let waiting_plan = !state.pending_runs.is_empty();
    let banner_h = if waiting_gate || waiting_plan { 88 } else { 0 };
    let banner = Rect { x: col_x, y: input_box.y - banner_h - 12, w: col_w, h: banner_h };

    let feed_top = area.y + 20;
    let feed_bottom = if banner_h > 0 { banner.y - 10 } else { input_box.y - 14 };
    let feed = Rect { x: col_x, y: feed_top, w: col_w, h: (feed_bottom - feed_top).max(40) };
    hits.chat_rect = Rect { x: area.x, y: feed.y, w: area.w, h: feed.h };

    let only_welcome = state.chat.len() <= 1 && state.desk_turn.is_none();
    if only_welcome {
        // empty state: the Zwake mark, a big question, three ways to start
        let (gw, gh) = grid_dims(COMPASS_32);
        let scale = 3;
        let heading = "What do you want done today?";
        let base = fonts.size;
        fonts.set_size(30.0);
        let heading_h = fonts.line_h as i32;
        let total = gh * scale + 22 + heading_h + 14 + lh + 30 + 3 * 52;
        let mut y = feed.y + ((feed.h - total) / 2).max(8);
        c.pixel_grid(COMPASS_32, feed.x + (feed.w - gw * scale) / 2, y, scale);
        y += gh * scale + 22;
        c.text_centered(fonts, heading, y, pal().fg, false, feed);
        fonts.set_size(base);
        y += heading_h + 14;
        c.text_centered(fonts, "I will plan it, tell you the plan, and start only after you say yes.", y, pal().muted, false, feed);
        y += lh + 30;
        let starters: [(&str, String); 3] = [
            ("Plan my day", format!("Organize my plan for {} and this week.", state.selected_date)),
            ("What is due this week?", "What is due this week? Check my tasks, plans and calendar.".to_string()),
            ("Check my tasks", "Review my open tasks and reminders and highlight priorities.".to_string()),
        ];
        let bw = (col_w - 80).clamp(220, 420);
        for (label, prompt) in starters {
            let r = Rect { x: feed.x + (feed.w - bw) / 2, y, w: bw, h: 44 };
            pill(c, fonts, hits, r, label, pal().surface, pal().fg, pal().border, false, HitAction::AskDeskPreset(prompt), mouse);
            y += 52;
        }
    } else {
        // Message blocks bottom-up. You: a rounded bubble on the right. Desk: plain text on the left
        let you_w = (col_w * 75 / 100).max(160);
        let mut blocks: Vec<(MsgRole, String, Vec<String>)> = state
            .chat
            .iter()
            .map(|m| {
                let w = if m.role == MsgRole::You { you_w - 36 } else { col_w - 8 };
                (m.role, m.sender.clone(), fonts.wrap(&m.text, w.max(80), false))
            })
            .collect();
        if let Some(turn) = &state.desk_turn {
            let preview = if turn.draft.trim().is_empty() { format!("{}...", turn.activity.trim_matches(|ch| ch == '[' || ch == ']')) } else { turn.draft.clone() };
            blocks.push((MsgRole::Desk, "Desk".into(), fonts.wrap(&preview, (col_w - 8).max(80), false)));
        }
        let line = lh + 4;
        let mut y = feed.y + feed.h - 4 + (state.chat_scroll as i32 * lh);
        for (role, sender, lines) in blocks.into_iter().rev() {
            let n = lines.len() as i32;
            let named = role != MsgRole::You && !sender.is_empty() && sender != "Desk";
            let block_h = match role {
                MsgRole::You => n * line + 24,
                _ => (n + named as i32) * line,
            };
            y -= block_h + 22;
            if y + block_h < feed.y {
                break;
            }
            if y >= feed.y + feed.h {
                continue;
            }
            match role {
                MsgRole::You => {
                    let widest = lines.iter().map(|l| fonts.measure(l, false)).max().unwrap_or(0);
                    let bw = (widest + 36).min(you_w);
                    let bubble = Rect { x: feed.x + feed.w - bw, y, w: bw, h: block_h };
                    // draw into a clipped rectangle so a bubble scrolled half out of the feed does not spill
                    if bubble.y >= feed.y && bubble.y + bubble.h <= feed.y + feed.h {
                        c.round_rect(bubble, 18, pal().surface);
                    } else if let Some(vis) = clip_to(bubble, feed) {
                        c.rect(vis, pal().surface);
                    }
                    for (i, l) in lines.iter().enumerate() {
                        c.text(fonts, l, bubble.x + 18, bubble.y + 12 + i as i32 * line, pal().fg, false, feed);
                    }
                }
                _ => {
                    let mut ty = y;
                    if named {
                        c.text(fonts, &sender, feed.x + 2, ty, pal().accent, true, feed);
                        ty += line;
                    }
                    let col = if role == MsgRole::System { pal().muted } else { pal().fg };
                    for l in &lines {
                        c.text(fonts, l, feed.x + 2, ty, col, false, feed);
                        ty += line;
                    }
                }
            }
        }
    }

    if waiting_gate || waiting_plan {
        c.card(banner, 16, pal().surface, pal().border);
        c.round_rect(Rect { x: banner.x + 14, y: banner.y + 18, w: 4, h: banner.h - 36 }, 2, pal().accent);
        let text_clip = Rect { x: banner.x + 32, y: banner.y, w: banner.w - 32 - 200, h: banner.h };
        let by = banner.y + (banner.h - 38) / 2;
        if let Some(gate) = &state.gate {
            let (hdr, body) = match gate {
                PendingGate::Approval { room, who, name, details, .. } => {
                    let d = details.first().map(String::as_str).unwrap_or("");
                    (format!("{room} ({who}) asks permission: {name}"), d.to_string())
                }
                PendingGate::Product { room, who, question, .. } => (format!("{room} ({who}) asks:"), question.clone()),
            };
            c.text(fonts, &hdr, text_clip.x, banner.y + 18, pal().fg, true, text_clip);
            c.text(fonts, &body, text_clip.x, banner.y + 18 + lh + 4, pal().muted, false, text_clip);
            pill(c, fonts, hits, Rect { x: banner.x + banner.w - 180, y: by, w: 90, h: 38 }, "Allow", pal().button, pal().on_accent, pal().button, true, HitAction::GateAllow, mouse);
            pill(c, fonts, hits, Rect { x: banner.x + banner.w - 82, y: by, w: 70, h: 38 }, "Deny", pal().surface, DANGER, pal().border, true, HitAction::GateDeny, mouse);
        } else {
            c.text(fonts, "Here is the plan. Start it?", text_clip.x, banner.y + 14, pal().fg, true, text_clip);
            let mut ty = banner.y + 14 + lh + 4;
            for (room, goal) in state.pending_runs.iter().take(2) {
                let rw = c.text(fonts, room, text_clip.x, ty, pal().accent, true, text_clip);
                c.text(fonts, goal, text_clip.x + rw + 10, ty, pal().muted, false, text_clip);
                ty += lh + 2;
            }
            if state.pending_runs.len() > 2 {
                c.text(fonts, &format!("and {} more", state.pending_runs.len() - 2), text_clip.x, ty, pal().dim, false, text_clip);
            }
            pill(c, fonts, hits, Rect { x: banner.x + banner.w - 184, y: by, w: 116, h: 38 }, "Yes, start", pal().button, pal().on_accent, pal().button, true, HitAction::PlanYes, mouse);
            pill(c, fonts, hits, Rect { x: banner.x + banner.w - 60, y: by, w: 48, h: 38 }, "No", pal().surface, pal().fg, pal().border, false, HitAction::PlanNo, mouse);
        }
    }

    // The message box
    c.card(input_box, 22, pal().surface, if state.draft.is_none() { mix_rgb(pal().border, pal().accent, 0.35) } else { pal().border });
    let text_clip = Rect { x: input_box.x + 22, y: input_box.y + 10, w: input_box.w - 44, h: input_box.h - 58 };
    if state.input.is_empty() {
        let ph = if waiting_gate { "Type a reply, or use the buttons above" } else if waiting_plan { "Or tell me what to change" } else { "Tell me what you want done" };
        c.text(fonts, ph, text_clip.x, input_box.y + 16, pal().dim, false, text_clip);
    } else {
        for (i, l) in input_wrapped.iter().rev().take(6).collect::<Vec<_>>().into_iter().rev().enumerate() {
            c.text(fonts, l, text_clip.x, input_box.y + 16 + i as i32 * lh, pal().fg, false, text_clip);
        }
    }
    // status on the bottom left
    let dot = if waiting_gate || waiting_plan { pal().accent } else if busy { GREEN } else { pal().dim };
    let status_y = input_box.y + input_box.h - 12 - 36 + (36 - lh) / 2;
    c.round_rect(Rect { x: input_box.x + 22, y: status_y + lh / 2 - 4, w: 8, h: 8 }, 4, dot);
    let status_clip = Rect { x: input_box.x + 38, y: status_y, w: input_box.w - 38 - 80, h: lh + 2 };
    c.text(fonts, &state.status_line, status_clip.x, status_y, pal().muted, false, status_clip);
    // the round button: send, or stop while it works and the box is empty
    let btn = Rect { x: input_box.x + input_box.w - 16 - 36, y: input_box.y + input_box.h - 12 - 36, w: 36, h: 36 };
    let stopping = busy && state.input.trim().is_empty();
    let hot = btn.contains(mouse.0, mouse.1);
    let fill = if hot { pal().button_hover } else { pal().button };
    c.round_rect(btn, 18, if state.input.trim().is_empty() && !busy { mix_rgb(pal().button, pal().surface, 0.55) } else { fill });
    let (cx, cy) = (btn.x + 18, btn.y + 18);
    if stopping {
        c.round_rect(Rect { x: cx - 6, y: cy - 6, w: 12, h: 12 }, 2, pal().fg);
        hits.items.push((btn, HitAction::StopActive));
    } else {
        // an arrow pointing up
        c.rect(Rect { x: cx - 1, y: cy - 5, w: 3, h: 13 }, pal().fg);
        for i in 0..6 {
            c.rect(Rect { x: cx - i - 1, y: cy - 8 + i, w: 3, h: 1 }, pal().fg);
            c.rect(Rect { x: cx + i - 1, y: cy - 8 + i, w: 3, h: 1 }, pal().fg);
        }
        hits.items.push((btn, HitAction::SendInput));
    }
}

/// Small label that starts a block in the sidebar
fn panel_label(c: &mut Canvas, fonts: &mut Fonts, text: &str, x: i32, y: i32, clip: Rect) -> i32 {
    c.text(fonts, text, x, y, pal().dim, true, clip);
    fonts.line_h as i32 + 8
}

/// The sidebar: the Zwake mark, the places you can go, today's plan and tasks, what is running, and the timer
fn draw_sidebar(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32)) {
    let lh = fonts.line_h as i32;
    c.rect(area, pal().chrome);
    c.rect(Rect { x: area.x + area.w - 1, w: 1, ..area }, pal().border);
    let x = area.x + 20;
    let w = area.w - 40;
    let clip = Rect { x: area.x, y: area.y, w: area.w - 1, h: area.h };

    c.pixel_grid(COMPASS_24, x, 18, 1);
    c.text(fonts, "Zwake Main", x + 24 + 10, 18 + (24 - lh) / 2, pal().fg, true, clip);

    // places
    let mut y = 62;
    for tab in BoardTab::ALL {
        let row = Rect { x: area.x + 10, y, w: area.w - 21, h: 36 };
        let active = state.menu_open && state.tab == tab;
        if active {
            c.round_rect(row, 10, pal().sel);
        } else if row.contains(mouse.0, mouse.1) {
            c.round_rect(row, 10, pal().hover);
        }
        c.text(fonts, tab.label(), row.x + 14, row.y + (row.h - lh) / 2, if active { pal().fg } else { pal().muted }, active, row);
        hits.items.push((row, HitAction::SelectTab(tab)));
        y += 38;
    }
    y += 12;
    c.rect(Rect { x, y, w, h: 1 }, pal().border);
    y += 16;

    // the bottom: what the desk is doing and the timer
    let bottom_h = 84;
    let bottom = area.y + area.h - bottom_h;
    let busy = state.desk_turn.is_some() || !state.room_jobs.is_empty();
    let waiting = state.gate.is_some() || !state.pending_runs.is_empty();
    let dot = if waiting { pal().accent } else if busy { GREEN } else { pal().dim };
    c.round_rect(Rect { x, y: bottom + 6 + lh / 2 - 4, w: 8, h: 8 }, 4, dot);
    let word = if waiting { "Waiting for you" } else if busy { "Working" } else { "Ready" };
    c.text(fonts, word, x + 16, bottom + 6, pal().muted, false, clip);
    let timer_lbl = format!("Timer {}  {}", state.timer.display(), if state.timer.running { "Pause" } else { "Start" });
    let (tfill, tfg, tborder) = if state.timer.running { (pal().surface, GREEN, GREEN) } else { (pal().surface, pal().fg, pal().border) };
    pill(c, fonts, hits, Rect { x, y: bottom + 34, w, h: 36 }, &timer_lbl, tfill, tfg, tborder, false, HitAction::TimerToggle, mouse);

    // today
    let today = desk::today_ymd();
    c.text(fonts, "Today", x, y, pal().fg, true, clip);
    let tw = fonts.measure(&today, false);
    c.text(fonts, &today, x + w - tw, y, pal().muted, false, clip);
    y += lh + 12;
    let bottom = bottom - 8;

    let (left, total) = state.today_plan_counts();
    if total > 0 {
        let done = total - left;
        c.text(fonts, &format!("{done} of {total} plans done"), x, y, pal().muted, false, clip);
        y += lh + 6;
        c.round_rect(Rect { x, y, w, h: 6 }, 3, pal().border);
        if done > 0 {
            c.round_rect(Rect { x, y, w: (w * done as i32 / total as i32).max(6), h: 6 }, 3, pal().accent);
        }
        y += 22;
    } else {
        y += 4;
    }

    // Plan
    y += panel_label(c, fonts, "PLAN", x, y, clip);
    let mut any = false;
    for (i, p) in state.desk.plans.iter().enumerate().filter(|(_, p)| p.date == today) {
        if y + 32 > bottom {
            break;
        }
        any = true;
        let row = Rect { x: x - 8, y, w: w + 16, h: 32 };
        if row.contains(mouse.0, mouse.1) {
            c.round_rect(row, 8, pal().hover);
        }
        let boxr = Rect { x, y: y + 7, w: 18, h: 18 };
        if p.done {
            c.round_rect(boxr, 5, pal().accent);
            c.rect(Rect { x: boxr.x + 5, y: boxr.y + 8, w: 3, h: 5 }, pal().fg);
            c.rect(Rect { x: boxr.x + 8, y: boxr.y + 5, w: 3, h: 8 }, pal().fg);
        } else {
            c.card(boxr, 5, pal().chrome, pal().muted);
        }
        let label = format!("{}  {}", p.slot, p.text);
        c.text(fonts, &label, x + 30, y + (32 - lh) / 2, if p.done { pal().dim } else { pal().fg }, false, Rect { w: w - 30 + 12, ..clip });
        hits.items.push((row, HitAction::TogglePlan(i)));
        y += 32;
    }
    if !any {
        for line in fonts.wrap("Nothing planned yet. Tell me about your day and I will plan it.", w, false) {
            c.text(fonts, &line, x, y, pal().muted, false, clip);
            y += lh + 2;
        }
    }
    y += 16;

    // Tasks
    if y + 80 < bottom {
        y += panel_label(c, fonts, "TASKS", x, y, clip);
        let mut shown = 0;
        for (i, t) in state.desk.tasks.iter().enumerate().filter(|(_, t)| matches!(t.state, TaskState::Empty | TaskState::Half)) {
            if shown >= 6 || y + 30 > bottom {
                break;
            }
            shown += 1;
            let row = Rect { x: x - 8, y, w: w + 16, h: 30 };
            if row.contains(mouse.0, mouse.1) {
                c.round_rect(row, 8, pal().hover);
            }
            let boxr = Rect { x, y: y + 6, w: 18, h: 18 };
            c.card(boxr, 5, pal().chrome, if t.state == TaskState::Half { pal().accent } else { pal().muted });
            if t.state == TaskState::Half {
                c.round_rect(Rect { x: boxr.x + 4, y: boxr.y + 4, w: 5, h: 10 }, 2, pal().accent);
            }
            c.text(fonts, &t.text, x + 30, y + (30 - lh) / 2, pal().fg, false, Rect { w: w - 30 + 12, ..clip });
            hits.items.push((row, HitAction::CycleTask(i)));
            y += 30;
        }
        if shown == 0 {
            c.text(fonts, "No open tasks.", x, y, pal().muted, false, clip);
            y += lh + 2;
        }
        y += 16;
    }

    // Running jobs
    if !state.room_jobs.is_empty() && y + 60 < bottom {
        y += panel_label(c, fonts, "RUNNING", x, y, clip);
        for job in state.room_jobs.iter().take(3) {
            if y + 3 * lh > bottom {
                break;
            }
            c.round_rect(Rect { x, y: y + 6, w: 8, h: 8 }, 4, GREEN);
            c.text(fonts, &job.room_name, x + 18, y, pal().fg, true, clip);
            c.text(fonts, &job.stage.to_lowercase(), x + 18, y + lh, pal().accent, false, clip);
            let goal = fonts.wrap(&job.goal, w - 18, false).into_iter().next().unwrap_or_default();
            c.text(fonts, &goal, x + 18, y + 2 * lh, pal().muted, false, clip);
            y += 3 * lh + 12;
        }
    }
}

/// Everything else lives here: calendar, tasks, study, projects, timer. Slides over the right side
fn draw_menu_drawer(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32)) {
    let lh = fonts.line_h as i32;
    // dim what is behind, a click on it closes the menu
    for y in area.y.max(0)..(area.y + area.h).min(c.h as i32) {
        let row = y as usize * c.w;
        for px in &mut c.buf[row..row + c.w] {
            *px = mix_rgb(*px, 0x000000, 0.55);
        }
    }
    hits.items.push((area, HitAction::ToggleMenu));
    let dw = (area.w - 40).clamp(320, 580);
    let drawer = Rect { x: area.x + area.w - dw, y: area.y, w: dw, h: area.h };
    hits.items.push((drawer, HitAction::Noop));
    c.rect(drawer, pal().chrome);
    c.rect(Rect { w: 1, ..drawer }, pal().border);
    c.text(fonts, "Menu", drawer.x + 20, drawer.y + 18, pal().fg, true, drawer);
    let close = Rect { x: drawer.x + drawer.w - 20 - 84, y: drawer.y + 10, w: 84, h: 34 };
    let hot = close.contains(mouse.0, mouse.1);
    c.button(fonts, hits, close, "Close", if hot { pal().hover } else { pal().surface }, pal().fg, pal().border, false, HitAction::ToggleMenu);

    // timer and calendar sync, the two small tools that used to crowd the header
    let timer_lbl = format!("Timer {}  {}", state.timer.display(), if state.timer.running { "Pause" } else { "Start" });
    let tw = fonts.measure(&timer_lbl, true) + 28;
    let tr = Rect { x: drawer.x + 20, y: drawer.y + 56, w: tw, h: 34 };
    let (tbg, tfg, tbr) = if state.timer.running { (pal().surface_alt, GREEN, GREEN) } else { (pal().surface, pal().fg, pal().border) };
    c.button(fonts, hits, tr, &timer_lbl, tbg, tfg, tbr, true, HitAction::TimerToggle);
    let cal_lbl = if state.cal_syncing { "Syncing..." } else { "Sync calendar" };
    let cw = fonts.measure(cal_lbl, false) + 28;
    c.button(fonts, hits, Rect { x: tr.x + tr.w + 10, y: tr.y, w: cw, h: 34 }, cal_lbl, pal().surface, pal().fg, pal().border, false, HitAction::SyncCal);
    let _ = lh;

    let board = Rect { x: drawer.x, y: drawer.y + 104, w: drawer.w, h: drawer.h - 104 };
    draw_board_pane(c, fonts, hits, state, board, mouse);
}


/// One card, plain words, that tells a new person what to do. Shown once.
fn draw_welcome(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap) {
    let lh = fonts.line_h as i32;
    let card_w = (c.w as i32 - 40).clamp(280, 640);
    let inner_w = card_w - 40;
    // (text, colour, bold, gap after in pixels)
    let parts: [(&str, u32, bool, i32); 7] = [
        ("Welcome to Zwake Main", pal().accent, true, 10),
        ("Tell me what you want done, in your own words. I make a plan, say it back to you, and start nothing until you click Yes.", pal().fg, false, 12),
        ("Try saying:", pal().accent, true, 4),
        ("What do I have today?", pal().fg, false, 2),
        ("I have a lab and a report due this week, plan my days", pal().fg, false, 2),
        ("Finish my lab in the uni folder", pal().fg, false, 12),
        ("You can drag a file onto this window, or paste text with Ctrl+V. The board next to the chat shows your day, tasks, study and project rooms.", pal().muted, false, 16),
    ];
    let mut wrapped: Vec<(Vec<String>, u32, bool, i32)> = Vec::new();
    for (text, col, bold, gap) in parts.iter() {
        wrapped.push((fonts.wrap(text, inner_w, *bold), *col, *bold, *gap));
    }
    let text_h: i32 = wrapped.iter().map(|(lines, _, _, gap)| lines.len() as i32 * lh + gap).sum();
    let btn_h = 34;
    let card_h = (text_h + btn_h + 56).min(c.h as i32 - 20);
    let card = Rect { x: (c.w as i32 - card_w) / 2, y: ((c.h as i32 - card_h) / 2).max(10), w: card_w, h: card_h };
    c.rect(card, pal().surface_alt);
    c.frame(card, 1, pal().border);
    c.corners(card, 8, pal().accent);
    let mut y = card.y + 20;
    for (lines, col, bold, gap) in &wrapped {
        for line in lines {
            c.text(fonts, line, card.x + 20, y, *col, *bold, card);
            y += lh;
        }
        y += gap;
    }
    let btn = Rect { x: card.x + (card.w - 140) / 2, y: card.y + card.h - btn_h - 18, w: 140, h: btn_h };
    c.button(fonts, hits, btn, "Got it", pal().button, pal().on_accent, pal().button, true, HitAction::WelcomeDone);
}

/// The same title screen Zwake shows in the terminal, drawn in pixels: a sunrise over the sea, the Zwake logo,
/// ZWAKE in big letters and a blinking PRESS ENTER. Nothing else
fn draw_intro(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState) {
    type Rgb = (u8, u8, u8);
    fn mixc(a: Rgb, b: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let part = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
        (part(a.0, b.0), part(a.1, b.1), part(a.2, b.2))
    }
    let pack = |p: Rgb| ((p.0 as u32) << 16) | ((p.1 as u32) << 8) | p.2 as u32;
    const SUN_YELLOW: Rgb = (255, 246, 1);
    const SEA_AQUA: Rgb = (0, 241, 231);
    const SEA_DEEP: Rgb = (0, 112, 108);
    const SKY_STOPS: [Rgb; 5] = [(14, 8, 40), (70, 18, 80), (170, 40, 90), (255, 90, 70), (255, 160, 40)];
    // the five letters of ZWAKE, 4 rows each, the same font as the terminal
    const LETTERS: [[&str; 4]; 5] = [
        ["████", "  █ ", " █  ", "████"],
        ["█   █", "█ █ █", "█ █ █", " █ █ "],
        [" ██ ", "█  █", "████", "█  █"],
        ["█  █", "█ █ ", "██  ", "█  █"],
        ["████", "███ ", "█   ", "████"],
    ];
    const LETTER_COLOURS: [Rgb; 5] = [SUN_YELLOW, (140, 244, 120), SEA_AQUA, (110, 160, 255), (190, 130, 255)];

    let wi = c.w as i32;
    let hi = c.h as i32;
    let lh = fonts.line_h as i32;
    let full = Rect { x: 0, y: 0, w: wi, h: hi };
    hits.items.push((full, HitAction::AdvanceIntro));
    c.rect(full, 0x000000);

    let rise = state.intro.rise;
    let time = state.intro.elapsed;

    // vertical stack: sky, logo, title, prompt, centred in the window
    let unit = 6;
    let logo_scale = if hi >= 680 { 4 } else { 3 };
    let title_scale = if hi >= 680 { 10 } else { 7 };
    let (gw, gh) = grid_dims(COMPASS_32);
    let (logo_w, logo_h) = (gw * logo_scale, gh * logo_scale);
    let title_h = 4 * title_scale;
    let sky_h = ((hi as f32 * 0.40) as i32).clamp(150, 340) / unit * unit;
    let stack = sky_h + 18 + logo_h + 26 + title_h + 30 + lh;
    let top = ((hi - stack) / 2).max(0);

    // Sunrise. One sky pixel is `unit` screen pixels, the maths is the terminal's, scaled to a 20 row sky
    let cols = wi / unit + 1;
    let rows = sky_h / unit;
    let k = rows as f32 / 20.0;
    let width = cols as f32 / k;
    let horizon = 13.0f32;
    let star_mod = (97.0 * k * k) as u32;
    for gy in 0..rows {
        for gx in 0..cols {
            let (fx, fy) = (gx as f32 / k, gy as f32 / k);
            let px: Rgb = if fy >= horizon {
                let depth = fy - horizon;
                let ripple = (fx / 3.2 + depth * 1.9 - time * 2.0).sin();
                if (fx - width / 2.0).abs() < 11.0 - depth + 2.0 * ripple && depth as u32 % 2 == 0 {
                    mixc(SUN_YELLOW, (255, 140, 40), depth / 7.0)
                } else if ripple > 0.75 {
                    SEA_AQUA
                } else if ripple > -0.2 {
                    SEA_DEEP
                } else {
                    (0, 62, 66)
                }
            } else {
                let at = fy / horizon * (SKY_STOPS.len() - 1) as f32;
                let i = (at as usize).min(SKY_STOPS.len() - 2);
                let sky = mixc((8, 6, 24), mixc(SKY_STOPS[i], SKY_STOPS[i + 1], at - i as f32), 0.25 + 0.75 * rise);
                let (cx, cy, radius) = (width / 2.0, horizon + 8.0 - 9.0 * rise, 9.0f32);
                let distance = ((fx - cx) * 0.62).hypot(fy - cy);
                if distance < radius {
                    let edge = if fy < horizon - 3.0 { SUN_YELLOW } else { (255, 150, 30) };
                    mixc((255, 255, 190), edge, distance / radius + 0.2)
                } else if rise > 0.6 && distance < radius + 5.0 && (((fy - cy).atan2(fx - cx) + std::f32::consts::PI) * 9.0) as u32 % 2 == 0 {
                    mixc(sky, SUN_YELLOW, (radius + 5.0 - distance) / 9.0)
                } else if fy < 6.0 && star_mod > 0 && (gx as u32 * 7 + gy as u32 * 31) % star_mod == 0 {
                    mixc((235, 235, 235), sky, rise)
                } else {
                    sky
                }
            };
            c.rect(Rect { x: gx * unit, y: top + gy * unit, w: unit.min(wi - gx * unit), h: unit }, pack(px));
        }
    }

    // Logo and title fade in as the sun comes up
    let fade = ((rise - 0.30) / 0.40).clamp(0.0, 1.0);
    let logo_x = (wi - logo_w) / 2;
    let logo_y = top + sky_h + 18;
    for (ry, line) in COMPASS_32.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        for (rx, ch) in line.bytes().enumerate() {
            let Some(col) = logo_pixel_color(ch) else { continue };
            if ch == b'K' {
                continue;
            }
            c.rect(Rect { x: logo_x + rx as i32 * logo_scale, y: logo_y + ry as i32 * logo_scale, w: logo_scale, h: logo_scale }, mix_rgb(0x000000, col, fade));
        }
    }
    let gap = 2;
    let letters_w: i32 = LETTERS.iter().map(|l| l[0].chars().count() as i32).sum::<i32>() + gap * 4;
    let mut lx = (wi - letters_w * title_scale) / 2;
    let title_y = logo_y + logo_h + 26;
    for (letter, colour) in LETTERS.iter().zip(LETTER_COLOURS) {
        let col = mix_rgb(0x000000, pack(colour), fade);
        for (r, row) in letter.iter().enumerate() {
            for (cx, ch) in row.chars().enumerate() {
                if ch == '█' {
                    c.rect(Rect { x: lx + cx as i32 * title_scale, y: title_y + r as i32 * title_scale, w: title_scale - 1, h: title_scale - 1 }, col);
                }
            }
        }
        lx += (letter[0].chars().count() as i32 + gap) * title_scale;
    }

    // half a second on, half off, once the sun is up
    if rise >= 1.0 && ((time * 2.0) as u32).is_multiple_of(2) {
        c.text_centered(fonts, "PRESS ENTER", title_y + title_h + 30, YELLOW, true, full);
    }
}

fn draw_board_pane(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32)) {
    c.rect(area, pal().chrome);
    let lh = fonts.line_h as i32;

    // Tab strip
    let mut tx = area.x + 8;
    let ty = area.y + 8;
    for tab in BoardTab::ALL {
        let lbl = tab.label();
        let tw = fonts.measure(lbl, state.tab == tab) + 16;
        let tr = Rect { x: tx, y: ty, w: tw, h: 26 };
        let active = state.tab == tab;
        let bg = if tr.contains(mouse.0, mouse.1) { pal().hover } else { pal().chrome };
        let fg = if active { pal().accent } else { pal().muted };
        c.button(fonts, hits, tr, lbl, bg, fg, bg, active, HitAction::SelectTab(tab));
        if active {
            c.rect(Rect { x: tr.x + 8, y: tr.y + tr.h - 2, w: tr.w - 16, h: 2 }, pal().accent);
        }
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
    c.rect(content, pal().chrome);

    match state.tab {
        BoardTab::Today => draw_today_tab(c, fonts, hits, state, content, mouse, lh),
        BoardTab::Tasks => draw_tasks_tab(c, fonts, hits, state, content, mouse, lh),
        BoardTab::Study => draw_study_tab(c, fonts, hits, state, content, mouse, lh),
        BoardTab::Rooms => draw_rooms_tab(c, fonts, hits, state, content, mouse, lh),
        BoardTab::Ops => draw_ops_tab(c, fonts, state, content, lh),
        BoardTab::More => draw_more_tab(c, fonts, hits, state, content, lh),
    }

    if let Some(draft) = &state.draft {
        let dr = Rect { x: area.x + 8, y: content.y + content.h + 6, w: area.w - 16, h: 46 };
        c.round_rect(dr, 10, pal().surface_alt);
        c.text(fonts, draft.kind.hint(), dr.x + 8, dr.y + 4, pal().muted, false, dr);
        let box_clip = Rect { x: dr.x + 8, y: dr.y + 22, w: dr.w - 134, h: lh + 4 };
        c.text(fonts, &draft.text, box_clip.x, box_clip.y, pal().fg, false, box_clip);
        let add_r = Rect { x: dr.x + dr.w - 118, y: dr.y + 10, w: 54, h: 26 };
        let can_r = Rect { x: dr.x + dr.w - 58, y: dr.y + 10, w: 50, h: 26 };
        c.button(fonts, hits, add_r, "Add", pal().button, pal().on_accent, pal().button, true, HitAction::SubmitInline);
        c.button(fonts, hits, can_r, "Esc", pal().surface, pal().muted, pal().border, false, HitAction::CancelInline);
    }
}

fn draw_today_tab(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, mouse: (i32, i32), lh: i32) {
    let mut y = area.y + 8 - (state.board_scroll as i32 * lh);
    let clip = Rect { x: area.x + 2, y: area.y + 2, w: area.w - 4, h: area.h - 4 };
    let today = desk::today_ymd();

    // Month header + quick Plan button
    let mh = format!("{} {}", desk::month_name(state.cal_month), state.cal_year);
    if y >= area.y - 24 && y < area.y + area.h {
        c.button(fonts, hits, Rect { x: area.x + 8, y, w: 26, h: 22 }, "<", pal().chrome, pal().fg, pal().chrome, true, HitAction::PrevMonth);
        c.text(fonts, &mh, area.x + 42, y + 2, pal().accent, true, clip);
        c.button(fonts, hits, Rect { x: area.x + 170, y, w: 26, h: 22 }, ">", pal().chrome, pal().fg, pal().chrome, true, HitAction::NextMonth);
        let ask_r = Rect { x: area.x + area.w - 148, y, w: 140, h: 22 };
        c.button(
            fonts,
            hits,
            ask_r,
            "Plan Day & Week",
            pal().chrome,
            pal().accent,
            pal().chrome,
            true,
            HitAction::AskDeskPreset(format!("Prepare my plan for {} and this week based on my tasks, calendar, and reminders.", state.selected_date)),
        );
    }
    y += 28;

    // 7-column calendar grid
    let (first_wd, days) = desk::month_meta(state.cal_year, state.cal_month);
    let cell_w = ((area.w - 20) / 7).max(26);
    let days_hdr = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
    if y >= area.y - lh && y < area.y + area.h {
        for (i, d) in days_hdr.iter().enumerate() {
            c.text(fonts, d, area.x + 12 + i as i32 * cell_w, y, pal().muted, false, clip);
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
            let bg = if selected { pal().accent } else if cell.contains(mouse.0, mouse.1) { pal().hover } else { pal().chrome };
            let fg = if selected { pal().bg } else if is_today { pal().accent } else if active { pal().accent } else { pal().fg };
            let lbl = if active && !selected { format!("{day}*") } else { format!("{day}") };
            c.button(fonts, hits, cell, &lbl, bg, fg, bg, selected || is_today, HitAction::SelectDay(day));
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
            c.rect(bar, pal().surface_alt);
            let fill = ((bar.w as f32) * (day_done as f32 / day_total as f32)).round() as i32;
            c.rect(Rect { w: fill, ..bar }, if day_done == day_total { GREEN } else { pal().accent });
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
            c.text(fonts, &lbl, area.x + 12, y + 2, pal().accent, false, Rect { w: area.w - 44, ..clip });
            if ev.source == "Main" || ev.source.is_empty() {
                c.button(fonts, hits, Rect { x: area.x + area.w - 28, y, w: 20, h: 20 }, "x", pal().surface, pal().muted, pal().border, false, HitAction::DeleteEvent(idx));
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
                if row.contains(mouse.0, mouse.1) {
                    c.round_rect(row, 8, pal().hover);
                }
                let col = match t.state {
                    TaskState::Empty => pal().fg,
                    TaskState::Half => pal().accent,
                    TaskState::Done => GREEN,
                    TaskState::Removed => pal().dim,
                };
                let badge_r = Rect { x: row.x + 4, y: row.y + 2, w: 30, h: row.h - 4 };
                c.button(fonts, hits, badge_r, t.state.badge(), pal().chrome, col, pal().chrome, true, HitAction::CycleTask(idx));
                let txt = if t.note.is_empty() { t.text.clone() } else { format!("{} · {}", t.text, t.note) };
                c.text(fonts, &txt, badge_r.x + 36, row.y + 4, col, false, Rect { w: row.w - 72, ..clip });
                c.button(fonts, hits, Rect { x: row.x + row.w - 24, y: row.y + 2, w: 20, h: 20 }, "x", pal().chrome, pal().muted, pal().chrome, false, HitAction::DeleteTask(idx));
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
        c.text(fonts, &format!("Focus Timer  {}", state.timer.display()), card.x + 12, card.y + 8, if state.timer.running { GREEN } else { pal().accent }, true, clip);

        let bar_bg = Rect { x: card.x + 12, y: card.y + 30, w: card.w - 24, h: 6 };
        c.rect(bar_bg, pal().bg);
        if state.timer.total_secs > 0 {
            let frac = (state.timer.remaining as f32 / state.timer.total_secs as f32).clamp(0.0, 1.0);
            let fill_w = (bar_bg.w as f32 * frac).round() as i32;
            c.rect(Rect { w: fill_w, ..bar_bg }, if state.timer.running { GREEN } else { pal().accent });
        }

        let mut bx = card.x + 12;
        let by = card.y + 46;
        let toggle_lbl = if state.timer.running { "Pause" } else { "Start" };
        c.button(fonts, hits, Rect { x: bx, y: by, w: 58, h: 24 }, toggle_lbl, pal().button, pal().on_accent, pal().button, true, HitAction::TimerToggle);
        bx += 64;
        c.button(fonts, hits, Rect { x: bx, y: by, w: 54, h: 24 }, "Reset", pal().chrome, pal().fg, pal().chrome, false, HitAction::TimerReset);
        bx += 62;
        for mins in [15u64, 25, 45, 60] {
            if bx + 42 < card.x + card.w - 6 {
                c.button(fonts, hits, Rect { x: bx, y: by, w: 42, h: 24 }, &format!("{mins}m"), pal().chrome, pal().accent, pal().chrome, false, HitAction::TimerPreset(mins));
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
            "Prepare Study Plan",
            pal().chrome,
            pal().accent,
            pal().chrome,
            true,
            HitAction::AskDeskPreset("Help me prepare a study plan for my active study topics and upcoming exams.".into()),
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
                if row.contains(mouse.0, mouse.1) {
                    c.round_rect(row, 8, pal().hover);
                }
                let status = live_stage.unwrap_or(if room.status.is_empty() { "idle" } else { room.status.as_str() });
                let status_col = if live_stage.is_some() {
                    pal().accent
                } else if status == "done" {
                    GREEN
                } else if status == "needs you" {
                    pal().accent
                } else {
                    pal().muted
                };
                c.rect(Rect { x: row.x + 8, y: row.y + 9, w: 6, h: 6 }, status_col);
                c.text(fonts, &format!("{}  ·  {status}", room.name), row.x + 18, row.y + 4, pal().accent, true, Rect { w: row.w - 174, ..clip });
                c.text(fonts, &room.path, row.x + 18, row.y + 6 + lh, pal().muted, false, Rect { w: row.w - 174, ..clip });
                c.button(fonts, hits, Rect { x: row.x + row.w - 150, y: row.y + 8, w: 66, h: 24 }, "Run", pal().button, pal().on_accent, pal().button, true, HitAction::DelegateRoom(idx));
                c.button(fonts, hits, Rect { x: row.x + row.w - 78, y: row.y + 8, w: 48, h: 24 }, "Term", pal().chrome, pal().accent, pal().chrome, false, HitAction::OpenRoom(idx));
                c.button(fonts, hits, Rect { x: row.x + row.w - 24, y: row.y + 10, w: 18, h: 20 }, "x", pal().surface, pal().muted, pal().border, false, HitAction::DeleteRoom(idx));
            }
            y += row.h + 6;
        }
    }

    y += 8;
    if y >= area.y - 24 && y < area.y + area.h {
        c.text(fonts, "DropPoint (drag files onto this window)", area.x + 10, y + 2, pal().accent, true, clip);
        c.button(fonts, hits, Rect { x: area.x + area.w - 100, y, w: 92, h: 22 }, "Open Folder", pal().chrome, pal().fg, pal().chrome, false, HitAction::OpenDropFolder);
    }
    y += 28;

    let drops = state.droppoint_files();
    if drops.is_empty() {
        draw_empty_line(c, fonts, clip, area.x + 12, y, "DropPoint is empty.", lh);
    } else {
        for f in drops {
            if y >= area.y - lh && y < area.y + area.h {
                c.text(fonts, &format!("· {f}"), area.x + 14, y, pal().fg, false, clip);
            }
            y += lh + 4;
        }
    }
}

fn draw_ops_tab(c: &mut Canvas, fonts: &mut Fonts, state: &MainState, area: Rect, lh: i32) {
    let mut y = area.y + 8 - (state.board_scroll as i32 * lh);
    let clip = Rect { x: area.x + 2, y: area.y + 2, w: area.w - 4, h: area.h - 4 };
    c.text(fonts, "Operations (every session and its Foreman)", area.x + 10, y, pal().accent, true, clip);
    y += lh + 10;
    if state.cards.is_empty() {
        draw_empty_line(c, fonts, clip, area.x + 12, y, "No sessions yet. A card appears when a Foreman starts.", lh);
        return;
    }
    for card in &state.cards {
        let row = Rect { x: area.x + 8, y, w: area.w - 16, h: lh * 3 + 14 };
        if row.y + row.h > area.y && row.y < area.y + area.h {
            c.round_rect(row, 8, if card.is_red() { RED_CARD } else { pal().surface_alt });
            let col = match card.state.as_str() {
                "running" => GREEN,
                "waiting" => pal().accent,
                "dead" => pal().fg,
                _ => pal().muted,
            };
            c.rect(Rect { x: row.x + 10, y: row.y + 11, w: 6, h: 6 }, col);
            let inner = Rect { w: row.w - 20, ..clip };
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let quiet = if card.last_ping > 0 { format!("  ·  {}s ago", card.quiet_secs(now)) } else { String::new() };
            c.text(fonts, &format!("{}  ·  {}  ·  {}{quiet}", card.name, card.foreman, card.state), row.x + 22, row.y + 6, pal().accent, true, inner);
            c.text(fonts, &card.task, row.x + 22, row.y + 8 + lh, pal().fg, false, inner);
            let line = if card.wants_you() { format!("Needs you: {}", card.needs_you) } else { format!("{}  ·  {}", card.folder, card.cost) };
            c.text(fonts, &line, row.x + 22, row.y + 10 + lh * 2, if card.wants_you() { pal().accent } else { pal().muted }, false, inner);
        }
        y += row.h + 6;
    }
}

fn draw_more_tab(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, state: &MainState, area: Rect, lh: i32) {
    let mut y = area.y + 12;
    let clip = Rect { x: area.x + 2, y: area.y + 2, w: area.w - 4, h: area.h - 4 };

    c.text(fonts, "Azaroify (Music)", area.x + 12, y, pal().accent, true, clip);
    y += lh + 4;
    let az_msg = if state.azaroify_exe.is_some() {
        "Azaroify detected and ready to dock here."
    } else {
        "Azaroify is not built yet. Its mini-player will dock right here later."
    };
    c.text(fonts, az_msg, area.x + 12, y, pal().muted, false, clip);
    y += lh + 14;

    c.text(fonts, "Calendar Feeds (.ics)", area.x + 12, y, pal().accent, true, clip);
    y += lh + 4;
    c.text(fonts, &format!("{} saved calendar link(s).", state.desk.cal_urls.len()), area.x + 12, y, pal().fg, false, clip);
    c.button(fonts, hits, Rect { x: area.x + area.w - 110, y: y - 2, w: 100, h: 24 }, "+ Add ICS", pal().chrome, pal().accent, pal().chrome, true, HitAction::StartInline(InlineKind::CalUrl));
    y += lh + 16;

    c.text(fonts, "Colour theme", area.x + 12, y, pal().accent, true, clip);
    y += lh + 6;
    let mut tx = area.x + 12;
    for (i, t) in theme::THEMES.iter().enumerate() {
        let on = t.name == theme::resolve(&state.theme_name).name;
        let label = t.name.split(" (").next().unwrap_or(t.name);
        let w = fonts.measure(label, on) + 40;
        if tx + w > area.x + area.w - 8 {
            tx = area.x + 12;
            y += 34;
        }
        let r = Rect { x: tx, y, w, h: 28 };
        c.button(fonts, hits, r, label, if on { pal().sel } else { pal().chrome }, if on { pal().accent } else { pal().fg }, pal().chrome, on, HitAction::PickTheme(i));
        c.round_rect(Rect { x: r.x + 8, y: r.y + 9, w: 10, h: 10 }, 5, theme::Theme::palette(t).accent);
        tx += w + 6;
    }
    y += 44;

    c.text(fonts, "Remote Control & Mobile APK", area.x + 12, y, pal().accent, true, clip);
    y += lh + 4;
    c.text(fonts, "Standalone operations state is ready for remote control and phone sync next.", area.x + 12, y, pal().muted, false, clip);
}

fn draw_section_hdr(c: &mut Canvas, fonts: &mut Fonts, hits: &mut HitMap, area: Rect, clip: Rect, y: i32, title: &str, btn_lbl: &str, kind: InlineKind, lh: i32) -> i32 {
    if y >= area.y - 24 && y < area.y + area.h {
        c.text(fonts, title, area.x + 10, y + 2, pal().accent, true, Rect { w: area.w - 92, ..clip });
        c.button(fonts, hits, Rect { x: area.x + area.w - 78, y, w: 70, h: 22 }, btn_lbl, pal().chrome, pal().accent, pal().chrome, true, HitAction::StartInline(kind));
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
        if row.contains(mouse.0, mouse.1) {
            c.round_rect(row, 8, pal().hover);
        }
        let box_r = Rect { x: row.x + 4, y: row.y + 2, w: 28, h: row.h - 4 };
        c.button(fonts, hits, box_r, if done { "[x]" } else { "[ ]" }, pal().chrome, if done { GREEN } else { pal().fg }, pal().chrome, true, toggle);
        c.text(fonts, text, box_r.x + 34, row.y + 3, if done { pal().muted } else { pal().fg }, false, Rect { w: row.w - 68, ..clip });
        c.button(fonts, hits, Rect { x: row.x + row.w - 24, y: row.y + 2, w: 20, h: 18 }, "x", pal().chrome, pal().muted, pal().chrome, false, delete);
    }
    y + lh + 8
}

fn draw_empty_line(c: &mut Canvas, fonts: &mut Fonts, clip: Rect, x: i32, y: i32, msg: &str, lh: i32) -> i32 {
    if y >= clip.y - lh && y < clip.y + clip.h {
        c.text(fonts, msg, x, y, pal().dim, false, clip);
    }
    y + lh + 6
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn first_run_card_has_a_got_it_button_and_goes_away_once() {
        let Some(mut fonts) = Fonts::load(14.0) else { return };
        let tmp = std::env::temp_dir().join(format!("azaro-main-welcome-{}", std::process::id()));
        let data = tmp.join("data");
        let ws = data.join("main").join("workspace");
        let mut s = MainState::with_paths(data, ws, None, None, true, Arc::new(|| {}));
        s.intro.done = true;
        s.welcome = true;
        let mut buf = vec![0u32; 900 * 600];
        let hits = render(&mut buf, 900, 600, &mut fonts, &mut s, (0, 0));
        assert!(hits.items.iter().any(|(_, a)| *a == HitAction::WelcomeDone), "card needs its button");
        s.finish_welcome();
        assert!(!s.welcome && s.main_dir.join("first-run.done").exists());
        let after = render(&mut buf, 900, 600, &mut fonts, &mut s, (0, 0));
        assert!(!after.items.iter().any(|(_, a)| *a == HitAction::WelcomeDone));
    }

    #[test]
    fn renders_intro_then_all_tabs_without_side_panel_or_rema_at_min_size() {
        let Some(mut fonts) = Fonts::load(14.0) else { return };
        let tmp = std::env::temp_dir().join(format!("azaro-main-draw-{}", std::process::id()));
        let data = tmp.join("data");
        let ws = data.join("main").join("workspace");
        let mut s = MainState::with_paths(data, ws, None, None, true, Arc::new(|| {}));
        let mut buf = vec![0u32; 1180 * 760];

        // Intro renders and exposes full-screen AdvanceIntro hit area
        let intro_hits = render(&mut buf, 1180, 760, &mut fonts, &mut s, (0, 0));
        assert_eq!(intro_hits.hit(100, 100), Some(HitAction::AdvanceIntro));
        assert!(s.intro.advance());
        assert!(s.intro.advance());
        assert!(!s.intro.active());

        for tab in BoardTab::ALL {
            s.tab = tab;
            s.menu_open = true;
            let hits = render(&mut buf, 1180, 760, &mut fonts, &mut s, (0, 0));
            assert!(hits.chat_rect.w > 400, "the chat keeps its room beside the sidebar");
            assert!(hits.items.iter().any(|(_, a)| *a == HitAction::ToggleMenu), "menu can be closed");
            s.menu_open = false;
        }

        // Minimum supported window size 760x520 renders cleanly
        let mut min_buf = vec![0u32; 760 * 520];
        let min_hits = render(&mut min_buf, 760, 520, &mut fonts, &mut s, (0, 0));
        assert!(min_hits.chat_rect.w >= 160);
        let _ = min_hits;
    }

    #[test]
    fn operations_tab_draws_a_card_per_status_file() {
        let Some(mut fonts) = Fonts::load(14.0) else { return };
        let tmp = std::env::temp_dir().join(format!("azaro-main-ops-{}", std::process::id()));
        let data = tmp.join("data");
        let ws = data.join("main").join("workspace");
        std::fs::create_dir_all(data.join("status")).unwrap();
        std::fs::write(data.join("status").join("azaro"), crate::board::tests::FIXTURE_A).unwrap();
        std::fs::write(data.join("status").join("uni"), "state: dead").unwrap();
        let mut s = MainState::with_paths(data, ws, None, None, true, Arc::new(|| {}));
        s.intro.done = true;
        s.tab = BoardTab::Ops;
        s.menu_open = true;
        s.refresh_cards();
        assert_eq!(s.cards.len(), 2);
        let mut buf = vec![0u32; 1180 * 760];
        render(&mut buf, 1180, 760, &mut fonts, &mut s, (0, 0));
        assert!(buf.contains(&RED_CARD), "the dead session shows a red card");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn save_png(buf: &[u32], w: u32, h: u32, name: &str) -> std::path::PathBuf {
        let rgba: Vec<u8> = buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        let pixmap = tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(w, h).unwrap()).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/research/frames");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        pixmap.save_png(&path).unwrap();
        path
    }

    #[test]
    fn menu_views_have_no_boxes_and_frames_are_saved_for_each_theme() {
        let Some(mut fonts) = Fonts::load(14.0) else { return };
        let tmp = std::env::temp_dir().join(format!("azaro-main-frames-{}", std::process::id()));
        let data = tmp.join("data");
        let ws = data.join("main").join("workspace");
        let mut s = MainState::with_paths(data, ws, None, None, true, Arc::new(|| {}));
        s.intro.done = true;
        s.menu_open = true;
        for (kind, text) in [
            (InlineKind::DayPlan, "09:00 | Read chapter 3"),
            (InlineKind::Task, "Send the report | by noon"),
            (InlineKind::Study, "Operating systems | uni | scheduling"),
            (InlineKind::Room, "Azaro => D:/AZ/Azaro"),
        ] {
            s.draft = Some(crate::state::InlineDraft { kind, text: text.into() });
            s.submit_draft();
        }
        let (w, h) = (1180usize, 760usize);
        let mut buf = vec![0u32; w * h];
        for (tab, name) in [(BoardTab::Today, "calendar"), (BoardTab::Tasks, "tasks"), (BoardTab::Study, "study"), (BoardTab::Rooms, "projects"), (BoardTab::Ops, "operations"), (BoardTab::More, "more")] {
            s.tab = tab;
            render(&mut buf, w, h, &mut fonts, &mut s, (0, 0));
            // the content under the tab strip: no outline colour anywhere, so no box is drawn
            let outline = pal().border;
            let boxed = (130..h).any(|y| (w - 520..w).any(|x| buf[y * w + x] == outline));
            assert!(!boxed, "{name} view draws a box");
            assert!(save_png(&buf, w as u32, h as u32, &format!("menu-{name}.png")).exists());
        }
        for (i, theme) in theme::THEMES.iter().enumerate() {
            s.pick_theme(i);
            s.tab = BoardTab::More;
            render(&mut buf, w, h, &mut fonts, &mut s, (0, 0));
            assert_eq!(buf[5 * w + w - 5], theme.palette().chrome, "{} paints the drawer", theme.name);
            save_png(&buf, w as u32, h as u32, &format!("theme-{}.png", i + 1));
        }
        s.theme_name = "no such theme".into();
        render(&mut buf, w, h, &mut fonts, &mut s, (0, 0));
        assert_eq!(buf[5 * w + w - 5], theme::THEMES[0].palette().chrome);
    }
}
