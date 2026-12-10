//! Layout of the settings window (sidebar and cards) and of the recording bar.

use crate::draw::*;
use crate::font::Fonts;

pub const BAR_W: f32 = 220.0;
pub const BAR_H: f32 = 44.0;
pub const BARS: usize = 14;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    General,
    Models,
    History,
    Log,
    About,
}

pub const PAGES: [(Page, &str); 5] = [(Page::General, "General"), (Page::Models, "Models"), (Page::History, "History"), (Page::Log, "Log Keeper"), (Page::About, "About")];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Open(Page),
    Hotkey,
    Mode,
    Language,
    Mic,
    Words,
    Autostart,
    History,
    KeepClipboard,
    Unload,
    Model(usize),
    Copy(usize),
    ClearHistory,
    Meeting,
    Summarize,
    SummaryModel,
    OpenNotes,
}

pub enum Value {
    /// A choice that moves to the next one on click
    Choice(String),
    Switch(bool),
    /// Plain row, the label is the content
    None,
    /// Names the group of rows under it, drawn outside the cards
    Heading,
}

pub struct Row {
    pub label: String,
    pub value: Value,
    pub action: Option<Action>,
}

pub struct View<'a> {
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub page: Page,
    pub rows: &'a [Row],
    pub scroll: i32,
    pub mouse: (i32, i32),
    pub status: &'a str,
    pub error: bool,
}

#[derive(Default)]
pub struct Hits {
    pub items: Vec<(Rect, Action)>,
    pub max_scroll: i32,
}

pub fn render(cv: &mut Canvas, fonts: &mut Fonts, v: &View) -> Hits {
    let s = |n: i32| (n as f32 * v.scale).round() as i32;
    let mut hits = Hits::default();
    let line = fonts.line_h as i32;
    let side = s(170);
    let (mx, my) = v.mouse;

    cv.rect(Rect { x: 0, y: 0, w: v.w, h: v.h }, BG);

    // Content first, so the header and footer cover rows scrolled past them
    let left = side + s(24);
    let width = (v.w - left - s(24)).max(0);
    let top = s(60);
    let bottom = v.h - s(36);
    let row_h = s(46);
    let total = v.rows.len() as i32 * row_h;
    hits.max_scroll = (total - (bottom - top)).max(0);
    let scroll = v.scroll.clamp(0, hits.max_scroll);
    // One card behind each run of rows between headings
    let mut start = 0;
    for run in v.rows.split(|r| matches!(r.value, Value::Heading)) {
        if !run.is_empty() {
            let y = top - scroll + start as i32 * row_h;
            cv.round(Rect { x: left, y, w: width, h: run.len() as i32 * row_h }, s(8), SURFACE);
        }
        start += run.len() + 1;
    }
    for (i, row) in v.rows.iter().enumerate() {
        let r = Rect { x: left, y: top - scroll + i as i32 * row_h, w: width, h: row_h };
        if r.y + r.h <= top || r.y >= bottom {
            continue;
        }
        if let Value::Heading = row.value {
            cv.text(fonts, &row.label, r.x + s(2), r.y + r.h - line - s(8), MUTED, true, r.w);
            continue;
        }
        let hover = row.action.is_some() && r.contains(mx, my) && my >= top && my < bottom;
        if hover {
            cv.round(r, s(8), HOVER);
        }
        if i > 0 && !matches!(v.rows[i - 1].value, Value::Heading) {
            cv.rect(Rect { x: r.x + s(14), y: r.y, w: r.w - s(28), h: 1 }, BORDER);
        }
        let ty = r.y + (r.h - line) / 2;
        let right = r.x + r.w - s(14);
        let mut label_w = r.w - s(28);
        match &row.value {
            Value::Choice(text) => {
                let tw = fonts.measure(text, false).min(r.w * 3 / 5);
                let chip = Rect { x: right - tw - s(20), y: r.y + s(9), w: tw + s(20), h: r.h - s(18) };
                cv.round(chip, s(6), SELECTION);
                cv.text(fonts, text, chip.x + s(10), ty, FG, false, tw);
                label_w = chip.x - r.x - s(24);
            }
            Value::Switch(on) => {
                let track = Rect { x: right - s(36), y: r.y + (r.h - s(20)) / 2, w: s(36), h: s(20) };
                cv.round(track, s(10), if *on { YELLOW } else { SELECTION });
                let knob_x = if *on { track.x + s(18) } else { track.x + s(2) };
                cv.round(Rect { x: knob_x, y: track.y + s(2), w: s(16), h: s(16) }, s(8), if *on { BG } else { MUTED });
                label_w = track.x - r.x - s(24);
            }
            Value::None | Value::Heading => {}
        }
        cv.text(fonts, &row.label, r.x + s(14), ty, FG, false, label_w);
        if let Some(a) = row.action {
            let y = r.y.max(top);
            hits.items.push((Rect { y, h: (r.y + r.h).min(bottom) - y, ..r }, a));
        }
    }

    // Header
    cv.rect(Rect { x: side, y: 0, w: v.w - side, h: top }, BG);
    let title = PAGES.iter().find(|(p, _)| *p == v.page).map_or("", |(_, n)| n);
    cv.text(fonts, title, left, s(22), FG, true, width);
    if v.page == Page::History && v.rows.iter().any(|r| r.action.is_some()) {
        let label = "Clear all";
        let tw = fonts.measure(label, false);
        let chip = Rect { x: left + width - tw - s(20), y: s(16), w: tw + s(20), h: line + s(10) };
        cv.round(chip, s(6), if chip.contains(mx, my) { HOVER } else { SURFACE });
        cv.text(fonts, label, chip.x + s(10), s(21), MUTED, false, tw);
        hits.items.push((chip, Action::ClearHistory));
    }

    // Footer
    cv.rect(Rect { x: side, y: bottom, w: v.w - side, h: v.h - bottom }, BG);
    cv.text(fonts, v.status, left, bottom + (s(36) - line) / 2, if v.error { RED } else { MUTED }, false, width);

    // Sidebar
    cv.rect(Rect { x: 0, y: 0, w: side, h: v.h }, CHROME);
    cv.rect(Rect { x: side - 1, y: 0, w: 1, h: v.h }, BORDER);
    cv.text(fonts, "Azaro", s(22), s(22), YELLOW, true, side - s(30));
    let azaro_w = fonts.measure("Azaro ", true);
    cv.text(fonts, "Voice", s(22) + azaro_w, s(22), AQUA, true, side - azaro_w - s(30));
    for (i, (page, name)) in PAGES.iter().enumerate() {
        let r = Rect { x: s(10), y: s(60) + i as i32 * s(38), w: side - s(20), h: s(34) };
        let on = *page == v.page;
        if on {
            cv.round(r, s(7), YELLOW);
        } else if r.contains(mx, my) {
            cv.round(r, s(7), HOVER);
        }
        cv.text(fonts, name, r.x + s(12), r.y + (r.h - line) / 2, if on { BG } else { FG }, on, r.w - s(20));
        hits.items.push((r, Action::Open(*page)));
    }
    hits
}

pub enum Bar<'a> {
    /// The flag marks hands free, locked by a double tap
    Listening(&'a [f32; BARS], bool),
    Working,
    Message(&'a str),
}

pub fn render_bar(cv: &mut Canvas, fonts: &mut Fonts, scale: f32, bar: &Bar) {
    let s = |n: i32| (n as f32 * scale).round() as i32;
    let (w, h) = (cv.w as i32, cv.h as i32);
    let ty = (h - fonts.line_h as i32) / 2;
    cv.rect(Rect { x: 0, y: 0, w, h }, BG);
    let edge = match bar {
        Bar::Listening(..) => YELLOW,
        Bar::Working => AQUA,
        Bar::Message(_) => RED,
    };
    cv.round(Rect { x: 0, y: 0, w, h }, h / 2, edge);
    cv.round(Rect { x: s(2), y: s(2), w: w - s(4), h: h - s(4) }, h / 2, CHROME);
    match bar {
        Bar::Listening(levels, locked) => {
            cv.round(Rect { x: s(18), y: h / 2 - s(5), w: s(10), h: s(10) }, s(5), RED);
            let shown = if *locked { BARS / 2 } else { BARS };
            for (i, level) in levels[BARS - shown..].iter().enumerate() {
                // Speech sits low on a linear scale, the square root makes it visible
                let amount = (level.sqrt() * 2.4).min(1.0);
                let bh = s(4) + (amount * s(22) as f32) as i32;
                cv.round(Rect { x: s(42) + i as i32 * s(11), y: (h - bh) / 2, w: s(5), h: bh }, s(2), YELLOW);
            }
            if *locked {
                let x = s(42) + shown as i32 * s(11) + s(8);
                cv.text(fonts, "Hands free", x, ty, FG, false, w - x - s(10));
            }
        }
        // Shape differs too, since yellow and aqua are close for some eyes
        Bar::Working => {
            let x = (w - fonts.measure("Writing…", true)) / 2;
            cv.text(fonts, "Writing…", x, ty, AQUA, true, w - s(24));
        }
        Bar::Message(m) => cv.text(fonts, m, s(18), ty, FG, false, w - s(36)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save(buf: &[u32], w: usize, h: usize, path: &str) {
        let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
        for (px, c) in pm.data_mut().chunks_exact_mut(4).zip(buf) {
            px.copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255]);
        }
        pm.save_png(path).unwrap();
    }

    /// `VOICE_SHOTS=folder cargo test --release shots -- --ignored` saves every screen as a PNG
    #[test]
    #[ignore]
    fn shots() {
        let dir = std::env::var("VOICE_SHOTS").expect("VOICE_SHOTS");
        let mut fonts = Fonts::load(14.0).unwrap();
        let row = |label: &str, value, action| Row { label: label.into(), value, action: Some(action) };
        let general = [
            row("Talk key", Value::Choice("Ctrl+Space".into()), Action::Hotkey),
            row("Microphone", Value::Choice("System default".into()), Action::Mic),
            row("Start with Windows", Value::Switch(false), Action::Autostart),
            row("Keep history", Value::Switch(true), Action::History),
        ];
        let heading = |label: &str| Row { label: label.into(), value: Value::Heading, action: None };
        let history = [
            heading("Yesterday"),
            row("مرحبا، هذه تجربة للكتابة بالصوت", Value::None, Action::Copy(0)),
            heading("Today"),
            row("And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.", Value::None, Action::Copy(1)),
            row("افتح ملف README وحدثه", Value::None, Action::Copy(2)),
        ];
        let (w, h) = (720, 480);
        for (name, page, rows) in [("general", Page::General, &general[..]), ("history", Page::History, &history[..])] {
            let mut buf = vec![0; w * h];
            let view = View { w: w as i32, h: h as i32, scale: 1.0, page, rows, scroll: 0, mouse: (0, 0), status: "Hold Ctrl+Space to talk", error: false };
            render(&mut Canvas { buf: &mut buf, w, h }, &mut fonts, &view);
            save(&buf, w, h, &format!("{dir}/{name}.png"));
        }
        let mut levels = [0.0; BARS];
        for (i, l) in levels.iter_mut().enumerate() {
            *l = ((i * 7 % BARS) as f32 / BARS as f32).powi(2) * 0.2;
        }
        let (w, h) = (BAR_W as usize, BAR_H as usize);
        for (name, bar) in [("listening", Bar::Listening(&levels, false)), ("locked", Bar::Listening(&levels, true)), ("writing", Bar::Working), ("message", Bar::Message("Heard nothing"))] {
            let mut buf = vec![0; w * h];
            render_bar(&mut Canvas { buf: &mut buf, w, h }, &mut fonts, 1.0, &bar);
            save(&buf, w, h, &format!("{dir}/{name}.png"));
        }
    }
}
