// How HQ looks: the sunrise, a desk per AI, the meeting room, your inbox
use crate::app::{App, DeskFocus, DeskGeom, Overlay};
use crate::complete;
use crate::input;
use crate::limits::resets_in;
use crate::logo;
use crate::options;
use crate::team::{Kind, Member, display};
use crate::desk::{self, DeskLayout, TaskState};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use serde_json::Value;

type Rgb = (u8, u8, u8);
const ZW_BG: Rgb = (0, 0, 0);    // True black
const ZW_ACCENT: Rgb = (255, 246, 1);  // Yellow #FFF601
const ZW_RED: Rgb = (255, 77, 94);
const ZW_GREEN: Rgb = (61, 255, 122);
const ZW_GREY: Rgb = (118, 118, 118);
const ZW_WHITE: Rgb = (235, 235, 235);
const ZW_AQUA: Rgb = (0, 241, 231);
const ZW_DEEP: Rgb = (0, 112, 108);

fn rgb(c: Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

fn fg(c: Rgb) -> Style {
    Style::new().fg(rgb(c))
}

fn tag(text: impl Into<String>, colour: Rgb) -> Span<'static> {
    Span::styled(format!(" {} ", text.into()), Style::new().fg(Color::Black).bg(rgb(colour)).bold())
}

fn colour_of(kind: Kind) -> Rgb {
    match kind {
        Kind::Claude => (255, 138, 92),
        Kind::Gemini => (110, 160, 255),
        Kind::Codex => ZW_GREEN,
    }
}

/// Text from an AI can hold escape codes or direction marks that would fake what is being approved
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|&c| c == '\n' || !(c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')))
        .collect()
}

/// The chat is not a markdown page. The rules ask for plain words, this catches what slips through
pub fn plain(text: &str) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let mut line = line.replace("**", "").replace('`', "");
            let heading = line.trim_start().trim_start_matches('#');
            if line.trim_start().starts_with('#') && heading.starts_with(' ') {
                line = heading.trim_start().into();
            }
            // [name](file:///long/path) reads as just the name
            while let Some(middle) = line.find("](file:") {
                let (Some(open), Some(close)) = (line[..middle].rfind('['), line[middle..].find(')')) else { break };
                line = format!("{}{}{}", &line[..open], &line[open + 1..middle], &line[middle + close + 1..]);
            }
            line
        })
        .collect();
    lines.join("\n")
}

pub fn short(text: &str) -> String {
    let one_line = clean(text).replace('\n', " ");
    if one_line.chars().count() > 100 { format!("{}...", one_line.chars().take(100).collect::<String>()) } else { one_line }
}

/// What you are about to approve: every field, the command always whole
pub fn details(input: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for (key, value) in input.as_object().into_iter().flatten() {
        let text = clean(&value.as_str().map(String::from).unwrap_or_else(|| value.to_string()));
        let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
        // agy calls it CommandLine
        let shown = if key.to_lowercase().contains("command") { lines.len() } else { lines.len().min(40) };
        out.push(format!("{}:", clean(key)));
        out.extend(lines[..shown].iter().map(|l| format!("  {l}")));
        if shown < lines.len() {
            out.push(format!("  ({} more lines not shown)", lines.len() - shown));
        }
    }
    out
}

/// Cuts into rows of `width`, so we know exactly how many rows there are to scroll
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    text.split('\n')
        .flat_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            if chars.is_empty() {
                return vec![String::new()];
            }
            let mut rows = Vec::new();
            let mut from = 0;
            while from < chars.len() {
                let mut to = (from + width).min(chars.len());
                // break at the last space when there is one, a long path is just cut
                if to < chars.len() {
                    if let Some(space) = chars[from..to].iter().rposition(|c| *c == ' ').filter(|at| *at > width / 2) {
                        to = from + space + 1;
                    }
                }
                rows.push(chars[from..to].iter().collect());
                from = to;
            }
            rows
        })
        .collect()
}

fn panel(title: &str, colour: Rgb) -> Block<'static> {
    Block::bordered().border_type(BorderType::Rounded).border_style(fg(colour)).title(Line::from(tag(title, colour)))
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let part = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    (part(a.0, b.0), part(a.1, b.1), part(a.2, b.2))
}

const SKY_ROWS: u16 = 10;
const FONT: [[&str; 4]; 5] = [
    ["████", "  █ ", " █  ", "████"],
    ["█   █", "█ █ █", "█ █ █", " █ █ "],
    [" ██ ", "█  █", "████", "█  █"],
    ["█  █", "█ █ ", "██  ", "█  █"],
    ["████", "███ ", "█   ", "████"],
];

/// Each character cell holds two pixels (a half block), so a 10 row sky is 20 pixels tall. rise goes 0 to 1, time is in seconds
pub fn sunrise(area: Rect, buffer: &mut Buffer, rise: f32, time: f32) {
    let width = area.width as f32;
    let horizon = 13.0f32;
    let stops: [Rgb; 5] = [(14, 8, 40), (70, 18, 80), (170, 40, 90), (255, 90, 70), (255, 160, 40)];
    let pixel = |x: u16, y: u16| -> Rgb {
        let (fx, fy) = (x as f32, y as f32);
        if fy >= horizon {
            let depth = fy - horizon;
            let ripple = (fx / 3.2 + depth * 1.9 - time * 2.0).sin();
            if (fx - width / 2.0).abs() < 11.0 - depth + 2.0 * ripple && depth as u32 % 2 == 0 {
                return mix(ZW_ACCENT, (255, 140, 40), depth / 7.0);
            }
            return if ripple > 0.75 { ZW_AQUA } else if ripple > -0.2 { ZW_DEEP } else { (0, 62, 66) };
        }
        let at = fy / horizon * (stops.len() - 1) as f32;
        let i = (at as usize).min(stops.len() - 2);
        let sky = mix((8, 6, 24), mix(stops[i], stops[i + 1], at - i as f32), 0.25 + 0.75 * rise);
        let (cx, cy, radius) = (width / 2.0, horizon + 8.0 - 9.0 * rise, 9.0f32);
        let distance = ((fx - cx) * 0.62).hypot(fy - cy);
        if distance < radius {
            let edge = if fy < horizon - 3.0 { ZW_ACCENT } else { (255, 150, 30) };
            return mix((255, 255, 190), edge, distance / radius + 0.2);
        }
        if rise > 0.6 && distance < radius + 5.0 && (((fy - cy).atan2(fx - cx) + std::f32::consts::PI) * 9.0) as u32 % 2 == 0 {
            return mix(sky, ZW_ACCENT, (radius + 5.0 - distance) / 9.0);
        }
        if y < 6 && (x as u32 * 7 + y as u32 * 31) % 97 == 0 {
            return mix(ZW_WHITE, sky, rise);
        }
        sky
    };
    for row in 0..SKY_ROWS.min(area.height) {
        for column in 0..area.width {
            buffer[(area.x + column, area.y + row)].set_char('▀').set_fg(rgb(pixel(column, row * 2))).set_bg(rgb(pixel(column, row * 2 + 1)));
        }
    }
}

pub const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
pub const NEWS: &str = "Enter is instant, parallel agents get your rules, and zwake foreman runs cheap agents at once";

/// Keyed on both the version and line so either a bump or a rewording shows once
pub fn seen_key() -> String {
    format!("{VERSION}: {NEWS}")
}

pub fn whats_new(seen: &str) -> Option<&'static str> {
    (seen.trim() != seen_key()).then_some(NEWS)
}

pub fn splash(frame: &mut Frame, rise: f32, time: f32) {
    let area = frame.area();
    // the big logo when the window is tall enough for it, else the small one, else none
    let mark = [(34, logo::BIG), (26, logo::SMALL)].into_iter().find(|(tall, _)| area.height >= *tall).map(|(_, grid)| grid);
    let [_, sky, logo_area, title, hello, news, press, _] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(SKY_ROWS),
        Constraint::Length(mark.map_or(0, |grid| logo::size(grid).1 + 1)),
        Constraint::Length(5),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(area);
    sunrise(sky, frame.buffer_mut(), rise, time);
    if let Some(grid) = mark {
        // one empty row between the sea and the logo
        let below = Rect { y: logo_area.y + 1, height: logo_area.height.saturating_sub(1), ..logo_area };
        logo::draw(grid, below, frame.buffer_mut());
    }
    let colours = [ZW_ACCENT, (140, 244, 120), ZW_AQUA, (110, 160, 255), (190, 130, 255)];
    let mut rows = vec![Line::from("")];
    rows.extend((0..4).map(|r| Line::from(FONT.iter().zip(colours).map(|(letter, c)| Span::styled(format!("{}  ", letter[r]), fg(c))).collect::<Vec<_>>())));
    frame.render_widget(Paragraph::new(rows).centered(), title);
    frame.render_widget(Paragraph::new(format!("good morning, Eng.Awni · {VERSION}")).style(fg(ZW_GREY)).centered(), hello);
    let highlight = format!("new: {NEWS}");
    // skip when narrow so the highlight cannot wrap into the PRESS ENTER row
    if area.width as usize >= highlight.chars().count() {
        frame.render_widget(Paragraph::new(highlight).style(fg(ZW_AQUA)).centered(), news);
    }
    // half a second on, half off, once the sun is up
    if rise >= 1.0 && (time * 2.0) as u32 % 2 == 0 {
        frame.render_widget(Paragraph::new("▶ PRESS ENTER ◀").style(fg(ZW_ACCENT).bold()).centered(), press);
    }
}

fn state_of(member: &Member, app: &App, tick: usize) -> (String, Rgb) {
    const SPIN: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
    if app.ask.as_ref().is_some_and(|a| a.who == member.name) {
        ("● needs you".into(), ZW_ACCENT)
    } else if let Some(since) = member.working_since {
        (format!("{} working {}s", SPIN[tick % SPIN.len()], since.elapsed().as_secs()), ZW_AQUA)
    } else if !member.kind.wired() {
        ("○ not wired yet".into(), ZW_GREY)
    } else if member.banned {
        ("✖ banned".into(), ZW_RED)
    } else if member.muted {
        ("○ muted".into(), ZW_GREY)
    } else if member.alive {
        ("● ready".into(), ZW_GREEN)
    } else {
        ("○ asleep".into(), ZW_GREY)
    }
}

fn limit_line(member: &Member, index: usize, width: usize) -> Line<'static> {
    let Some(limit) = member.limits.get(index) else {
        let text = if index == 0 && member.limits.is_empty() { "limits ..." } else { "" };
        return Line::styled(text.to_string(), fg(ZW_GREY));
    };
    let cells = 8;
    let full = (limit.left as usize * cells).div_ceil(100);
    let colour = if limit.left <= 15 { ZW_RED } else if limit.left <= 40 { ZW_ACCENT } else { ZW_GREEN };
    let mut spans = vec![
        Span::styled(format!("{:<5}", limit.label), fg(ZW_GREY)),
        Span::styled("▰".repeat(full), fg(colour)),
        Span::styled("▱".repeat(cells - full), fg(ZW_GREY)),
        Span::styled(format!(" {:>3}%", limit.left), fg(colour)),
    ];
    if width >= 24 {
        spans.push(Span::styled(format!(" ↻{}", resets_in(limit.resets)), fg(ZW_GREY)));
    }
    Line::from(spans)
}

fn crown(member: &Member) -> &'static str {
    if member.promoted { "♛ " } else { "" }
}

/// Yellow needs you, green is done and not read yet
fn ring_of(member: &Member, app: &App) -> Option<Rgb> {
    let (needs, _) = member.ring.filter(|_| app.options.rings)?;
    Some(if needs { ZW_ACCENT } else { ZW_GREEN })
}

/// A desk narrower than this can't show its limits
const DESK: u16 = 24;

fn nobody(frame: &mut Frame, area: Rect) {
    let lines = vec![Line::from(""), Line::styled(" nobody is here yet", fg(ZW_GREY)), Line::styled(" /add name model   or   /resume", fg(ZW_ACCENT))];
    frame.render_widget(Paragraph::new(lines), area);
}

fn desks(frame: &mut Frame, area: Rect, app: &App, tick: usize) {
    let columns = Layout::horizontal(vec![Constraint::Fill(1); app.members()]).split(area);
    for (member, &column) in app.team.iter().filter(|m| !m.is_doctor()).zip(columns.iter()) {
        let colour = if member.alive { colour_of(member.kind) } else { ZW_GREY };
        let mut block = panel(&format!("{}{}", crown(member), member.name.to_uppercase()), colour);
        if let Some(ring) = ring_of(member, app) {
            block = block.border_type(BorderType::Thick).border_style(fg(ring));
        }
        if member.kind.trusted() {
            block = block.title_bottom(Line::from(tag("WARNS IF RISKY", ZW_RED)));
        }
        let inner = block.inner(column);
        let (state, state_colour) = state_of(member, app, tick);
        let file = member.last_file.rsplit(['\\', '/']).next().unwrap_or("-");
        let lines = vec![
            Line::styled(state, fg(state_colour)),
            Line::styled(format!("{} · {}", member.role(), member.model_label()), fg(ZW_WHITE)),
            Line::styled(format!("turns {} · {file}", member.turns), fg(ZW_GREY)),
            limit_line(member, 0, inner.width as usize),
            limit_line(member, 1, inner.width as usize),
        ];
        frame.render_widget(Paragraph::new(lines).block(block), column);
    }
}

/// For narrow windows or a big team: one line per AI with its first limit
fn desk_rows(frame: &mut Frame, area: Rect, app: &App, tick: usize) {
    // shortcut: a team taller than this area is cut off, F2 still lists everyone; scroll it if teams get that big
    let lines: Vec<Line> = app
        .team
        .iter()
        .filter(|m| !m.is_doctor())
        .map(|member| {
            let (state, state_colour) = state_of(member, app, tick);
            let name = format!("{}{}", crown(member), member.name.to_uppercase());
            let mut spans = vec![tag(format!("{name:<8}"), ring_of(member, app).unwrap_or(colour_of(member.kind))), Span::styled(format!(" {state:<17}"), fg(state_colour))];
            spans.extend(limit_line(member, 0, 0).spans);
            if member.kind.trusted() {
                spans.push(Span::styled(" WARNS IF RISKY", fg(ZW_RED)));
            }
            Line::from(spans)
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn title_of(app: &App, chat: usize) -> (String, Rgb) {
    if let Some(group) = app.group_at(chat) {
        return (format!("#{}", app.groups[group].name.to_uppercase()), ZW_ACCENT);
    }
    match chat.checked_sub(1).map(|i| &app.team[i]) {
        Some(m) => (format!("{}{}", crown(m), m.name.to_uppercase()), colour_of(m.kind)),
        None => ("GLOBAL".into(), ZW_AQUA),
    }
}

fn tabs(frame: &mut Frame, area: Rect, app: &App) {
    let mut all: Vec<(Span, usize)> = Vec::new();
    for (chat, room) in app.rooms.iter().enumerate() {
        let (name, colour) = title_of(app, chat);
        let mark = if room.needs_you { " !" } else if room.unread { " •" } else { "" };
        let span = if chat == app.chat { tag(format!("{name}{mark}"), colour) } else { Span::styled(format!(" {name}{mark} "), fg(if mark.is_empty() { ZW_GREY } else { colour })) };
        let width = span.width() + 2;
        all.push((span, width));
    }
    // with many tabs, drop the first ones until the open one fits
    let mut from = 0;
    while from < app.chat && all[from..=app.chat].iter().map(|(_, w)| w).sum::<usize>() + 1 > area.width as usize {
        from += 1;
    }
    let mut spans = vec![Span::raw(if from > 0 { "‹" } else { " " })];
    for (span, _) in all.into_iter().skip(from) {
        spans.push(span);
        spans.push(Span::raw("  "));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn room(frame: &mut Frame, area: Rect, app: &mut App) {
    let block = match app.group_at(app.chat) {
        Some(g) => {
            let group = &app.groups[g];
            panel(&format!("Chat {} · GROUP {} · {} runs it · {}", app.chat_id(), group.name.to_uppercase(), display(&group.lead), group.members.join(", ")), ZW_ACCENT)
        }
        None => match app.chat.checked_sub(1) {
            None => panel(&format!("Chat {} · GLOBAL CHAT", app.chat_id()), ZW_AQUA),
            Some(i) => panel(&format!("Chat {} · PRIVATE WITH {}", app.chat_id(), display(&app.team[i].name).to_uppercase()), colour_of(app.team[i].kind)),
        },
    };
    // no side borders, so selecting chat text with the mouse copies no frame
    let block = block.borders(Borders::TOP | Borders::BOTTOM);
    let inner = block.inner(area);
    let mut rows: Vec<Line> = Vec::new();
    // which turn each row's "..." opens
    let mut dots: Vec<Option<u64>> = Vec::new();
    for line in &app.rooms[app.chat].lines {
        let colour = line.who.map_or(if line.label.starts_with("Eng.") { ZW_ACCENT } else { ZW_GREY }, colour_of);
        let label = format!("{} ", line.label);
        let indent = label.chars().count().min(inner.width as usize / 2);
        let quiet = line.label == "·";
        let text_style = fg(if quiet { ZW_GREY } else { ZW_WHITE });
        // done here and not on arrival, a ** can be split between two pieces of a reply
        let text = if line.who.is_some() && !quiet { plain(&line.text) } else { line.text.clone() };
        let room = (inner.width as usize).saturating_sub(indent);
        for (i, row) in wrap(&text, room).into_iter().enumerate() {
            let lead = if i == 0 { label.clone() } else { " ".repeat(indent) };
            rows.push(Line::from(vec![Span::styled(lead, fg(colour).bold()), Span::styled(row, text_style)]));
        }
        dots.resize(rows.len(), None);
        if line.done.is_empty() {
            continue;
        }
        let mark = Span::styled(if line.open { " ▾ ..." } else { " ..." }, fg(ZW_ACCENT).bold());
        if rows.last().is_some_and(|r| r.width() + mark.width() <= inner.width as usize) {
            rows.last_mut().into_iter().for_each(|r| r.spans.push(mark.clone()));
            dots.pop();
        } else {
            rows.push(Line::from(vec![Span::raw(" ".repeat(indent)), mark]));
        }
        dots.push(Some(line.turn));
        if line.open {
            for action in &line.done {
                rows.extend(wrap(&format!("⚙ {action}"), room).into_iter().map(|r| Line::from(vec![Span::raw(" ".repeat(indent)), Span::styled(r, fg(ZW_GREY))])));
            }
            dots.resize(rows.len(), None);
        }
    }
    let height = inner.height as usize;
    app.back = app.back.min(rows.len().saturating_sub(height));
    let end = rows.len() - app.back;
    app.hits = dots[end.saturating_sub(height)..end].iter().enumerate().filter_map(|(y, turn)| Some((inner.y + y as u16, (*turn)?))).collect();
    let shown: Vec<Line> = rows.drain(end.saturating_sub(height)..end).collect();
    let block = if app.back > 0 { block.title_bottom(Line::from(tag("↓ more below", ZW_ACCENT)).right_aligned()) } else { block };
    frame.render_widget(Paragraph::new(shown).block(block), area);
}

fn inbox_rows(app: &App, width: usize) -> Vec<String> {
    app.ask.as_ref().map_or(Vec::new(), |ask| ask.details.iter().flat_map(|d| wrap(d, width)).collect())
}

fn inbox(frame: &mut Frame, area: Rect, app: &mut App) {
    let rows = inbox_rows(app, area.width.saturating_sub(2) as usize);
    let kind = app.ask.as_ref().and_then(|a| app.team.iter().find(|m| m.name == a.who)).map_or(Kind::Claude, |m| m.kind);
    let Some(ask) = app.ask.as_mut() else { return };
    let block = panel("YOUR INBOX", ZW_ACCENT);
    let height = block.inner(area).height.saturating_sub(2) as usize;
    ask.scroll = ask.scroll.min(rows.len().saturating_sub(height));
    ask.seen_end |= height > 0 && ask.scroll + height >= rows.len();
    let mut lines = vec![Line::from(vec![
        Span::styled(ask.who.to_uppercase(), fg(colour_of(kind)).bold()),
        Span::styled(format!(" wants {}", ask.name), fg(ZW_WHITE).bold()),
    ])];
    lines.extend(rows.iter().skip(ask.scroll).take(height).map(|r| Line::styled(r.clone(), fg(ZW_WHITE))));
    let mut keys = vec![if ask.seen_end { tag("y allow", ZW_GREEN) } else { tag("↓ read to the end", ZW_GREY) }, Span::raw("  "), tag("n refuse", ZW_RED)];
    if !app.input.is_empty() {
        keys.push(Span::styled("  Esc clears your line first", fg(ZW_ACCENT)));
    }
    lines.push(Line::from(keys));
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn centred(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(area.x + (area.width - width) / 2, area.y + (area.height - height) / 2, width, height)
}

/// The list /setup and /undo want a yes for
fn confirm(frame: &mut Frame, title: &str, rows: &[String], scroll: &mut usize, seen_end: &mut bool) {
    let screen = frame.area();
    let width = 90.min(screen.width);
    let wrapped: Vec<String> = rows.iter().flat_map(|r| wrap(r, width.saturating_sub(2) as usize)).collect();
    let area = centred(screen, width, (wrapped.len() as u16 + 3).min(screen.height));
    let height = area.height.saturating_sub(3) as usize;
    *scroll = (*scroll).min(wrapped.len().saturating_sub(height));
    *seen_end |= height > 0 && *scroll + height >= wrapped.len();
    let mut lines: Vec<Line> = wrapped.iter().skip(*scroll).take(height).map(|r| Line::styled(r.clone(), fg(ZW_WHITE))).collect();
    let yes = if *seen_end { tag("y do it", ZW_GREEN) } else { tag("↓ read to the end", ZW_GREY) };
    lines.push(Line::from(vec![yes, Span::raw("  "), tag("n cancel", ZW_RED)]));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(panel(title, ZW_ACCENT)), area);
}

fn diff_view(frame: &mut Frame, title: &str, lines_raw: &[String], worktree: Option<&str>, scroll: &mut usize) {
    let screen = frame.area();
    let width = screen.width.min(110);
    let wrapped: Vec<String> = lines_raw.iter().flat_map(|r| wrap(r, width.saturating_sub(2) as usize)).collect();
    let area = centred(screen, width, (wrapped.len() as u16 + 4).clamp(10, screen.height));
    let height = area.height.saturating_sub(4) as usize;
    *scroll = (*scroll).min(wrapped.len().saturating_sub(height));
    let mut lines: Vec<Line> = wrapped
        .iter()
        .skip(*scroll)
        .take(height)
        .map(|r| {
            let colour = if r.starts_with("+++") || r.starts_with("diff ") || r.starts_with("Changed files:") {
                ZW_ACCENT
            } else if r.starts_with('+') {
                ZW_GREEN
            } else if r.starts_with('-') {
                ZW_RED
            } else if r.starts_with("@@") {
                ZW_AQUA
            } else {
                ZW_WHITE
            };
            Line::styled(r.clone(), fg(colour))
        })
        .collect();
    lines.push(Line::from(""));
    let help = if worktree.is_some() {
        "↑↓ scroll   a approve & merge   x discard   p PR prep   esc close"
    } else {
        "↑↓ scroll   c commit locally   p PR prep   esc close"
    };
    lines.push(Line::styled(help, fg(ZW_GREY)));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(panel(title, ZW_AQUA)), area);
}

fn overlay(frame: &mut Frame, app: &mut App) {
    if let Overlay::Confirm { title, lines, scroll, seen_end, .. } = &mut app.overlay {
        return confirm(frame, title, lines, scroll, seen_end);
    }
    if let Overlay::Diff { report, worktree, scroll } = &mut app.overlay {
        let title = match worktree {
            Some(wt) => format!("DIFF REVIEW · worktree {wt}"),
            None => "DIFF REVIEW".into(),
        };
        let rendered = report.render_lines();
        return diff_view(frame, &title, &rendered, worktree.as_deref(), scroll);
    }
    let (title, rows, selected, help): (String, Vec<(String, Rgb)>, usize, &str) = match &app.overlay {
        Overlay::None | Overlay::Confirm { .. } | Overlay::Diff { .. } => return,
        Overlay::Team { row } => (
            "TEAM".into(),
            app.team
                .iter()
                .filter(|m| !m.is_doctor())
                .map(|m| {
                    let state = if !m.kind.wired() {
                        "not wired yet"
                    } else if m.banned {
                        "banned"
                    } else if m.muted {
                        "muted"
                    } else if m.alive {
                        "alive"
                    } else {
                        "asleep"
                    };
                    let name = format!("{}{}", crown(m), m.name.to_uppercase());
                    (format!("{name:<12} {state:<14} {}", m.model_label()), if m.alive { colour_of(m.kind) } else { ZW_GREY })
                })
                .collect(),
            (*row).min(app.members().saturating_sub(1)),
            "space wake  m model  p ♛  u mute  b ban  a add  x remove  enter ok",
        ),
        Overlay::Settings { row } => ("SETTINGS".into(), (0..options::ROWS).map(|i| (app.options.label(i), ZW_WHITE)).collect(), *row, "↑↓ pick   space change   esc close"),
        Overlay::Setup { row } => (
            "SETUP".into(),
            crate::setup::MODES.iter().map(|m| (format!("{:<20} {}", m.label, if m.word == "public" { "public GitHub repo" } else if m.github { "private GitHub repo" } else { "stays on this PC" }), ZW_WHITE)).collect(),
            *row,
            "↑↓ pick   enter see what it makes   esc close",
        ),
        Overlay::Resume { row, slots } => (
            "RESUME CHAT".into(),
            slots
                .iter()
                .map(|s| {
                    let when = if s.stamp.is_empty() { String::new() } else { format!(" · {}", s.stamp.replace('_', " ")) };
                    let state = if s.open { " (open)" } else { "" };
                    let team = if s.members.is_empty() { String::new() } else { format!(" · {}", s.members.join(", ")) };
                    (format!("Chat {}{when}{team}{state}", s.id), if s.open { ZW_GREY } else { ZW_WHITE })
                })
                .collect(),
            (*row).min(slots.len().saturating_sub(1)),
            "↑↓ pick   enter resume   esc close",
        ),
        Overlay::Models { who, row, list } => {
            let name = app.team[*who].name.to_uppercase();
            let rows = match list {
                None => vec![("asking for the current models...".to_string(), ZW_GREY)],
                Some(list) => std::iter::once(("program default".to_string(), ZW_WHITE))
                    .chain(list.iter().map(|(id, label)| (format!("{label}  ({id})"), ZW_WHITE)))
                    .collect(),
            };
            (format!("{name} MODELS"), rows, *row, "↑↓ pick   enter choose   esc back")
        }
    };
    let area = centred(frame.area(), 70, rows.len() as u16 + 4);
    let height = area.height.saturating_sub(4) as usize;
    let from = (selected + 1).saturating_sub(height);
    let mut lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(from)
        .take(height)
        .map(|(i, (text, colour))| {
            let marker = if i == selected { "▶ " } else { "  " };
            let style = if i == selected { fg(*colour).bold().reversed() } else { fg(*colour) };
            Line::from(vec![Span::styled(marker, fg(ZW_ACCENT)), Span::styled(text.clone(), style)])
        })
        .collect();
    lines.push(Line::from(""));
    lines.push(Line::styled(help.to_string(), fg(ZW_GREY)));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(panel(&title, ZW_ACCENT)), area);
}

/// The list of what could come next, just above the typing box
fn suggestions(frame: &mut Frame, above: Rect, app: &App) {
    let found = app.suggestions();
    let shown = found.len().min(6).min(above.height.saturating_sub(2) as usize);
    if shown == 0 {
        return;
    }
    let pick = app.pick.min(found.len() - 1);
    let from = (pick + 1).saturating_sub(shown);
    let area = Rect { y: above.y + above.height - (shown as u16 + 2), height: shown as u16 + 2, width: above.width.min(100), ..above };
    let lines: Vec<Line> = found
        .iter()
        .enumerate()
        .skip(from)
        .take(shown)
        .map(|(i, s)| {
            let style = if i == pick { fg(ZW_ACCENT).bold().reversed() } else { fg(ZW_WHITE) };
            Line::from(vec![Span::styled(format!(" {:<12}", s.word), style), Span::styled(format!(" {}", s.hint), fg(ZW_GREY))])
        })
        .collect();
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(panel("tab completes", ZW_AQUA)), area);
}

pub fn draw(frame: &mut Frame, app: &mut App, tick: usize) {
    if app.main_mode {
        return draw_main(frame, app);
    }
    let area = frame.area();
    // true black backdrop, the Zwake look
    frame.buffer_mut().set_style(area, Style::new().bg(rgb(ZW_BG)));
    let wide = area.width >= 84 && area.height >= 24;
    let wanted = inbox_rows(app, area.width.saturating_sub(2) as usize).len() as u16 + 4;
    let inbox_height = if app.ask.is_some() { wanted.min((area.height / 2).max(7)) } else { 0 };
    // the small logo stays beside the header and desks, narrow windows keep the room for the desks
    let logo_width = if app.logo && wide && area.width >= 102 { logo::size(logo::SMALL).0 + 2 } else { 0 };
    let team = app.members() as u16;
    let roomy = wide && (area.width - logo_width) / team.max(1) >= DESK;
    // a header line, then one row per teammate when full desks don't fit
    let head_height = if roomy { 8 } else { (team + 1).clamp(4, 10).min((area.height / 2).max(4)) };
    app.input_width = (area.width as usize).saturating_sub(3).max(1);
    let typed = input::rows(&app.input, app.input_width);
    // the box grows downward to six rows, then scrolls
    let input_height = typed.len().min(6) as u16 + 2;
    let [head, tab_row, middle, bottom, input, hint] = Layout::vertical([
        Constraint::Length(head_height),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(inbox_height),
        Constraint::Length(input_height),
        Constraint::Length(1),
    ])
    .areas(area);
    let mark_width = if roomy { logo_width } else { 0 };
    let [mark, beside] = Layout::horizontal([Constraint::Length(mark_width), Constraint::Min(0)]).areas(head);
    if mark_width > 0 {
        logo::draw(logo::SMALL, mark, frame.buffer_mut());
    }
    // header row: no app branding tag, just the status chips
    let [header, top] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(beside);
    let mut title = vec![
        Span::styled(format!(" HQ {VERSION} "), fg(ZW_AQUA).bold()),
        tag(format!("Chat {}", app.chat_id()), ZW_AQUA),
        Span::raw(" "),
    ];
    if let Some(model) = app.chat_model_tag() {
        title.push(tag(model, ZW_WHITE));
        title.push(Span::raw(" "));
    }
    if app.allow {
        title.push(tag("ALLOW", ZW_RED));
        title.push(Span::raw(" "));
    }
    if app.options.full_security {
        title.push(tag("FULL SECURITY", ZW_GREEN));
        title.push(Span::raw(" "));
    }
    if let Some(stage) = app.stage() {
        title.push(tag(stage, ZW_AQUA));
        title.push(Span::raw(" "));
    }
    if let Some(wt) = app.active_worktree_name() {
        title.push(tag(format!("WT:{wt}"), ZW_GREEN));
        title.push(Span::raw(" "));
    }
    if let Some(port) = app.remote_port() {
        title.push(tag(format!("REMOTE:{port}"), ZW_AQUA));
        title.push(Span::raw(" "));
    }
    if app.ask.is_some() || app.room_question.is_some() || app.rooms.get(app.chat).is_some_and(|r| r.needs_you) {
        title.push(tag("NEED ENG.AWNI", ZW_RED));
        title.push(Span::raw(" "));
    }
    frame.render_widget(Paragraph::new(Line::from(title)), header);
    if team == 0 { nobody(frame, top) } else if roomy { desks(frame, top, app, tick) } else { desk_rows(frame, top, app, tick) }
    tabs(frame, tab_row, app);
    room(frame, middle, app);
    inbox(frame, bottom, app);
    let hint_text = if app.working() {
        let queued = app.queued_count();
        if queued > 0 {
            format!(" {queued} queued, keeps typing   Esc or /kill stops them   tab chat")
        } else {
            " Esc or /kill stops them   tab chat   wheel scrolls".into()
        }
    } else {
        " tab chat   @name   go   / commands   ctrl+o what they did   /stop".into()
    };
    draw_input_and_overlays(frame, app, middle, input, hint, &hint_text);
}

fn draw_input_and_overlays(frame: &mut Frame, app: &mut App, middle: Rect, input: Rect, hint: Rect, hint_text: &str) {
    let typed = input::rows(&app.input, app.input_width);
    let block = panel("Eng.Awni", ZW_ACCENT);
    let inner = block.inner(input);
    let (row, column) = input::place(&typed, app.cursor());
    let from = (row + 1).saturating_sub((inner.height as usize).max(1));
    let chars: Vec<char> = app.input.chars().collect();
    let mut lines: Vec<Line> = typed.iter().skip(from).take(inner.height as usize).map(|&(start, end)| Line::from(chars[start..end].iter().collect::<String>())).collect();
    if let Some(takes) = complete::ghost(&app.input).filter(|_| typed.len() == 1 && app.from_end == 0) {
        let space = if app.input.ends_with(' ') { "" } else { " " };
        lines.iter_mut().for_each(|l| l.spans.push(Span::styled(format!("{space}{takes}"), fg(ZW_GREY))));
    }
    frame.render_widget(Paragraph::new(lines).block(block), input);
    app.box_at = (inner.x, inner.y, from, inner.height);
    if let Some((start, end)) = app.selection() {
        for (y, &(first, last)) in typed.iter().skip(from).take(inner.height as usize).enumerate() {
            let (a, b) = (start.max(first), end.min(last));
            if a < b {
                let area = Rect { x: inner.x + (a - first) as u16, y: inner.y + y as u16, width: (b - a) as u16, height: 1 };
                frame.buffer_mut().set_style(area.intersection(inner), Style::default().reversed());
            }
        }
    }
    if matches!(app.overlay, Overlay::None) {
        frame.set_cursor_position(Position::new(inner.x + column as u16, inner.y + (row - from) as u16));
    }
    suggestions(frame, middle, app);
    frame.render_widget(Paragraph::new(hint_text).style(fg(ZW_GREY)), hint);
    if app.ask.is_none() {
        overlay(frame, app);
    }
}

fn draw_calendar(frame: &mut Frame, area: Rect, app: &App) {
    let (year, month, today_d) = desk::today_parts();
    let (first_wd, days) = desk::month_meta(year, month);
    let title = format!("{} {year}", desk::month_name(month));
    let mut lines = vec![Line::from(Span::styled(" Su Mo Tu We Th Fr Sa", fg(ZW_GREY)))];
    let mut row_spans: Vec<Span> = Vec::new();
    for _ in 0..first_wd {
        row_spans.push(Span::raw("   "));
    }
    for d in 1..=days {
        let ymd = format!("{year:04}-{month:02}-{d:02}");
        let style = if d == today_d {
            fg(ZW_ACCENT).bold().reversed()
        } else if app.desk.has_day_activity(&ymd) {
            fg(ZW_AQUA).bold()
        } else {
            fg(ZW_WHITE)
        };
        row_spans.push(Span::styled(format!("{d:>3}"), style));
        if (first_wd + d) % 7 == 0 {
            lines.push(Line::from(std::mem::take(&mut row_spans)));
        }
    }
    if !row_spans.is_empty() {
        lines.push(Line::from(row_spans));
    }
    let today_s = desk::today_ymd();
    let mut upcoming = app.desk.events.iter().filter(|e| e.date >= today_s).peekable();
    if upcoming.peek().is_some() {
        lines.push(Line::from(Span::styled("Upcoming:", fg(ZW_GREY))));
        for ev in upcoming.take(3) {
            lines.push(Line::from(vec![
                Span::styled(format!("{} {} ", &ev.date[5..], ev.time), fg(ZW_AQUA)),
                Span::styled(ev.title.clone(), fg(ZW_WHITE)),
            ]));
        }
    } else {
        lines.push(Line::from(Span::styled("No synced events (/cal add)", fg(ZW_GREY))));
    }
    frame.render_widget(Paragraph::new(lines).block(panel(&title, ZW_AQUA)), area);
}

fn draw_tasks(frame: &mut Frame, area: Rect, app: &App) {
    let colour = if app.desk_focus == DeskFocus::Tasks { ZW_ACCENT } else { ZW_GREY };
    let mut lines: Vec<Line> = app
        .desk
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let selected = app.desk_focus == DeskFocus::Tasks && i == app.task_pick;
            let badge_colour = match t.state {
                TaskState::Empty => ZW_WHITE,
                TaskState::Half => ZW_AQUA,
                TaskState::Done => ZW_GREEN,
                TaskState::Removed => ZW_GREY,
            };
            let mut text_style = if t.state == TaskState::Removed { fg(ZW_GREY) } else { fg(ZW_WHITE) };
            if selected {
                text_style = fg(ZW_ACCENT).bold().reversed();
            }
            let mut spans = vec![
                Span::styled(format!("{} ", t.state.badge()), fg(badge_colour).bold()),
                Span::styled(t.text.clone(), text_style),
            ];
            if !t.note.is_empty() {
                spans.push(Span::styled(format!("  | {}", t.note), fg(ZW_GREY)));
            }
            Line::from(spans)
        })
        .collect();
    if lines.is_empty() {
        lines.push(Line::from(Span::styled("No tasks yet (/task add ...)", fg(ZW_GREY))));
    }
    frame.render_widget(Paragraph::new(lines).block(panel("Tasks", colour)), area);
}

fn draw_rooms_and_reminders(frame: &mut Frame, area: Rect, app: &App) -> Option<Rect> {
    let (r_area, rem_area) = if app.desk.reminders_open {
        let [a, b] = match app.desk.layout.rooms_width {
            Some(rw) => {
                let w = DeskLayout::clamp_rooms_width(rw, area.width);
                Layout::horizontal([Constraint::Length(w), Constraint::Min(0)]).areas(area)
            }
            None => Layout::horizontal([Constraint::Percentage(52), Constraint::Percentage(48)]).areas(area),
        };
        (a, b)
    } else {
        let [a, b] = Layout::horizontal([Constraint::Min(10), Constraint::Length(26)]).areas(area);
        (a, b)
    };
    let r_col = if app.desk_focus == DeskFocus::Rooms { ZW_ACCENT } else { ZW_GREY };
    let mut r_lines: Vec<Line> = app
        .desk
        .rooms
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let selected = app.desk_focus == DeskFocus::Rooms && i == app.room_pick;
            let style = if selected { fg(ZW_ACCENT).bold().reversed() } else { fg(ZW_WHITE) };
            let mut spans = vec![Span::styled(r.name.clone(), style)];
            if !r.status.is_empty() {
                spans.push(Span::styled(format!(": {}", r.status), fg(ZW_GREY)));
            }
            Line::from(spans)
        })
        .collect();
    if r_lines.is_empty() {
        r_lines.push(Line::from(Span::styled("No rooms yet (/room add ...)", fg(ZW_GREY))));
    }
    frame.render_widget(Paragraph::new(r_lines).block(panel("Rooms", r_col)), r_area);

    let rem_col = if app.desk_focus == DeskFocus::Reminders { ZW_ACCENT } else { ZW_GREY };
    if !app.desk.reminders_open {
        let open_count = app.desk.reminders.iter().filter(|r| !r.done).count();
        let bar = Line::from(Span::styled(format!(" {open_count} hidden (/remind)"), fg(ZW_GREY)));
        frame.render_widget(Paragraph::new(bar).block(panel("Reminders", rem_col)), rem_area);
        return None;
    }
    let mut rem_lines: Vec<Line> = app
        .desk
        .reminders
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let selected = app.desk_focus == DeskFocus::Reminders && i == app.remind_pick;
            let mark = if r.done { "[x]" } else { "[ ]" };
            let style = if selected { fg(ZW_ACCENT).bold().reversed() } else if r.done { fg(ZW_GREY) } else { fg(ZW_WHITE) };
            let when = if r.when.is_empty() { String::new() } else { format!("{} ", r.when) };
            Line::from(vec![Span::styled(format!("{mark} "), fg(if r.done { ZW_GREEN } else { ZW_AQUA })), Span::styled(format!("{when}{}", r.text), style)])
        })
        .collect();
    if rem_lines.is_empty() {
        rem_lines.push(Line::from(Span::styled("No reminders (/remind add)", fg(ZW_GREY))));
    }
    frame.render_widget(Paragraph::new(rem_lines).block(panel("Reminders", rem_col)), rem_area);
    Some(r_area)
}

pub fn draw_main(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    // true black backdrop, the Zwake look
    frame.buffer_mut().set_style(area, Style::new().bg(rgb(ZW_BG)));
    app.desk_geom = DeskGeom::default();
    app.input_width = (area.width as usize).saturating_sub(3).max(1);
    let typed = input::rows(&app.input, app.input_width);
    let input_height = typed.len().min(6) as u16 + 2;
    let wanted = inbox_rows(app, area.width.saturating_sub(2) as usize).len() as u16 + 4;
    let inbox_height = if app.ask.is_some() { wanted.min((area.height / 2).max(7)) } else { 0 };
    let fixed_v = 1 + inbox_height + input_height + 1;
    let max_desk_h = area.height.saturating_sub(fixed_v).saturating_sub(3);
    let default_desk_h = if area.height >= 28 { 15 } else if area.height >= 18 { 8 } else { 0 };
    let desk_height = if max_desk_h < 6 {
        0
    } else if let Some(h) = app.desk.layout.desk_height {
        DeskLayout::clamp_desk_height(h, max_desk_h)
    } else if default_desk_h == 0 {
        0
    } else {
        DeskLayout::clamp_desk_height(default_desk_h, max_desk_h)
    };

    let [header, desk_area, middle, bottom, input, hint] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(desk_height),
        Constraint::Min(3),
        Constraint::Length(inbox_height),
        Constraint::Length(input_height),
        Constraint::Length(1),
    ])
    .areas(area);

    let desk_model = app
        .team
        .iter()
        .find(|m| m.name == "desk")
        .map(|m| m.model_label())
        .unwrap_or_else(|| "Claude".into());
    let timer_tag = if app.timer.running {
        tag(format!("TIMER {} RUN", app.timer.display()), ZW_GREEN)
    } else {
        tag(format!("TIMER {}", app.timer.display()), ZW_GREY)
    };
    let mut title = vec![
        tag("MAIN DESK", ZW_AQUA),
        Span::styled(format!("  {desk_model}  "), fg(ZW_WHITE)),
        timer_tag,
        Span::raw(" "),
    ];
    if app.allow {
        title.push(tag("ALLOW", ZW_RED));
        title.push(Span::raw(" "));
    }
    if app.ask.is_some() || app.room_question.is_some() || app.rooms.get(app.chat).is_some_and(|r| r.needs_you) {
        title.push(tag("NEED ENG.AWNI", ZW_RED));
        title.push(Span::raw(" "));
    }
    for (room, stage) in app.room_job_badges() {
        title.push(tag(format!("{}: {stage}", room.to_uppercase()), ZW_AQUA));
        title.push(Span::raw(" "));
    }
    if app.cal_syncing {
        title.push(Span::styled("syncing cal...", fg(ZW_AQUA)));
    }
    frame.render_widget(Paragraph::new(Line::from(title)), header);

    app.desk_geom.desk_area = desk_area;
    app.desk_geom.max_desk_h = max_desk_h;
    if desk_height > 0 {
        app.desk_geom.chat_top_y = Some(middle.y);
        if desk_height >= 10 && area.width >= 96 {
            let cal_w = DeskLayout::clamp_cal_width(app.desk.layout.cal_width.unwrap_or(27), desk_area.width);
            let [cal_box, right_col] = Layout::horizontal([Constraint::Length(cal_w), Constraint::Min(30)]).areas(desk_area);
            draw_calendar(frame, cal_box, app);
            let tasks_h = DeskLayout::clamp_tasks_height(app.desk.layout.tasks_height.unwrap_or(8), right_col.height);
            let [tasks_area, low_area] = Layout::vertical([Constraint::Length(tasks_h), Constraint::Min(3)]).areas(right_col);
            draw_tasks(frame, tasks_area, app);
            let rooms_area = draw_rooms_and_reminders(frame, low_area, app);
            app.desk_geom.cal_box = Some(cal_box);
            app.desk_geom.right_col = right_col;
            app.desk_geom.tasks_area = tasks_area;
            app.desk_geom.low_area = low_area;
            app.desk_geom.rooms_area = rooms_area;
        } else {
            let tasks_h = DeskLayout::clamp_tasks_height(app.desk.layout.tasks_height.unwrap_or(desk_height / 2), desk_area.height);
            let [tasks_area, low_area] = Layout::vertical([Constraint::Length(tasks_h), Constraint::Min(3)]).areas(desk_area);
            draw_tasks(frame, tasks_area, app);
            let rooms_area = draw_rooms_and_reminders(frame, low_area, app);
            app.desk_geom.right_col = desk_area;
            app.desk_geom.tasks_area = tasks_area;
            app.desk_geom.low_area = low_area;
            app.desk_geom.rooms_area = rooms_area;
        }
    }

    room(frame, middle, app);
    inbox(frame, bottom, app);
    draw_input_and_overlays(
        frame,
        app,
        middle,
        input,
        hint,
        " F3 desk focus   r reminders   t timer   /drop file   /open room   /main exit",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::Limit;
    use crate::link::Event;
    use crate::store::tests::scratch;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use serde_json::json;
    use std::sync::mpsc::channel;

    fn screen(width: u16, height: u16, app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw(f, app, 0)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect()
    }

    #[test]
    fn logo_stays_in_wide_windows_only() {
        let (mut app, _rx) = App::for_test(&scratch());
        app.logo = true;
        assert!(screen(120, 30, &mut app).contains('▀'));
        assert!(!screen(100, 30, &mut app).contains('▀'));
        app.logo = false;
        assert!(!screen(120, 30, &mut app).contains('▀'));
    }

    #[test]
    fn chat_reads_as_plain_text_scrolls_and_warns_about_gemini() {
        assert_eq!(plain("## Plan\n**Read** `src/a.rs` [b.rs](file:///D:/b.rs) #1 [web](https://x.y)"), "Plan\nRead src/a.rs b.rs #1 [web](https://x.y)");
        let (mut app, _rx) = App::for_test(&scratch());
        for i in 0..60 {
            app.note(&format!("line {i}"));
        }
        let bottom = screen(120, 30, &mut app);
        assert!(bottom.contains("line 59") && !bottom.contains("more below") && bottom.contains("WARNS IF RISKY"));
        for _ in 0..3 {
            app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        }
        let up = screen(120, 30, &mut app);
        assert!(!up.contains("line 59") && up.contains("line 56") && up.contains("more below"));
    }

    #[test]
    fn press_enter_blinks_only_after_the_sun_is_up() {
        let shows = |rise, time| {
            let mut terminal = Terminal::new(TestBackend::new(90, 30)).unwrap();
            terminal.draw(|f| splash(f, rise, time)).unwrap();
            terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect::<String>().contains("PRESS ENTER")
        };
        assert!(!shows(0.5, 0.0) && shows(1.0, 4.0) && !shows(1.0, 4.6));
    }

    #[test]
    fn splash_shows_whats_new_at_80_cols_and_skips_when_too_narrow() {
        let rows = |width: u16| -> Vec<String> {
            let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
            terminal.draw(|f| splash(f, 1.0, 4.0)).unwrap();
            let buf = terminal.backend().buffer();
            (0..30)
                .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>())
                .collect()
        };
        let wide = rows(80);
        let hello_row = wide.iter().position(|r| r.contains(VERSION)).unwrap();
        assert!(wide[hello_row + 1].contains(NEWS));
        assert!(wide[hello_row + 2].contains("PRESS ENTER"));

        let narrow = rows(40);
        assert!(narrow.iter().all(|r| !r.contains(NEWS)));
        assert!(narrow.iter().any(|r| r.contains("PRESS ENTER")));
    }

    #[test]
    fn whats_new_shows_only_until_this_version_is_seen() {
        assert_eq!(whats_new(""), Some(NEWS));
        assert_eq!(whats_new("v0.0: earlier"), Some(NEWS));
        assert_eq!(whats_new(&seen_key()), None);
        assert_eq!(whats_new(&format!("  {}\n", seen_key())), None);
    }

    #[test]
    fn a_bigger_team_gets_rows_a_crown_and_settings() {
        let (mut app, _rx) = App::for_test(&scratch());
        for line in ["/add z opus", "/add sara haiku", "/add omar sonnet", "/promote z"] {
            app.input = line.into();
            app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        }
        let shown = screen(110, 30, &mut app);
        assert!(shown.contains("♛ Z") && shown.contains("SARA") && shown.contains("OMAR"));
        println!("{shown}");
        for _ in 0..6 {
            app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        }
        assert!(screen(40, 20, &mut app).contains("OMAR"));
        app.overlay = Overlay::Settings { row: 3 };
        assert!(screen(110, 30, &mut app).contains("run everything without asking"));
        app.overlay = Overlay::Team { row: 0 };
        assert!(screen(110, 30, &mut app).contains("x remove"));
    }

    #[test]
    fn an_empty_hq_says_how_to_start() {
        let (mut app, _rx) = App::for_test(&scratch());
        while app.members() > 0 {
            app.input = format!("/remove {}", app.team[0].name);
            app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        }
        assert!(screen(110, 30, &mut app).contains("nobody is here yet"));
        app.overlay = Overlay::Team { row: 0 };
        for (w, h) in [(110, 30), (40, 12)] {
            screen(w, h, &mut app);
        }
    }

    #[test]
    fn long_text_goes_down_suggestions_show_and_dots_open() {
        let (mut app, _rx) = App::for_test(&scratch());
        app.input = format!("{} END-OF-IT", "word ".repeat(40));
        let shown = screen(80, 30, &mut app);
        assert!(shown.contains("END-OF-IT") && shown.matches("word word").count() >= 3);
        app.input = "/ad".into();
        assert!(screen(80, 30, &mut app).contains("tab completes"));
        app.input = "/add ".into();
        assert!(screen(80, 30, &mut app).contains("name [model]"));
        app.input.clear();
        app.allow = true;
        app.pretend_turn(0, 0);
        app.event("claude", Event::Tool { label: "Read secret-file".into(), file: None });
        app.event("claude", Event::Say("done".into()));
        let shown = screen(100, 30, &mut app);
        assert!(shown.contains("done ...") && !shown.contains("⚙") && shown.contains("ALLOW"));
        let row = app.hits[0].0;
        app.click(0, row);
        assert!(screen(100, 30, &mut app).contains("⚙ Read secret-file"));
        for (w, h) in [(40, 12), (20, 8)] {
            app.input = "/".into();
            screen(w, h, &mut app);
        }
    }

    #[test]
    fn approval_shows_whole_command_and_no_escape_codes() {
        assert_eq!(clean("a\x1b[2Jb\rc\u{202e}d"), "a[2Jbcd");
        let long = (1..=60).map(|i| format!("echo {i}")).collect::<Vec<_>>().join("\n");
        assert!(details(&json!({"command": long})).iter().any(|l| l.ends_with("echo 60")));
        assert!(details(&json!({"CommandLine": long})).iter().any(|l| l.ends_with("echo 60")));
        let content = details(&json!({"content": long})).join("\n");
        assert!(content.contains("(20 more lines not shown)") && !content.contains("echo 60"));
        assert_eq!(wrap("abcdef", 4), vec!["abcd", "ef"]);
    }

    #[test]
    fn hq_draws_at_every_size_and_long_requests_need_scrolling() {
        let (mut app, _rx) = App::for_test(&scratch());
        app.overlay = Overlay::Team { row: 0 };
        app.team[0].limits = vec![Limit { label: "5h".into(), left: 40, resets: 0 }, Limit { label: "week".into(), left: 78, resets: 0 }];
        app.pretend_turn(0, 0);
        app.event("claude", Event::Say("plan ready, I take theme.dart".into()));
        for (w, h) in [(120, 34), (100, 28), (60, 20), (20, 8)] {
            screen(w, h, &mut app);
        }
        app.overlay = Overlay::None;
        let wide = screen(110, 30, &mut app);
        assert!(wide.contains("CLAUDE") && wide.contains("40%") && wide.contains("GLOBAL CHAT") && wide.contains(" GEMINI ") && wide.contains("plan ready"));
        println!("{wide}");

        let (reply, _answer) = channel();
        let long = (1..=60).map(|i| format!("echo {i}")).collect::<Vec<_>>().join("\n");
        app.event("claude", Event::Ask { name: "Bash".into(), input: json!({"command": long}), looks: false, reply });
        let asking = screen(110, 30, &mut app);
        assert!(asking.contains("NEED ENG.AWNI") && asking.contains("read to the end") && !app.ask.as_ref().unwrap().seen_end);
        app.ask.as_mut().unwrap().scroll = 999;
        assert!(screen(110, 30, &mut app).contains("y allow"));
        println!("{asking}");
    }

    #[test]
    fn main_desk_draws_at_wide_and_narrow_sizes_and_clamps_oversized_layout() {
        let (mut app, _rx) = App::for_test(&scratch());
        app.enter_main();
        app.desk.tasks.push(crate::desk::TaskItem { text: "Finish lab".into(), note: "due Mon".into(), state: TaskState::Half });
        app.desk.reminders_open = false;
        let wide = screen(120, 34, &mut app);
        assert!(wide.contains("MAIN DESK") && !wide.to_lowercase().contains("rema") && !wide.contains("Quote:") && wide.contains("[/] Finish lab") && wide.contains("hidden"));
        assert!(!wide.contains("w wardrobe"));

        app.desk.layout = DeskLayout {
            desk_height: Some(500),
            cal_width: Some(500),
            tasks_height: Some(500),
            rooms_width: Some(500),
        };
        app.desk.reminders_open = true;
        let clamped = screen(100, 28, &mut app);
        assert!(clamped.contains("PRIVATE WITH DESK") && clamped.contains("Eng.Awni"));
        // Temporary small window must clamp without overwriting saved layout
        let tiny = screen(40, 12, &mut app);
        assert!(tiny.contains("Eng.Awni"));
        assert_eq!(app.desk.layout.desk_height, Some(500));
        assert_eq!(app.desk.layout.cal_width, Some(500));
    }

    #[test]
    fn pane_and_header_show_chat_number_and_never_say_session() {
        let root = scratch();
        let (project, data) = (root.join("project"), root.join("data"));
        let open = || {
            let (tx, _rx) = channel();
            let mut app = App::new(project.clone(), crate::store::Store::open(&project, &data).unwrap(), tx);
            app.options.ping = false;
            app.options.sound = false;
            app
        };

        let mut app1 = open();
        let mut app2 = open();
        let s1 = screen(110, 30, &mut app1);
        let s2 = screen(110, 30, &mut app2);
        assert!(s1.contains("Chat 1") && s1.contains("Chat 1 · GLOBAL CHAT") && !s1.to_lowercase().contains("session"), "{s1}");
        assert!(s2.contains("Chat 2") && s2.contains("Chat 2 · GLOBAL CHAT") && !s2.to_lowercase().contains("session"), "{s2}");

        app2.overlay = Overlay::Resume {
            row: 0,
            slots: vec![crate::store::ResumeSlot { id: 1, stamp: "2026-12-16_08-00-00".into(), last_used: 100, members: vec!["z".into()], open: true }],
        };
        let resume_screen = screen(110, 30, &mut app2);
        assert!(resume_screen.contains("RESUME CHAT") && resume_screen.contains("Chat 1") && !resume_screen.to_lowercase().contains("session"));

        app2.leave();
        app1.leave();
        std::fs::remove_dir_all(root).unwrap();
    }
}
