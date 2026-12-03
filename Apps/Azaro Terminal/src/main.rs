// No console window behind the terminal in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod draw;
mod font;
mod keys;
mod layout;
mod osc;
mod pane;
mod platform;
mod procmem;
mod settings;
mod stats;
mod status;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, WindowSize};
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::Rgb;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{UserAttentionType, Window, WindowId};

use draw::{Canvas, Icon, NoteRow, SideItem};
use layout::{Node, Rect};
use pane::{Pane, Size, UserEvent};
use settings::Settings;
use status::Status;

const FONT_PX: f32 = 15.0;
const PAD: f32 = 6.0;
const SIDE_COLS: i32 = 26;
const MAX_NOTES: usize = 100;
const TITLE: &str = "Azaro Terminal";
/// At most 60 frames a second, however fast agents print
const FRAME: Duration = Duration::from_millis(16);
const MEM_EVERY: Duration = Duration::from_secs(5);
const STATS_EVERY: Duration = Duration::from_secs(2);

struct Workspace {
    name: Option<String>,
    root: Node,
    focus: usize,
}

struct Note {
    pane: usize,
    text: String,
    read: bool,
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    first_shell: Option<tty::Shell>,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fonts: font::Fonts,
    zoom: f32,
    panes: HashMap<usize, Pane>,
    next_id: usize,
    spaces: Vec<Workspace>,
    active: usize,
    notes: Vec<Note>,
    panel: bool,
    settings_open: bool,
    settings: Settings,
    last_sound: Option<Instant>,
    renaming: Option<String>,
    mods: ModifiersState,
    mouse: PhysicalPosition<f64>,
    selecting: Option<usize>,
    /// the pane that got a mouse press and still waits for its release
    app_click: Option<usize>,
    focused: bool,
    occluded: bool,
    /// Panes whose pixels changed since the last frame; everything else keeps last frame's pixels.
    dirty: HashSet<usize>,
    dirty_all: Cell<bool>,
    draw_pending: Cell<bool>,
    last_draw: Instant,
    surface_size: (u32, u32),
    next_mem: Instant,
    stats: Option<stats::Stats>,
    stats_reader: stats::Reader,
    next_stats: Instant,
}

fn main() {
    let Some(fonts) = font::Fonts::load(FONT_PX) else {
        eprintln!("no monospace font found (Cascadia Mono, Consolas or DejaVu Sans Mono)");
        return;
    };
    let el = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => return eprintln!("cannot start: {e}"),
    };
    // azaro-terminal [program args...] runs that in the first pane, new panes get the default shell
    let mut args = std::env::args().skip(1);
    let first_shell = args.next().map(|p| tty::Shell::new(p, args.collect()));
    let mut app = App {
        proxy: el.create_proxy(),
        first_shell,
        window: None,
        surface: None,
        fonts,
        zoom: 1.0,
        panes: HashMap::new(),
        next_id: 1,
        spaces: Vec::new(),
        active: 0,
        notes: Vec::new(),
        panel: false,
        settings_open: false,
        settings: Settings::load(),
        last_sound: None,
        renaming: None,
        mods: ModifiersState::empty(),
        mouse: PhysicalPosition::new(0.0, 0.0),
        selecting: None,
        app_click: None,
        // winit reports focus when the window gets it; a window opened in the background never does
        focused: false,
        occluded: false,
        dirty: HashSet::new(),
        dirty_all: Cell::new(true),
        draw_pending: Cell::new(true),
        last_draw: Instant::now(),
        surface_size: (0, 0),
        next_mem: Instant::now(),
        stats: None,
        stats_reader: stats::Reader::default(),
        next_stats: Instant::now(),
    };
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("{e}");
    }
}

impl App {
    fn scale(&self) -> f32 {
        self.window.as_ref().map_or(1.0, |w| w.scale_factor() as f32)
    }

    fn pad(&self) -> i32 {
        (PAD * self.scale()) as i32
    }

    /// Everything gets drawn again at the next frame.
    fn redraw(&self) {
        self.dirty_all.set(true);
        self.draw_pending.set(true);
    }

    /// Only this pane gets drawn again at the next frame.
    fn mark(&mut self, id: usize) {
        self.dirty.insert(id);
        self.draw_pending.set(true);
    }

    fn visible(&self) -> bool {
        let w = self.window_rect();
        !self.occluded && w.w > 0 && w.h > 0
    }

    fn head(&self) -> i32 {
        draw::header_h(self.fonts.cell_h as i32, self.pad())
    }

    fn window_rect(&self) -> Rect {
        let s = self.window.as_ref().map(|w| w.inner_size()).unwrap_or_default();
        Rect { x: 0, y: 0, w: s.width as i32, h: s.height as i32 }
    }

    fn side_rect(&self) -> Option<Rect> {
        let w = SIDE_COLS * self.fonts.cell_w as i32 + 4 * self.pad();
        self.settings.sidebar.then(|| Rect { w, ..self.window_rect() })
    }

    fn area(&self) -> Rect {
        let win = self.window_rect();
        let side = self.side_rect().map_or(0, |s| s.w);
        Rect { x: side, w: (win.w - side).max(1), ..win }
    }

    fn pane_rects(&self) -> Vec<(usize, Rect)> {
        let mut out = Vec::new();
        if let Some(ws) = self.spaces.get(self.active) {
            ws.root.rects(self.area(), self.scale().round().max(1.0) as i32, &mut out);
        }
        out
    }

    fn grid_size(&self, r: Rect) -> Size {
        let pad = self.pad();
        Size {
            cols: ((r.w - 2 * pad).max(0) as usize / self.fonts.cell_w).max(2),
            rows: ((r.h - self.head() - 2 * pad).max(0) as usize / self.fonts.cell_h).max(1),
        }
    }

    fn win_size(&self, s: Size) -> WindowSize {
        WindowSize { num_lines: s.rows as u16, num_cols: s.cols as u16, cell_width: self.fonts.cell_w as u16, cell_height: self.fonts.cell_h as u16 }
    }

    /// Fit every pane of the shown workspace to its rectangle. Hidden workspaces keep their size until shown.
    fn fit(&mut self) {
        // a minimized window is 0 x 0: shrinking the shells to fit would rewrap and garble their text
        let win = self.window_rect();
        if win.w == 0 || win.h == 0 {
            return;
        }
        for (id, r) in self.pane_rects() {
            let (size, ws) = (self.grid_size(r), self.win_size(self.grid_size(r)));
            if let Some(p) = self.panes.get_mut(&id) {
                p.resize(size, ws);
            }
        }
        self.redraw();
    }

    fn set_zoom(&mut self, z: f32) {
        self.zoom = z.clamp(0.5, 3.0);
        self.fonts.set_size(FONT_PX * self.zoom * self.scale());
        self.fit();
    }

    fn focus_id(&self) -> Option<usize> {
        self.spaces.get(self.active).map(|w| w.focus)
    }

    fn focused_pane(&self) -> Option<&Pane> {
        self.panes.get(&self.focus_id()?)
    }

    fn space_of(&self, id: usize) -> Option<usize> {
        self.spaces.iter().position(|w| w.root.contains(id))
    }

    fn new_pane(&mut self) -> Option<usize> {
        let id = self.next_id;
        let cwd = self.focused_pane().and_then(|p| p.cwd.clone());
        let size = self.focused_pane().map_or(Size { cols: 80, rows: 24 }, |p| p.size);
        match Pane::spawn(id, self.proxy.clone(), self.first_shell.take(), cwd.as_deref(), size, self.win_size(size)) {
            Ok(p) => {
                self.next_id += 1;
                self.panes.insert(id, p);
                Some(id)
            }
            Err(e) => {
                eprintln!("{e}");
                None
            }
        }
    }

    fn new_workspace(&mut self) {
        let Some(id) = self.new_pane() else { return };
        self.spaces.push(Workspace { name: None, root: Node::Leaf(id), focus: id });
        self.active = self.spaces.len() - 1;
        self.fit();
        self.update_title();
    }

    fn split(&mut self, down: bool) {
        let Some(target) = self.focus_id() else { return };
        let Some(id) = self.new_pane() else { return };
        let ws = &mut self.spaces[self.active];
        ws.root.split(target, id, down);
        ws.focus = id;
        self.fit();
    }

    fn close_pane(&mut self, id: usize, el: &ActiveEventLoop) {
        let Some(si) = self.space_of(id) else { return };
        let ws = &mut self.spaces[si];
        if matches!(ws.root, Node::Leaf(_)) {
            self.spaces.remove(si);
            if self.active > si || self.active >= self.spaces.len() {
                self.active = self.active.saturating_sub(1);
            }
        } else {
            ws.root.remove(id);
            if ws.focus == id {
                let mut ids = Vec::new();
                ws.root.ids(&mut ids);
                ws.focus = ids[0];
            }
        }
        self.panes.remove(&id);
        self.notes.retain(|n| n.pane != id);
        if self.selecting == Some(id) {
            self.selecting = None;
        }
        if self.spaces.is_empty() {
            return el.exit();
        }
        self.fit();
        self.update_title();
    }

    fn close_workspace(&mut self, el: &ActiveEventLoop) {
        let Some(ws) = self.spaces.get(self.active) else { return };
        let mut ids = Vec::new();
        ws.root.ids(&mut ids);
        for id in ids {
            self.close_pane(id, el);
        }
    }

    fn show_space(&mut self, i: usize) {
        if i < self.spaces.len() {
            self.active = i;
            self.renaming = None;
            if let Some(id) = self.focus_id() {
                self.focus_pane(id);
            }
        }
    }

    /// Show and focus a pane, wherever it is, and clear its ring.
    fn focus_pane(&mut self, id: usize) {
        let Some(si) = self.space_of(id) else { return };
        self.active = si;
        self.spaces[si].focus = id;
        if let Some(p) = self.panes.get_mut(&id) {
            p.unread = false;
            p.activity.seen();
        }
        for n in self.notes.iter_mut().filter(|n| n.pane == id) {
            n.read = true;
        }
        self.fit();
        self.update_title();
    }

    fn jump_unread(&mut self) {
        if let Some(id) = self.notes.iter().rev().find(|n| !n.read).map(|n| n.pane) {
            self.focus_pane(id);
        }
    }

    fn notify(&mut self, id: usize, text: String) {
        // only panes you aren't looking at get a ring: the one you're typing in already has you
        let looking = self.focused && self.focus_id() == Some(id);
        if let Some(p) = self.panes.get_mut(&id) {
            p.unread |= !looking;
        }
        self.notes.push(Note { pane: id, text, read: looking });
        if !looking {
            self.alert();
        }
        if self.notes.len() > MAX_NOTES {
            self.notes.remove(0);
        }
        if !self.focused {
            if let Some(w) = &self.window {
                w.request_user_attention(Some(UserAttentionType::Informational));
            }
        }
        self.redraw();
    }

    fn space_name(&self, i: usize) -> String {
        let ws = &self.spaces[i];
        ws.name.clone().or_else(|| self.panes.get(&ws.focus).and_then(|p| p.folder().map(str::to_string))).unwrap_or_else(|| format!("Workspace {}", i + 1))
    }

    fn update_title(&self) {
        let Some(w) = &self.window else { return };
        let title = match (self.focused_pane().and_then(Pane::real_title), self.spaces.is_empty()) {
            (Some(t), _) => t.to_string(),
            (None, false) => format!("{TITLE} - {}", self.space_name(self.active)),
            (None, true) => TITLE.to_string(),
        };
        w.set_title(&title);
    }

    fn toggle_stats(&mut self) {
        self.settings.stats = !self.settings.stats;
        self.settings_changed();
    }

    fn settings_changed(&mut self) {
        self.settings.save();
        self.next_stats = Instant::now();
        if !self.settings.stats {
            // hidden stats cost nothing: the GPU counter query is closed until they're shown again
            self.stats_reader = stats::Reader::default();
            self.stats = None;
        }
        self.fit();
        self.redraw();
    }

    fn alert(&mut self) {
        // several agents finishing together make one sound, not a burst
        let now = Instant::now();
        if self.settings.sound && self.last_sound.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(2)) {
            self.last_sound = Some(now);
            platform::alert_sound();
        }
    }

    fn read_stats(&mut self) {
        let own = procmem::process_bytes(std::process::id());
        let agents = self.panes.values().filter_map(|p| p.mem).sum();
        self.stats = Some(self.stats_reader.read(own, agents));
        self.redraw();
    }

    fn read_mem(&mut self) {
        let roots: Vec<u32> = self.panes.values().filter_map(|p| p.pid).collect();
        let m = procmem::tree_bytes(&roots);
        let mut changed = false;
        for p in self.panes.values_mut() {
            let mem = p.pid.and_then(|pid| m.get(&pid).copied());
            // redraw only when the shown number changes, not on every few KB
            changed |= mem.map(procmem::human) != p.mem.map(procmem::human);
            p.mem = mem;
        }
        if changed {
            self.redraw();
        }
    }

    fn side_items(&self, now: Instant) -> Vec<SideItem> {
        (0..self.spaces.len())
            .map(|i| {
                let ws = &self.spaces[i];
                let mut ids = Vec::new();
                ws.root.ids(&mut ids);
                let p = self.panes.get(&ws.focus);
                let detail = [p.and_then(|p| p.branch.clone()), p.and_then(|p| p.cwd.clone())].into_iter().flatten().collect::<Vec<_>>().join("  ");
                SideItem {
                    name: format!("{} {}", i + 1, self.space_name(i)),
                    detail,
                    note: self.notes.iter().rev().find(|n| ids.contains(&n.pane)).map(|n| n.text.clone()),
                    active: i == self.active,
                    status: ids.iter().filter_map(|id| self.panes.get(id)).map(|p| p.activity.status(now, p.unread)).max().unwrap_or(Status::Idle),
                }
            })
            .collect()
    }

    fn note_rows(&self) -> Vec<NoteRow> {
        self.notes
            .iter()
            .rev()
            .map(|n| NoteRow { text: n.text.clone(), place: self.space_of(n.pane).map(|i| self.space_name(i)).unwrap_or_default(), read: n.read })
            .collect()
    }

    fn copy(&self) -> bool {
        let Some(p) = self.focused_pane() else { return false };
        let mut t = p.term.lock();
        match t.selection_to_string().filter(|s| !s.is_empty()) {
            Some(s) => {
                platform::set_clipboard(&s);
                t.selection = None;
                self.redraw();
                true
            }
            None => false,
        }
    }

    fn paste(&self) {
        let (Some(text), Some(p)) = (platform::get_clipboard(), self.focused_pane()) else { return };
        let bracketed = p.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let data = if bracketed {
            // an ESC inside the text could end the paste early and run the rest as typed keys
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r")
        };
        p.send(data.into_bytes());
    }

    fn pane_at(&self, pos: PhysicalPosition<f64>) -> Option<(usize, Rect)> {
        self.pane_rects().into_iter().find(|(_, r)| r.contains(pos.x, pos.y))
    }

    fn point_in(&self, id: usize, pos: PhysicalPosition<f64>) -> Option<(Point, Side)> {
        let r = self.pane_rects().into_iter().find(|(i, _)| *i == id)?.1;
        let p = self.panes.get(&id)?;
        let pad = self.pad() as f64;
        let x = ((pos.x - r.x as f64 - pad) / self.fonts.cell_w as f64).max(0.0);
        let col = (x as usize).min(p.size.cols - 1);
        let row = (((pos.y - r.y as f64 - self.head() as f64 - pad) / self.fonts.cell_h as f64).max(0.0) as usize).min(p.size.rows - 1);
        let offset = p.term.lock().grid().display_offset() as i32;
        let side = if x.fract() < 0.5 { Side::Left } else { Side::Right };
        Some((Point::new(Line(row as i32 - offset), Column(col)), side))
    }

    /// Returns true when the key was an app shortcut. Ctrl+Shift stands in for cmux's Cmd.
    fn shortcut(&mut self, ev: &KeyEvent, el: &ActiveEventLoop) -> bool {
        let (ctrl, shift, alt) = (self.mods.control_key(), self.mods.shift_key(), self.mods.alt_key());
        let PhysicalKey::Code(code) = ev.physical_key else { return false };
        if ctrl && shift {
            let digit = [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9]
                .iter()
                .position(|k| *k == code);
            match (code, digit) {
                (_, Some(8)) => self.show_space(self.spaces.len() - 1),
                (_, Some(i)) => self.show_space(i),
                (KeyCode::KeyN, _) => self.new_workspace(),
                (KeyCode::KeyD, _) => self.split(alt),
                (KeyCode::KeyW, _) if alt => self.close_workspace(el),
                (KeyCode::KeyW, _) => {
                    if let Some(id) = self.focus_id() {
                        self.close_pane(id, el);
                    }
                }
                (KeyCode::KeyH | KeyCode::KeyJ | KeyCode::KeyK | KeyCode::KeyL, _) => {
                    let (down, delta) = match code {
                        KeyCode::KeyH => (false, -0.05),
                        KeyCode::KeyL => (false, 0.05),
                        KeyCode::KeyK => (true, -0.05),
                        _ => (true, 0.05),
                    };
                    if let Some(id) = self.focus_id() {
                        self.spaces[self.active].root.resize(id, down, delta);
                        self.fit();
                    }
                }
                (KeyCode::BracketRight, _) if !self.spaces.is_empty() => self.show_space((self.active + 1) % self.spaces.len()),
                (KeyCode::BracketLeft, _) if !self.spaces.is_empty() => self.show_space((self.active + self.spaces.len() - 1) % self.spaces.len()),
                (KeyCode::KeyU, _) => self.jump_unread(),
                (KeyCode::KeyS, _) => self.toggle_stats(),
                (KeyCode::KeyI, _) => {
                    self.panel = !self.panel;
                    self.redraw();
                }
                (KeyCode::KeyB, _) => {
                    self.settings.sidebar = !self.settings.sidebar;
                    self.settings_changed();
                }
                (KeyCode::Comma, _) => {
                    self.settings_open = !self.settings_open;
                    self.panel = false;
                    self.redraw();
                }
                (KeyCode::KeyR, _) => {
                    self.renaming = Some(self.spaces.get(self.active).and_then(|w| w.name.clone()).unwrap_or_default());
                    self.settings.sidebar = true;
                    self.fit();
                }
                (KeyCode::KeyC, _) => {
                    self.copy();
                }
                (KeyCode::KeyV, _) => self.paste(),
                _ => return false,
            }
            return true;
        }
        if ctrl && alt && !shift {
            let (dx, dy) = match code {
                KeyCode::ArrowLeft => (-1, 0),
                KeyCode::ArrowRight => (1, 0),
                KeyCode::ArrowUp => (0, -1),
                KeyCode::ArrowDown => (0, 1),
                _ => return false,
            };
            if let Some(id) = self.focus_id().and_then(|f| layout::neighbor(&self.pane_rects(), f, dx, dy)) {
                self.focus_pane(id);
            }
            return true;
        }
        false
    }

    fn rename_key(&mut self, ev: &KeyEvent) {
        let Some(name) = self.renaming.as_mut() else { return };
        match &ev.logical_key {
            Key::Named(NamedKey::Enter) => {
                let name = name.trim().to_string();
                if let Some(ws) = self.spaces.get_mut(self.active) {
                    ws.name = (!name.is_empty()).then_some(name);
                }
                self.renaming = None;
            }
            Key::Named(NamedKey::Escape) => self.renaming = None,
            Key::Named(NamedKey::Backspace) => {
                name.pop();
            }
            _ => name.extend(ev.text.as_deref().unwrap_or("").chars().filter(|c| !c.is_control())),
        }
        self.redraw();
    }

    fn key(&mut self, ev: &KeyEvent, el: &ActiveEventLoop) {
        if self.renaming.is_some() {
            return self.rename_key(ev);
        }
        if self.shortcut(ev, el) {
            return;
        }
        let key = &ev.logical_key;
        let (ctrl, shift) = (self.mods.control_key(), self.mods.shift_key());
        match key {
            Key::Named(NamedKey::Escape) if self.panel || self.settings_open => {
                self.panel = false;
                self.settings_open = false;
                return self.redraw();
            }
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("v") => return self.paste(),
            Key::Named(NamedKey::Insert) if shift => return self.paste(),
            // Ctrl+C copies when text is selected, like Windows Terminal, and is ^C otherwise
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("c") && self.copy() => return,
            Key::Character(c) if ctrl && (c == "=" || c == "+") => return self.set_zoom(self.zoom + 0.1),
            Key::Character(c) if ctrl && c == "-" => return self.set_zoom(self.zoom - 0.1),
            Key::Character(c) if ctrl && c == "0" => return self.set_zoom(1.0),
            Key::Named(NamedKey::PageUp | NamedKey::PageDown) if shift => {
                if let Some(p) = self.focused_pane() {
                    p.term.lock().scroll_display(if *key == Key::Named(NamedKey::PageUp) { Scroll::PageUp } else { Scroll::PageDown });
                }
                return self.redraw();
            }
            _ => {}
        }
        let Some(p) = self.focused_pane() else { return };
        let app_cursor = p.term.lock().mode().contains(TermMode::APP_CURSOR);
        if let Some(b) = keys::bytes(key, ev.text.as_deref(), self.mods, app_cursor) {
            let mut t = p.term.lock();
            t.scroll_display(Scroll::Bottom);
            t.selection = None;
            drop(t);
            p.send(b);
        }
    }

    fn wheel(&mut self, lines: i32) {
        let Some((id, _)) = self.pane_at(self.mouse) else { return };
        let Some(p) = self.panes.get(&id) else { return };
        let mut t = p.term.lock();
        let mode = *t.mode();
        if mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE) {
            drop(t);
            let Some((pt, _)) = self.point_in(id, self.mouse) else { return };
            let btn = if lines > 0 { 64 } else { 65 };
            let s = format!("\x1b[<{btn};{};{}M", pt.column.0 + 1, pt.line.0 + 1).repeat(lines.unsigned_abs() as usize);
            self.panes[&id].send(s.into_bytes());
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // full screen apps like less and vim get arrow keys instead of scrollback
            drop(t);
            let arrow = if lines > 0 { "\x1bOA" } else { "\x1bOB" };
            p.send(arrow.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else {
            t.scroll_display(Scroll::Delta(lines));
            drop(t);
            self.redraw();
        }
    }

    /// A left press or release for an app that asked for the mouse, in SGR form
    fn report_click(&self, id: usize, pressed: bool) {
        let (Some((pt, _)), Some(p)) = (self.point_in(id, self.mouse), self.panes.get(&id)) else { return };
        p.send(sgr_click(pt.column.0, pt.line.0, pressed));
    }

    fn click(&mut self, pressed: bool, el: &ActiveEventLoop) {
        if !pressed {
            if let Some(id) = self.app_click.take() {
                self.report_click(id, false);
            }
            if let Some(p) = self.selecting.take().and_then(|id| self.panes.get(&id)) {
                let mut t = p.term.lock();
                if t.selection.as_ref().is_some_and(|s| s.is_empty()) {
                    t.selection = None;
                }
            }
            return self.redraw();
        }
        let (x, y) = (self.mouse.x, self.mouse.y);
        let pad = self.pad();
        let (cw, ch) = (self.fonts.cell_w as i32, self.fonts.cell_h as i32);
        if self.settings_open {
            let (bx, rows) = draw::settings_rects(settings::TOGGLES.len(), self.area(), cw, ch, pad);
            if let Some(i) = rows.iter().position(|r| r.contains(x, y)) {
                let v = (settings::TOGGLES[i].1)(&mut self.settings);
                *v = !*v;
                return self.settings_changed();
            }
            if bx.contains(x, y) {
                return;
            }
            self.settings_open = false;
            self.redraw();
        }
        let was_open = self.panel;
        if self.panel {
            let (bx, rows) = draw::panel_rects(self.notes.len(), self.area(), cw, ch, pad);
            self.panel = false;
            if let Some(i) = rows.iter().position(|r| r.contains(x, y)) {
                let id = self.notes[self.notes.len() - 1 - i].pane;
                return self.focus_pane(id);
            }
            if bx.contains(x, y) {
                return self.redraw();
            }
        }
        if let Some(side) = self.side_rect().filter(|s| s.contains(x, y)) {
            let l = draw::side_layout(self.spaces.len(), self.active, side, ch, pad, self.settings.stats);
            if l.hide.contains(x, y) {
                self.settings.sidebar = false;
                self.settings_changed();
            } else if l.settings.contains(x, y) {
                self.settings_open = true;
                self.panel = false;
                self.redraw();
            } else if l.new.contains(x, y) {
                self.new_workspace();
            } else if l.stats_btn.contains(x, y) {
                self.toggle_stats();
            } else if l.notes.contains(x, y) {
                self.panel = !was_open;
                self.redraw();
            } else if l.close.is_some_and(|c| c.contains(x, y)) {
                self.close_workspace(el);
            } else if let Some(i) = l.items.iter().position(|r| r.contains(x, y)) {
                self.show_space(i);
            }
            return;
        }
        let head = self.head();
        if let Some((id, r)) = self.pane_rects().into_iter().find(|(_, r)| Rect { h: head, ..*r }.contains(x, y)) {
            let area = self.area();
            if !self.settings.sidebar && r.x == area.x && r.y == area.y && draw::header_side_button(r, ch, pad).contains(x, y) {
                self.settings.sidebar = true;
                return self.settings_changed();
            }
            self.focus_pane(id);
            match draw::header_buttons(r, ch, pad).iter().find(|(b, _)| b.contains(x, y)).map(|(_, i)| *i) {
                Some(Icon::SplitRight) => self.split(false),
                Some(Icon::SplitDown) => self.split(true),
                Some(Icon::Close) => self.close_pane(id, el),
                Some(Icon::Sidebar) | None => {}
            }
            return;
        }
        let Some((id, _)) = self.pane_at(self.mouse) else { return };
        if self.focus_id() != Some(id) {
            self.focus_pane(id);
        }
        let mode = *self.panes[&id].term.lock().mode();
        // Shift keeps selecting text, the way other terminals do it
        if mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE) && !self.mods.shift_key() {
            self.panes[&id].term.lock().selection = None;
            self.app_click = Some(id);
            self.report_click(id, true);
        } else if let Some((pt, side)) = self.point_in(id, self.mouse) {
            self.panes[&id].term.lock().selection = Some(Selection::new(SelectionType::Simple, pt, side));
            self.selecting = Some(id);
        }
        self.redraw();
    }

    fn draw(&mut self) {
        let Some(w) = self.window.clone() else { return };
        let px = w.inner_size();
        let (Some(bw), Some(bh)) = (NonZeroU32::new(px.width), NonZeroU32::new(px.height)) else { return };
        let now = Instant::now();
        self.last_draw = now;
        let mut full = self.dirty_all.replace(false) || self.panel || self.settings_open || (px.width, px.height) != self.surface_size;
        self.surface_size = (px.width, px.height);
        let dirty = std::mem::take(&mut self.dirty);
        let items = self.side_items(now);
        let notes = if self.panel { self.note_rows() } else { Vec::new() };
        let unread = self.notes.iter().filter(|n| !n.read).count();
        let (side, area, rects, pad, head) = (self.side_rect(), self.area(), self.pane_rects(), self.pad(), self.head());
        let focus = self.focus_id();
        let ring = (3.0 * self.scale()).round() as i32;
        let (done_rings, side_shown) = (self.settings.done_rings, self.settings.sidebar);
        let toggles: Vec<(&str, bool)> = settings::TOGGLES.iter().map(|(l, f)| (*l, *f(&mut self.settings.clone()))).collect();
        let Some(surface) = self.surface.as_mut() else { return };
        if surface.resize(bw, bh).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else { return };
        // a buffer that was never shown has no old pixels to keep
        full |= buf.age() == 0;
        let mut cv = Canvas { buf: &mut buf, w: bw.get() as usize, h: bh.get() as usize };
        if full {
            // the area shows through the gaps between panes as the dividers
            cv.rect(area, draw::BORDER);
            if let Some(side) = side {
                draw::sidebar(&mut cv, &mut self.fonts, side, pad, &items, self.renaming.as_deref(), unread, self.stats.as_ref(), self.settings.stats);
            }
        }
        let mut damage = Vec::new();
        for (id, r) in &rects {
            let Some(p) = self.panes.get(id) else { continue };
            if !full && !dirty.contains(id) {
                continue;
            }
            let is_focus = focus == Some(*id);
            let title = p.real_title().or(p.folder()).unwrap_or("Terminal");
            let mem = p.mem.map(procmem::human);
            let status = p.activity.status(now, p.unread);
            let side_btn = !side_shown && r.x == area.x && r.y == area.y;
            draw::header(&mut cv, &mut self.fonts, *r, pad, status, title, mem.as_deref(), is_focus, side_btn);
            draw::pane(&mut cv, &mut self.fonts, p, Rect { y: r.y + head, h: r.h - head, ..*r }, pad, self.focused && is_focus);
            if let Some(c) = draw::ring_color(status, done_rings) {
                cv.frame(*r, ring, c);
            }
            damage.push(*r);
        }
        if self.panel {
            draw::panel(&mut cv, &mut self.fonts, area, pad, &notes);
        }
        if self.settings_open {
            draw::settings_panel(&mut cv, &mut self.fonts, area, pad, &toggles);
        }
        let damage: Vec<softbuffer::Rect> = damage
            .iter()
            .filter_map(|r| {
                let (x, y) = (r.x.max(0), r.y.max(0));
                Some(softbuffer::Rect {
                    x: x as u32,
                    y: y as u32,
                    width: NonZeroU32::new((r.x + r.w).min(px.width as i32).saturating_sub(x) as u32)?,
                    height: NonZeroU32::new((r.y + r.h).min(px.height as i32).saturating_sub(y) as u32)?,
                })
            })
            .collect();
        // a redraw Windows asked for with nothing changed still needs the old pixels shown
        let _ = if full || damage.is_empty() { buf.present() } else { buf.present_with_damage(&damage) };
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        // 1200 x 720, shrunk to fit and centred, so the bottom row never hides under the taskbar
        let (mx, my, mw, mh) = el.primary_monitor().map(|m| {
            let (p, s) = (m.position().to_logical::<f64>(m.scale_factor()), m.size().to_logical::<f64>(m.scale_factor()));
            (p.x, p.y, s.width, s.height)
        }).unwrap_or((0.0, 0.0, 1920.0, 1080.0));
        let (w, h) = (1200.0f64.min(mw * 0.85), 720.0f64.min(mh * 0.72));
        let attrs = Window::default_attributes()
            .with_title(TITLE)
            .with_inner_size(LogicalSize::new(w, h))
            .with_position(LogicalPosition::new(mx + (mw - w) / 2.0, my + ((mh - h) / 2.0 - 40.0).max(0.0)));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Icon 1 is brand/logo/apps/terminal/azaro-terminal.ico, put into the exe by build.rs
            attrs.with_window_icon(Icon::from_resource(1, None).ok()).with_taskbar_icon(Icon::from_resource(1, None).ok())
        };
        let Ok(w) = el.create_window(attrs) else { return el.exit() };
        let w = Rc::new(w);
        match softbuffer::Context::new(w.clone()).and_then(|c| softbuffer::Surface::new(&c, w.clone())) {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                eprintln!("cannot draw to the window: {e}");
                return el.exit();
            }
        }
        self.window = Some(w);
        self.fonts.set_size(FONT_PX * self.scale());
        self.new_workspace();
        if self.spaces.is_empty() {
            el.exit();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let looking = if self.focused { self.focus_id() } else { None };
        let (mut changed, mut finished) = (false, false);
        for (id, p) in self.panes.iter_mut() {
            let was = p.activity.status(now, p.unread);
            if p.activity.tick(now, looking == Some(*id)) {
                changed = true;
                finished |= was != Status::Done && p.activity.status(now, p.unread) == Status::Done;
            }
        }
        if changed {
            self.redraw();
        }
        if finished && self.settings.done_rings {
            self.alert();
        }
        // RAM is only read while someone can see it
        if self.visible() && now >= self.next_mem {
            self.read_mem();
            self.next_mem = now + MEM_EVERY;
        }
        // PC stats are only read while the section is open and someone can see it
        let stats_on = self.settings.stats && self.settings.sidebar && self.visible();
        if stats_on && now >= self.next_stats {
            self.read_stats();
            self.next_stats = now + STATS_EVERY;
        }
        let mut wake = self.visible().then_some(self.next_mem);
        if stats_on {
            wake = Some(wake.map_or(self.next_stats, |w| w.min(self.next_stats)));
        }
        if self.draw_pending.get() {
            let at = self.last_draw + FRAME;
            if now >= at {
                self.draw_pending.set(false);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            } else {
                wake = Some(wake.map_or(at, |w| w.min(at)));
            }
        }
        for t in self.panes.values().filter_map(|p| p.activity.next_check()) {
            wake = Some(wake.map_or(t, |w| w.min(t)));
        }
        el.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn user_event(&mut self, el: &ActiveEventLoop, e: UserEvent) {
        match e {
            UserEvent::Osc(id, osc::Osc::Notify(text)) => self.notify(id, text),
            UserEvent::Osc(id, osc::Osc::Cwd(dir)) => {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.set_cwd(dir);
                    self.redraw();
                }
            }
            UserEvent::Term(id, e) => {
                let Some(p) = self.panes.get_mut(&id) else { return };
                match e {
                    Event::Wakeup => {
                        if p.activity.output(Instant::now()) {
                            self.redraw();
                        }
                        // panes in hidden workspaces keep running but cost no drawing
                        if self.spaces.get(self.active).is_some_and(|w| w.root.contains(id)) {
                            self.mark(id);
                        }
                    }
                    Event::Title(t) => {
                        p.title = t;
                        self.mark(id);
                        self.update_title();
                    }
                    Event::ResetTitle => {
                        p.title.clear();
                        self.update_title();
                    }
                    Event::Bell => {
                        let text = p.real_title().unwrap_or("Bell").to_string();
                        self.notify(id, text);
                    }
                    Event::ClipboardStore(_, s) => platform::set_clipboard(&s),
                    Event::ClipboardLoad(_, f) => p.send(f(&platform::get_clipboard().unwrap_or_default()).into_bytes()),
                    Event::ColorRequest(i, f) => {
                        let c = draw::by_index(p.term.lock().colors(), i);
                        p.send(f(Rgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 }).into_bytes());
                    }
                    Event::TextAreaSizeRequest(f) => {
                        let ws = WindowSize { num_lines: p.size.rows as u16, num_cols: p.size.cols as u16, cell_width: self.fonts.cell_w as u16, cell_height: self.fonts.cell_h as u16 };
                        p.send(f(ws).into_bytes());
                    }
                    Event::PtyWrite(s) => p.send(s.into_bytes()),
                    Event::Exit | Event::ChildExit(_) => self.close_pane(id, el),
                    _ => {}
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(_) => self.fit(),
            WindowEvent::Occluded(o) => {
                self.occluded = o;
                self.redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => self.set_zoom(self.zoom),
            WindowEvent::Focused(f) => {
                self.focused = f;
                // coming back to the window counts as seeing the pane you left focused
                if let Some(id) = self.focus_id().filter(|_| f) {
                    self.focus_pane(id);
                }
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => self.key(&event, el),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y * 3.0) as i32,
                    MouseScrollDelta::PixelDelta(p) => (p.y / self.fonts.cell_h as f64) as i32,
                };
                if lines != 0 {
                    self.wheel(lines);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = position;
                if let Some(id) = self.selecting {
                    if let (Some((pt, side)), Some(p)) = (self.point_in(id, position), self.panes.get(&id)) {
                        if let Some(s) = p.term.lock().selection.as_mut() {
                            s.update(pt, side);
                        }
                        self.mark(id);
                    }
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => self.click(state == ElementState::Pressed, el),
            // right click copies a selection, or pastes when nothing is selected, like the Windows console
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                if let Some((id, _)) = self.pane_at(self.mouse) {
                    if self.focus_id() != Some(id) {
                        self.focus_pane(id);
                    }
                    if !self.copy() {
                        self.paste();
                    }
                }
            }
            _ => {}
        }
    }
}

/// Press and release of the left button, columns and rows from 0
fn sgr_click(column: usize, line: i32, pressed: bool) -> Vec<u8> {
    format!("\x1b[<0;{};{}{}", column + 1, line.max(0) + 1, if pressed { 'M' } else { 'm' }).into_bytes()
}

#[cfg(test)]
mod click_tests {
    #[test]
    fn a_click_is_sent_as_sgr() {
        assert_eq!(super::sgr_click(0, 0, true), b"\x1b[<0;1;1M");
        assert_eq!(super::sgr_click(4, 2, false), b"\x1b[<0;5;3m");
    }
}
