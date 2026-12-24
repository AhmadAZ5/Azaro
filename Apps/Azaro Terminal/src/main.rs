// No console window behind the terminal in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bidi;
mod colors;
mod draw;
mod font;
mod keys;
mod layout;
mod osc;
mod pane;
mod platform;
mod procmem;
mod script;
mod settings;
mod single;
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
use winit::window::{CursorIcon, UserAttentionType, Window, WindowId};

use colors::{Palette, Theme};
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
const DRAG_SCROLL_EVERY: Duration = Duration::from_millis(50);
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

/// What one window owns. Panes, notes and settings are shared by all of them.
struct Win {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    spaces: Vec<Workspace>,
    active: usize,
    panel: bool,
    settings_open: bool,
    renaming: Option<String>,
    mods: ModifiersState,
    mouse: PhysicalPosition<f64>,
    selecting: Option<usize>,
    /// the pane that got a mouse press and still waits for its release
    app_click: Option<usize>,
    /// the last cell reported to that pane
    app_cell: (usize, i32),
    /// the workspace pressed in the sidebar, and where
    drag: Option<(usize, PhysicalPosition<f64>)>,
    focused: bool,
    occluded: bool,
    /// Panes whose pixels changed since the last frame; everything else keeps last frame's pixels.
    dirty: HashSet<usize>,
    dirty_all: Cell<bool>,
    draw_pending: Cell<bool>,
    last_draw: Instant,
    next_drag_scroll: Instant,
    surface_size: (u32, u32),
}

impl Win {
    fn new() -> Win {
        Win {
            window: None,
            surface: None,
            spaces: Vec::new(),
            active: 0,
            panel: false,
            settings_open: false,
            renaming: None,
            mods: ModifiersState::empty(),
            mouse: PhysicalPosition::new(0.0, 0.0),
            selecting: None,
            app_click: None,
            app_cell: (0, 0),
            drag: None,
            // winit reports focus when the window gets it; a window opened in the background never does
            focused: false,
            occluded: false,
            dirty: HashSet::new(),
            dirty_all: Cell::new(true),
            draw_pending: Cell::new(true),
            last_draw: Instant::now(),
            next_drag_scroll: Instant::now(),
            surface_size: (0, 0),
        }
    }

    fn id(&self) -> Option<WindowId> {
        self.window.as_ref().map(|w| w.id())
    }

    fn contains(&self, pane: usize) -> bool {
        self.spaces.iter().any(|s| s.root.contains(pane))
    }

    /// Takes a workspace out, keeping the same one on screen when it can.
    fn take_space(&mut self, i: usize) -> Option<Workspace> {
        if i >= self.spaces.len() {
            return None;
        }
        let ws = self.spaces.remove(i);
        if self.active > i || self.active >= self.spaces.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.renaming = None;
        self.selecting = None;
        self.app_click = None;
        Some(ws)
    }

    fn give_space(&mut self, ws: Workspace) {
        self.spaces.push(ws);
        self.active = self.spaces.len() - 1;
        self.renaming = None;
    }
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    first_shell: Option<tty::Shell>,
    first_cwd: Option<String>,
    /// the window whose event is being handled
    w: Win,
    /// every other window
    rest: Vec<Win>,
    fonts: font::Fonts,
    zoom: f32,
    panes: HashMap<usize, Pane>,
    next_id: usize,
    notes: Vec<Note>,
    settings: Settings,
    palette: Palette,
    color_note: Option<String>,
    last_sound: Option<Instant>,
    next_mem: Instant,
    stats: Option<stats::Stats>,
    stats_reader: stats::Reader,
    next_stats: Instant,
    script: Option<script::Script>,
}

/// A path with spaces must arrive as one program, not as several words
fn shell_from(args: Vec<String>) -> Option<tty::Shell> {
    let mut args = args.into_iter();
    args.next().map(|p| tty::Shell::new(if p.contains(' ') { format!("\"{p}\"") } else { p }, args.collect()))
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
    let mut args = std::env::args().skip(1).peekable();
    let mut script = None;
    if args.next_if(|a| a == "--script").is_some() {
        let (Some(steps), Some(out)) = (args.next(), args.next()) else {
            eprintln!("use: --script <steps file> <out folder> <program> [args]");
            std::process::exit(2);
        };
        match script::Script::load(&steps, &out) {
            Ok(s) if args.peek().is_some() => script = Some(s),
            Ok(_) => std::process::exit(2),
            Err(e) => {
                // a release build has no console, so the reason goes where the caller looks
                let _ = std::fs::create_dir_all(&out);
                let _ = std::fs::write(std::path::Path::new(&out).join("result.txt"), format!("fail: {e}"));
                std::process::exit(2);
            }
        }
    }
    let args: Vec<String> = args.collect();
    // a script run is its own process and never joins the window you have open
    if script.is_none() {
        let cwd = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
        let name = single::pipe_name();
        if single::hand_over(&name, &single::Request { cwd, args: args.clone() }) {
            return;
        }
        let proxy = el.create_proxy();
        single::serve(&name, move |r| {
            let _ = proxy.send_event(UserEvent::Open(r));
        });
    }
    let first_shell = shell_from(args);
    // a script run neither reads nor writes your settings, and makes no sound
    let settings = if script.is_some() { Settings { sound: false, done_rings: false, stats: false, sidebar: false, rtl: true, theme: Theme::Azaro } } else { Settings::load() };
    let (palette, color_note) = if script.is_some() {
        (Palette::from_theme(settings.theme), None)
    } else {
        Palette::load(settings.theme)
    };
    let mut app = App {
        proxy: el.create_proxy(),
        first_shell,
        first_cwd: None,
        w: Win::new(),
        rest: Vec::new(),
        fonts,
        zoom: 1.0,
        panes: HashMap::new(),
        next_id: 1,
        notes: Vec::new(),
        settings,
        palette,
        color_note,
        last_sound: None,
        next_mem: Instant::now(),
        stats: None,
        stats_reader: stats::Reader::default(),
        next_stats: Instant::now(),
        script,
    };
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("{e}");
    }
    if let Some(script) = app.script.take() {
        // closes the program that was driven
        app.panes.clear();
        std::process::exit(script.code.unwrap_or(1));
    }
}

impl App {
    fn scale(&self) -> f32 {
        self.w.window.as_ref().map_or(1.0, |w| w.scale_factor() as f32)
    }

    fn pad(&self) -> i32 {
        (PAD * self.scale()) as i32
    }

    /// Makes `id` the current window.
    fn use_window(&mut self, id: WindowId) -> bool {
        if self.w.id() == Some(id) {
            return true;
        }
        let Some(i) = self.rest.iter().position(|w| w.id() == Some(id)) else { return false };
        std::mem::swap(&mut self.w, &mut self.rest[i]);
        true
    }

    /// Makes the window holding this pane the current one.
    fn use_window_of(&mut self, pane: usize) -> bool {
        if self.w.contains(pane) {
            return true;
        }
        let id = self.rest.iter().find(|w| w.contains(pane)).and_then(Win::id);
        id.is_some_and(|id| self.use_window(id))
    }

    fn each_window(&mut self, mut f: impl FnMut(&mut App)) {
        let current = self.w.id();
        let ids: Vec<WindowId> = std::iter::once(&self.w).chain(&self.rest).filter_map(Win::id).collect();
        for id in ids {
            if self.use_window(id) {
                f(self);
            }
        }
        if let Some(id) = current {
            self.use_window(id);
        }
    }

    /// For changes every window shows: notes, stats, settings.
    fn redraw_all(&self) {
        for w in std::iter::once(&self.w).chain(&self.rest) {
            w.dirty_all.set(true);
            w.draw_pending.set(true);
        }
    }

    /// Closes the current window and everything still running in it. The last one ends the program.
    fn close_window(&mut self, el: &ActiveEventLoop) {
        let mut ids = Vec::new();
        for ws in &self.w.spaces {
            ws.root.ids(&mut ids);
        }
        for id in ids {
            self.panes.remove(&id);
            self.notes.retain(|n| n.pane != id);
        }
        match self.rest.pop() {
            Some(next) => {
                self.w = next;
                self.redraw_all();
            }
            None => el.exit(),
        }
    }

    fn open_window(&self, el: &ActiveEventLoop, at: Option<PhysicalPosition<i32>>) -> Option<Win> {
        // 1200 x 720, shrunk to fit and centred, so the bottom row never hides under the taskbar
        let (mx, my, mw, mh) = el.primary_monitor().map(|m| {
            let (p, s) = (m.position().to_logical::<f64>(m.scale_factor()), m.size().to_logical::<f64>(m.scale_factor()));
            (p.x, p.y, s.width, s.height)
        }).unwrap_or((0.0, 0.0, 1920.0, 1080.0));
        let (w, h) = (1200.0f64.min(mw * 0.85), 720.0f64.min(mh * 0.72));
        let attrs = Window::default_attributes().with_title(TITLE).with_inner_size(LogicalSize::new(w, h));
        let attrs = match at {
            Some(p) => attrs.with_position(p),
            None => {
                // each further window steps aside, so it doesn't hide the one before
                let step = 32.0 * self.rest.len() as f64 + if self.w.window.is_some() { 32.0 } else { 0.0 };
                attrs.with_position(LogicalPosition::new(mx + (mw - w) / 2.0 + step, my + ((mh - h) / 2.0 - 40.0).max(0.0) + step))
            }
        };
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Icon 1 is brand/logo/apps/terminal/azaro-terminal.ico, put into the exe by build.rs
            attrs.with_window_icon(Icon::from_resource(1, None).ok()).with_taskbar_icon(Icon::from_resource(1, None).ok())
        };
        // a script run shows no window and takes no focus
        let attrs = if self.script.is_some() { attrs.with_visible(false).with_active(false) } else { attrs };
        let w = Rc::new(el.create_window(attrs).ok()?);
        match softbuffer::Context::new(w.clone()).and_then(|c| softbuffer::Surface::new(&c, w.clone())) {
            Ok(surface) => Some(Win { window: Some(w), surface: Some(surface), ..Win::new() }),
            Err(e) => {
                eprintln!("cannot draw to the window: {e}");
                None
            }
        }
    }

    /// Another launch asked for a window.
    fn open_request(&mut self, el: &ActiveEventLoop, r: single::Request) {
        let Some(win) = self.open_window(el, None) else { return };
        self.rest.push(std::mem::replace(&mut self.w, win));
        self.first_shell = shell_from(r.args);
        self.first_cwd = Some(r.cwd).filter(|c| !c.is_empty());
        self.new_workspace();
        if self.w.spaces.is_empty() {
            return self.close_window(el);
        }
        if let Some(w) = &self.w.window {
            w.focus_window();
        }
    }

    /// A workspace let go after a drag: onto another window joins it, anywhere else gets its own window.
    fn drop_space(&mut self, i: usize, el: &ActiveEventLoop) {
        let Some(source) = self.w.window.clone() else { return };
        let Ok(origin) = source.inner_position() else { return };
        let at = PhysicalPosition::new(origin.x + self.w.mouse.x as i32, origin.y + self.w.mouse.y as i32);
        let under = platform::window_at(at.x, at.y);
        if under.is_some() && under == platform::handle(&source) {
            return;
        }
        let target = self.rest.iter().position(|w| under.is_some() && w.window.as_deref().and_then(platform::handle) == under);
        let mut target = match target {
            Some(t) => self.rest.remove(t),
            // a window's only workspace is already a window of its own
            None if self.w.spaces.len() < 2 => return,
            None => match self.open_window(el, Some(PhysicalPosition::new(at.x - 100, at.y - 16))) {
                Some(w) => w,
                None => return,
            },
        };
        let Some(ws) = self.w.take_space(i) else { return };
        target.give_space(ws);
        if self.w.spaces.is_empty() {
            self.w = target;
        } else {
            self.fit();
            self.update_title();
            self.rest.push(std::mem::replace(&mut self.w, target));
        }
        if let Some(w) = &self.w.window {
            w.focus_window();
        }
        if let Some(id) = self.focus_id() {
            self.focus_pane(id);
        }
    }

    /// Everything gets drawn again at the next frame.
    fn redraw(&self) {
        self.w.dirty_all.set(true);
        self.w.draw_pending.set(true);
    }

    /// Only this pane gets drawn again at the next frame.
    fn mark(&mut self, id: usize) {
        self.w.dirty.insert(id);
        self.w.draw_pending.set(true);
    }

    fn visible(&self) -> bool {
        let w = self.window_rect();
        !self.w.occluded && w.w > 0 && w.h > 0
    }

    fn head(&self) -> i32 {
        draw::header_h(self.fonts.cell_h as i32, self.pad())
    }

    fn window_rect(&self) -> Rect {
        let s = self.w.window.as_ref().map(|w| w.inner_size()).unwrap_or_default();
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
        if let Some(ws) = self.w.spaces.get(self.w.active) {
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
        // shortcut: one font size for all windows, give each its own when screens with different scaling matter
        self.fonts.set_size(FONT_PX * self.zoom * self.scale());
        self.each_window(App::fit);
    }

    fn focus_id(&self) -> Option<usize> {
        self.w.spaces.get(self.w.active).map(|w| w.focus)
    }

    fn focused_pane(&self) -> Option<&Pane> {
        self.panes.get(&self.focus_id()?)
    }

    fn space_of(&self, id: usize) -> Option<usize> {
        self.w.spaces.iter().position(|w| w.root.contains(id))
    }

    fn new_pane(&mut self) -> Option<usize> {
        let id = self.next_id;
        let cwd = self.first_cwd.take().or_else(|| self.focused_pane().and_then(|p| p.cwd.clone()));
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
        self.w.spaces.push(Workspace { name: None, root: Node::Leaf(id), focus: id });
        self.w.active = self.w.spaces.len() - 1;
        self.fit();
        self.update_title();
    }

    fn split(&mut self, down: bool) {
        let Some(target) = self.focus_id() else { return };
        let Some(id) = self.new_pane() else { return };
        let ws = &mut self.w.spaces[self.w.active];
        ws.root.split(target, id, down);
        ws.focus = id;
        self.fit();
    }

    fn close_pane(&mut self, id: usize, el: &ActiveEventLoop) {
        let Some(si) = self.space_of(id) else { return };
        let ws = &mut self.w.spaces[si];
        if matches!(ws.root, Node::Leaf(_)) {
            self.w.take_space(si);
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
        if self.w.selecting == Some(id) {
            self.w.selecting = None;
        }
        if self.w.spaces.is_empty() {
            return self.close_window(el);
        }
        self.fit();
        self.update_title();
    }

    fn close_workspace(&mut self, el: &ActiveEventLoop) {
        let Some(ws) = self.w.spaces.get(self.w.active) else { return };
        let mut ids = Vec::new();
        ws.root.ids(&mut ids);
        for id in ids {
            self.close_pane(id, el);
        }
    }

    fn show_space(&mut self, i: usize) {
        if i < self.w.spaces.len() {
            self.w.active = i;
            self.w.renaming = None;
            if let Some(id) = self.focus_id() {
                self.focus_pane(id);
            }
        }
    }

    /// Show and focus a pane, wherever it is, and clear its ring.
    fn focus_pane(&mut self, id: usize) {
        if !self.w.contains(id)
            && self.use_window_of(id)
            && let Some(w) = &self.w.window
        {
            w.focus_window();
        }
        let Some(si) = self.space_of(id) else { return };
        self.w.active = si;
        self.w.spaces[si].focus = id;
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
        let looking = self.w.focused && self.focus_id() == Some(id);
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
        if !self.w.focused {
            if let Some(w) = &self.w.window {
                w.request_user_attention(Some(UserAttentionType::Informational));
            }
        }
        self.redraw_all();
    }

    fn space_name(&self, i: usize) -> String {
        self.name_of(&self.w.spaces[i], i)
    }

    fn name_of(&self, ws: &Workspace, i: usize) -> String {
        ws.name.clone().or_else(|| self.panes.get(&ws.focus).and_then(|p| p.folder().map(str::to_string))).unwrap_or_else(|| format!("Workspace {}", i + 1))
    }

    fn update_title(&self) {
        let Some(w) = &self.w.window else { return };
        let title = match (self.focused_pane().and_then(Pane::real_title), self.w.spaces.is_empty()) {
            (Some(t), _) => t.to_string(),
            (None, false) => format!("{TITLE} - {}", self.space_name(self.w.active)),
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
        self.each_window(App::fit);
        self.redraw_all();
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
        self.redraw_all();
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
            self.redraw_all();
        }
    }

    fn side_items(&self, now: Instant) -> Vec<SideItem> {
        (0..self.w.spaces.len())
            .map(|i| {
                let ws = &self.w.spaces[i];
                let mut ids = Vec::new();
                ws.root.ids(&mut ids);
                let p = self.panes.get(&ws.focus);
                let detail = [p.and_then(|p| p.branch.clone()), p.and_then(|p| p.cwd.clone())].into_iter().flatten().collect::<Vec<_>>().join("  ");
                SideItem {
                    name: format!("{} {}", i + 1, self.space_name(i)),
                    detail,
                    note: self.notes.iter().rev().find(|n| ids.contains(&n.pane)).map(|n| n.text.clone()),
                    active: i == self.w.active,
                    status: ids.iter().filter_map(|id| self.panes.get(id)).map(|p| p.activity.status(now, p.unread)).max().unwrap_or(Status::Idle),
                }
            })
            .collect()
    }

    fn note_rows(&self) -> Vec<NoteRow> {
        self.notes
            .iter()
            .rev()
            .map(|n| NoteRow { text: n.text.clone(), place: std::iter::once(&self.w).chain(&self.rest).find_map(|w| w.spaces.iter().enumerate().find(|(_, s)| s.root.contains(n.pane))).map(|(i, s)| self.name_of(s, i)).unwrap_or_default(), read: n.read })
            .collect()
    }

    fn copy(&self) -> bool {
        let Some(p) = self.focused_pane() else { return false };
        let cols = p.size.cols;
        let mut t = p.term.lock();
        match t.selection_to_string().map(|s| clean_copy(&s, cols)).filter(|s| !s.is_empty()) {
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
        let clean = clean_paste(&text);
        if clean.is_empty() {
            return;
        }
        let bracketed = p.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let data = if bracketed {
            // an ESC inside the text could end the paste early and run the rest as typed keys
            format!("\x1b[200~{}\x1b[201~", clean.replace('\x1b', ""))
        } else {
            clean.replace('\n', "\r")
        };
        p.send(data.into_bytes());
    }

    fn pane_at(&self, pos: PhysicalPosition<f64>) -> Option<(usize, Rect)> {
        self.pane_rects().into_iter().find(|(_, r)| r.contains(pos.x, pos.y))
    }

    fn point_in(&self, id: usize, pos: PhysicalPosition<f64>) -> Option<(Point, Side)> {
        let r = self.pane_rects().into_iter().find(|(i, _)| *i == id)?.1;
        let p = self.panes.get(&id)?;
        let t = p.term.lock();
        let offset = t.grid().display_offset() as i32;
        let (mut pt, mut side) = grid_point(r, self.head(), self.pad() as f64, self.fonts.cell_w, self.fonts.cell_h, p.size, offset, pos.x, pos.y);
        // the mouse is over a screen column, the grid wants the column the letter was typed at
        if self.settings.rtl
            && let Some(cells) = bidi::layout(&draw::row_chars(t.grid(), pt.line))
            && let Some(col) = cells.iter().position(|c| c.col == pt.column.0)
        {
            pt.column = Column(col);
            if cells[col].rtl {
                side = if side == Side::Left { Side::Right } else { Side::Left };
            }
        }
        Some((pt, side))
    }

    fn drag_scroll_lines(&self, id: usize) -> i32 {
        let Some((_, r)) = self.pane_rects().into_iter().find(|(i, _)| *i == id) else { return 0 };
        let Some(p) = self.panes.get(&id) else { return 0 };
        edge_scroll_lines(r, self.head(), self.pad() as f64, self.fonts.cell_h, p.size.rows, self.w.mouse.y)
    }

    fn extend_selection(&mut self, id: usize, pos: PhysicalPosition<f64>) {
        if let (Some((pt, side)), Some(p)) = (self.point_in(id, pos), self.panes.get(&id)) {
            if let Some(s) = p.term.lock().selection.as_mut() {
                s.update(pt, side);
            }
            self.mark(id);
        }
    }

    /// Returns true when the key was an app shortcut. Ctrl+Shift stands in for cmux's Cmd.
    fn shortcut(&mut self, ev: &KeyEvent, el: &ActiveEventLoop) -> bool {
        let (ctrl, shift, alt) = (self.w.mods.control_key(), self.w.mods.shift_key(), self.w.mods.alt_key());
        let PhysicalKey::Code(code) = ev.physical_key else { return false };
        if ctrl && shift {
            let digit = [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9]
                .iter()
                .position(|k| *k == code);
            match (code, digit) {
                (_, Some(8)) => self.show_space(self.w.spaces.len() - 1),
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
                        self.w.spaces[self.w.active].root.resize(id, down, delta);
                        self.fit();
                    }
                }
                (KeyCode::BracketRight, _) if !self.w.spaces.is_empty() => self.show_space((self.w.active + 1) % self.w.spaces.len()),
                (KeyCode::BracketLeft, _) if !self.w.spaces.is_empty() => self.show_space((self.w.active + self.w.spaces.len() - 1) % self.w.spaces.len()),
                (KeyCode::KeyU, _) => self.jump_unread(),
                (KeyCode::KeyS, _) => self.toggle_stats(),
                (KeyCode::KeyI, _) => {
                    self.w.panel = !self.w.panel;
                    self.redraw();
                }
                (KeyCode::KeyB, _) => {
                    self.settings.sidebar = !self.settings.sidebar;
                    self.settings_changed();
                }
                (KeyCode::Comma, _) => {
                    self.w.settings_open = !self.w.settings_open;
                    self.w.panel = false;
                    self.redraw();
                }
                (KeyCode::KeyR, _) => {
                    self.w.renaming = Some(self.w.spaces.get(self.w.active).and_then(|w| w.name.clone()).unwrap_or_default());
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
        let Some(name) = self.w.renaming.as_mut() else { return };
        match &ev.logical_key {
            Key::Named(NamedKey::Enter) => {
                let name = name.trim().to_string();
                if let Some(ws) = self.w.spaces.get_mut(self.w.active) {
                    ws.name = (!name.is_empty()).then_some(name);
                }
                self.w.renaming = None;
            }
            Key::Named(NamedKey::Escape) => self.w.renaming = None,
            Key::Named(NamedKey::Backspace) => {
                name.pop();
            }
            _ => name.extend(ev.text.as_deref().unwrap_or("").chars().filter(|c| !c.is_control())),
        }
        self.redraw();
    }

    fn key(&mut self, ev: &KeyEvent, el: &ActiveEventLoop) {
        if self.w.renaming.is_some() {
            return self.rename_key(ev);
        }
        if self.shortcut(ev, el) {
            return;
        }
        let key = &ev.logical_key;
        let (ctrl, shift) = (self.w.mods.control_key(), self.w.mods.shift_key());
        match key {
            Key::Named(NamedKey::Escape) if self.w.panel || self.w.settings_open => {
                self.w.panel = false;
                self.w.settings_open = false;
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
        if let Some(b) = keys::bytes(key, ev.text.as_deref(), self.w.mods, app_cursor) {
            let mut t = p.term.lock();
            t.scroll_display(Scroll::Bottom);
            t.selection = None;
            drop(t);
            p.send(b);
        }
    }

    fn wheel(&mut self, lines: i32) {
        let id = if let Some(id) = self.w.selecting {
            id
        } else if let Some((id, _)) = self.pane_at(self.w.mouse) {
            id
        } else {
            return;
        };
        let Some(p) = self.panes.get(&id) else { return };
        let mut t = p.term.lock();
        let mode = *t.mode();
        if self.w.selecting.is_none() && mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE) {
            drop(t);
            let Some((pt, _)) = self.point_in(id, self.w.mouse) else { return };
            let btn = if lines > 0 { 64 } else { 65 };
            let s = format!("\x1b[<{btn};{};{}M", pt.column.0 + 1, pt.line.0 + 1).repeat(lines.unsigned_abs() as usize);
            self.panes[&id].send(s.into_bytes());
        } else if self.w.selecting.is_none() && mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // full screen apps like less and vim get arrow keys instead of scrollback
            drop(t);
            let arrow = if lines > 0 { "\x1bOA" } else { "\x1bOB" };
            p.send(arrow.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else {
            t.scroll_display(Scroll::Delta(lines));
            drop(t);
            if self.w.selecting == Some(id) {
                self.extend_selection(id, self.w.mouse);
            }
            self.redraw();
        }
    }

    /// A left press or release for an app that asked for the mouse, in SGR form
    fn report_click(&self, id: usize, pressed: bool) {
        let (Some((pt, _)), Some(p)) = (self.point_in(id, self.w.mouse), self.panes.get(&id)) else { return };
        p.send(sgr_click(pt.column.0, pt.line.0, pressed));
    }

    /// The mouse moved with the button down, for programs that asked to hear it (SGR motion).
    fn report_motion(&mut self, id: usize) {
        let (Some((pt, _)), Some(p)) = (self.point_in(id, self.w.mouse), self.panes.get(&id)) else { return };
        let cell = (pt.column.0, pt.line.0);
        if cell != self.w.app_cell && p.term.lock().mode().intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
            p.send(format!("\x1b[<32;{};{}M", cell.0 + 1, cell.1.max(0) + 1).into_bytes());
            self.w.app_cell = cell;
        }
    }

    fn dragged(&self, from: PhysicalPosition<f64>) -> bool {
        let far = 8.0 * self.scale() as f64;
        (self.w.mouse.x - from.x).abs() > far || (self.w.mouse.y - from.y).abs() > far
    }

    fn click(&mut self, pressed: bool, el: &ActiveEventLoop) {
        if !pressed {
            if let Some((i, from)) = self.w.drag.take() {
                if let Some(w) = &self.w.window {
                    w.set_cursor(CursorIcon::Default);
                }
                if self.dragged(from) {
                    return self.drop_space(i, el);
                }
            }
            if let Some(id) = self.w.app_click.take() {
                self.report_click(id, false);
            }
            if let Some(p) = self.w.selecting.take().and_then(|id| self.panes.get(&id)) {
                let mut t = p.term.lock();
                if t.selection.as_ref().is_some_and(|s| s.is_empty()) {
                    t.selection = None;
                }
            }
            return self.redraw();
        }
        let (x, y) = (self.w.mouse.x, self.w.mouse.y);
        let pad = self.pad();
        let (cw, ch) = (self.fonts.cell_w as i32, self.fonts.cell_h as i32);
        if self.w.settings_open {
            let l = draw::settings_rects(settings::TOGGLES.len(), self.area(), cw, ch, pad);
            if let Some(i) = l.rows.iter().position(|r| r.contains(x, y)) {
                let v = (settings::TOGGLES[i].1)(&mut self.settings);
                *v = !*v;
                return self.settings_changed();
            }
            if let Some((_, theme)) = l.themes.iter().find(|(r, _)| r.contains(x, y)) {
                self.settings.theme = *theme;
                self.palette = Palette::from_theme(*theme);
                self.palette.save();
                self.color_note = Some(format!("Theme: {} (saved to colors.txt)", theme.label()));
                return self.settings_changed();
            }
            if l.edit_colors.contains(x, y) {
                if let Some(path) = self.palette.ensure_file() {
                    platform::open_file(&path);
                    self.color_note = Some("Opened colors.txt - save then click Reload colors".into());
                } else {
                    self.color_note = Some("Could not create colors.txt here".into());
                }
                return self.redraw();
            }
            if l.reload_colors.contains(x, y) {
                let (pal, err) = Palette::load(self.settings.theme);
                self.palette = pal;
                self.color_note = Some(err.unwrap_or_else(|| "Reloaded colors.txt".into()));
                return self.redraw();
            }
            if l.panel.contains(x, y) {
                return;
            }
            self.w.settings_open = false;
            self.redraw();
        }
        let was_open = self.w.panel;
        if self.w.panel {
            let (bx, rows) = draw::panel_rects(self.notes.len(), self.area(), cw, ch, pad);
            self.w.panel = false;
            if let Some(i) = rows.iter().position(|r| r.contains(x, y)) {
                let id = self.notes[self.notes.len() - 1 - i].pane;
                return self.focus_pane(id);
            }
            if bx.contains(x, y) {
                return self.redraw();
            }
        }
        if let Some(side) = self.side_rect().filter(|s| s.contains(x, y)) {
            let l = draw::side_layout(self.w.spaces.len(), self.w.active, side, ch, pad, self.settings.stats);
            if l.hide.contains(x, y) {
                self.settings.sidebar = false;
                self.settings_changed();
            } else if l.settings.contains(x, y) {
                self.w.settings_open = true;
                self.w.panel = false;
                self.redraw();
            } else if l.new.contains(x, y) {
                self.new_workspace();
            } else if l.stats_btn.contains(x, y) {
                self.toggle_stats();
            } else if l.notes.contains(x, y) {
                self.w.panel = !was_open;
                self.redraw();
            } else if l.close.is_some_and(|c| c.contains(x, y)) {
                self.close_workspace(el);
            } else if let Some(i) = l.items.iter().position(|r| r.contains(x, y)) {
                self.show_space(i);
                self.w.drag = Some((i, self.w.mouse));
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
        let Some((id, _)) = self.pane_at(self.w.mouse) else { return };
        if self.focus_id() != Some(id) {
            self.focus_pane(id);
        }
        let mode = *self.panes[&id].term.lock().mode();
        // Shift keeps selecting text, the way other terminals do it
        if mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE) && !self.w.mods.shift_key() {
            self.panes[&id].term.lock().selection = None;
            self.w.app_click = Some(id);
            self.w.app_cell = self.point_in(id, self.w.mouse).map_or((0, 0), |(pt, _)| (pt.column.0, pt.line.0));
            self.report_click(id, true);
        } else if let Some((pt, side)) = self.point_in(id, self.w.mouse) {
            let extend = self.w.mods.shift_key();
            apply_selection_click(&mut self.panes[&id].term.lock().selection, pt, side, extend);
            self.w.selecting = Some(id);
        }
        self.redraw();
    }

    /// The shown rows of the first pane, as text
    fn screen(&self) -> Vec<String> {
        let Some(p) = self.focused_pane() else { return Vec::new() };
        let t = p.term.lock();
        let grid = t.grid();
        let offset = grid.display_offset() as i32;
        (0..p.size.rows)
            .map(|r| (0..p.size.cols).map(|c| grid[Line(r as i32 - offset)][Column(c)].c).collect::<String>().trim_end().to_string())
            .collect()
    }

    /// `<name>.png` and `<name>.txt` of the pane, painted off screen
    fn shot(&mut self, name: &str) -> Result<(), String> {
        let (win, pad, head) = (self.window_rect(), self.pad(), self.head());
        let (Some((id, r)), Some(out)) = (self.pane_rects().first().copied(), self.script.as_ref().map(|s| s.out.clone())) else { return Err("nothing to picture".into()) };
        let Some(p) = self.panes.get(&id) else { return Err("nothing to picture".into()) };
        let mut pixels = vec![self.palette.bg; win.w.max(0) as usize * win.h.max(0) as usize];
        let mut cv = Canvas { buf: &mut pixels, w: win.w.max(0) as usize, h: win.h.max(0) as usize };
        let title = p.real_title().unwrap_or(TITLE);
        draw::header(&mut cv, &mut self.fonts, r, pad, p.activity.status(Instant::now(), false), title, None, true, false, &self.palette);
        draw::pane(&mut cv, &mut self.fonts, p, Rect { y: r.y + head, h: r.h - head, ..r }, pad, true, self.settings.rtl, &self.palette);
        script::save_png(&out.join(format!("{name}.png")), &pixels, win.w as u32, win.h as u32)?;
        std::fs::write(out.join(format!("{name}.txt")), self.screen().join("\n")).map_err(|e| e.to_string())
    }

    fn click_cell(&mut self, column: usize, row: usize, el: &ActiveEventLoop) -> Result<(), String> {
        let Some((id, r)) = self.pane_rects().first().copied() else { return Err("nothing to click".into()) };
        let size = self.panes.get(&id).map(|p| p.size).ok_or("nothing to click")?;
        if column >= size.cols || row >= size.rows {
            return Err(format!("cell {column} {row} is outside the {} by {} screen", size.cols, size.rows));
        }
        let (cw, ch) = (self.fonts.cell_w as i32, self.fonts.cell_h as i32);
        let x = r.x + self.pad() + column as i32 * cw + cw / 4;
        let y = r.y + self.head() + self.pad() + row as i32 * ch + ch / 2;
        self.w.mouse = PhysicalPosition::new(x as f64, y as f64);
        self.click(true, el);
        self.click(false, el);
        Ok(())
    }

    fn script_fail(&mut self, why: &str, el: &ActiveEventLoop) {
        let _ = self.shot("failed");
        if let Some(s) = self.script.as_mut() {
            s.finish(Some(why));
        }
        el.exit();
    }

    /// One step of the script, when it is time for it
    fn run_script(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let Some(s) = self.script.as_mut() else { return };
        if s.code.is_some() || self.w.spaces.is_empty() {
            return;
        }
        if s.too_long(now) {
            return self.script_fail("the script took too long", el);
        }
        if now < s.not_before {
            return;
        }
        let Some(step) = s.steps.pop_front() else {
            s.finish(None);
            return el.exit();
        };
        let waited = now.duration_since(*s.since.get_or_insert(now));
        let (timeout, quiet) = (s.timeout, now.duration_since(s.last_output) >= Duration::from_millis(400));
        let done = match &step {
            script::Step::Timeout(t) => {
                s.timeout = *t;
                Ok(true)
            }
            script::Step::Wait(text) => match self.screen().iter().any(|row| row.contains(text.as_str())) {
                true => Ok(true),
                false if waited < timeout => Ok(false),
                false => Err(format!("'{text}' did not show within {} seconds", timeout.as_secs())),
            },
            script::Step::Type(text) => {
                if let Some(p) = self.focused_pane() {
                    p.send(text.clone().into_bytes());
                }
                Ok(true)
            }
            script::Step::Key(key) => {
                if let Some(p) = self.focused_pane() {
                    let app_cursor = p.term.lock().mode().contains(TermMode::APP_CURSOR);
                    let text = (*key == NamedKey::Enter).then_some("\r");
                    if let Some(bytes) = keys::bytes(&Key::Named(*key), text, ModifiersState::empty(), app_cursor) {
                        p.send(bytes);
                    }
                }
                Ok(true)
            }
            script::Step::Click(column, row) => self.click_cell(*column, *row, el).map(|_| true),
            script::Step::ClickText(text) => {
                let found = self.screen().iter().enumerate().find_map(|(row, line)| line.find(text.as_str()).map(|at| (line[..at].chars().count(), row)));
                match found {
                    Some((column, row)) => self.click_cell(column, row, el).map(|_| true),
                    None if waited < timeout => Ok(false),
                    None => Err(format!("'{text}' is not on the screen to click")),
                }
            }
            // a spinner never goes quiet, so two seconds is enough
            script::Step::Shot(name) if quiet || waited >= Duration::from_secs(2) => self.shot(name).map(|_| true),
            script::Step::Shot(_) => Ok(false),
        };
        match done {
            Ok(finished) => {
                let Some(s) = self.script.as_mut() else { return };
                if finished {
                    s.since = None;
                    s.not_before = now + Duration::from_millis(250);
                } else {
                    s.steps.push_front(step);
                }
            }
            Err(why) => self.script_fail(&why, el),
        }
    }

    fn draw(&mut self) {
        let Some(w) = self.w.window.clone() else { return };
        let px = w.inner_size();
        let (Some(bw), Some(bh)) = (NonZeroU32::new(px.width), NonZeroU32::new(px.height)) else { return };
        let now = Instant::now();
        self.w.last_draw = now;
        let mut full = self.w.dirty_all.replace(false) || self.w.panel || self.w.settings_open || (px.width, px.height) != self.w.surface_size;
        self.w.surface_size = (px.width, px.height);
        let dirty = std::mem::take(&mut self.w.dirty);
        let items = self.side_items(now);
        let notes = if self.w.panel { self.note_rows() } else { Vec::new() };
        let unread = self.notes.iter().filter(|n| !n.read).count();
        let (side, area, rects, pad, head) = (self.side_rect(), self.area(), self.pane_rects(), self.pad(), self.head());
        let focus = self.focus_id();
        let ring = (3.0 * self.scale()).round() as i32;
        let (done_rings, side_shown) = (self.settings.done_rings, self.settings.sidebar);
        let toggles: Vec<(&str, bool)> = settings::TOGGLES.iter().map(|(l, f)| (*l, *f(&mut self.settings.clone()))).collect();
        let Some(surface) = self.w.surface.as_mut() else { return };
        if surface.resize(bw, bh).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else { return };
        // a buffer that was never shown has no old pixels to keep
        full |= buf.age() == 0;
        let mut cv = Canvas { buf: &mut buf, w: bw.get() as usize, h: bh.get() as usize };
        if full {
            // the area shows through the gaps between panes as the dividers
            cv.rect(area, self.palette.border);
            if let Some(side) = side {
                draw::sidebar(&mut cv, &mut self.fonts, side, pad, &items, self.w.renaming.as_deref(), unread, self.stats.as_ref(), self.settings.stats, &self.palette);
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
            draw::header(&mut cv, &mut self.fonts, *r, pad, status, title, mem.as_deref(), is_focus, side_btn, &self.palette);
            draw::pane(&mut cv, &mut self.fonts, p, Rect { y: r.y + head, h: r.h - head, ..*r }, pad, self.w.focused && is_focus, self.settings.rtl, &self.palette);
            if let Some(c) = draw::ring_color(status, done_rings, &self.palette) {
                cv.frame(*r, ring, c);
            }
            damage.push(*r);
        }
        if self.w.panel {
            draw::panel(&mut cv, &mut self.fonts, area, pad, &notes, &self.palette);
        }
        if self.w.settings_open {
            draw::settings_panel(&mut cv, &mut self.fonts, area, pad, &toggles, self.settings.theme, &self.palette, self.color_note.as_deref());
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
        if self.w.window.is_some() {
            return;
        }
        let Some(win) = self.open_window(el, None) else { return el.exit() };
        self.w = win;
        self.fonts.set_size(FONT_PX * self.scale());
        self.new_workspace();
        if self.w.spaces.is_empty() {
            el.exit();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let looking = std::iter::once(&self.w).chain(&self.rest).find(|w| w.focused).and_then(|w| w.spaces.get(w.active)).map(|s| s.focus);
        let (mut changed, mut finished) = (false, false);
        for (id, p) in self.panes.iter_mut() {
            let was = p.activity.status(now, p.unread);
            if p.activity.tick(now, looking == Some(*id)) {
                changed = true;
                finished |= was != Status::Done && p.activity.status(now, p.unread) == Status::Done;
            }
        }
        if changed {
            self.redraw_all();
        }
        if finished && self.settings.done_rings {
            self.alert();
        }
        let mut visible = false;
        self.each_window(|app| visible |= app.visible());
        // RAM is only read while someone can see it
        if visible && now >= self.next_mem {
            self.read_mem();
            self.next_mem = now + MEM_EVERY;
        }
        // PC stats are only read while the section is open and someone can see it
        let stats_on = self.settings.stats && self.settings.sidebar && visible;
        if stats_on && now >= self.next_stats {
            self.read_stats();
            self.next_stats = now + STATS_EVERY;
        }
        let mut wake = visible.then_some(self.next_mem);
        if stats_on {
            wake = Some(wake.map_or(self.next_stats, |w| w.min(self.next_stats)));
        }
        self.each_window(|app| {
            if let Some(id) = app.w.selecting {
                let lines = app.drag_scroll_lines(id);
                if lines != 0 {
                    if now >= app.w.next_drag_scroll {
                        if let Some(p) = app.panes.get(&id) {
                            p.term.lock().scroll_display(Scroll::Delta(lines));
                        }
                        app.extend_selection(id, app.w.mouse);
                        app.w.next_drag_scroll = now + DRAG_SCROLL_EVERY;
                    }
                    wake = Some(wake.map_or(app.w.next_drag_scroll, |w| w.min(app.w.next_drag_scroll)));
                }
            }
            if app.w.draw_pending.get() {
                let at = app.w.last_draw + FRAME;
                if now >= at {
                    app.w.draw_pending.set(false);
                    if let Some(w) = &app.w.window {
                        w.request_redraw();
                    }
                } else {
                    wake = Some(wake.map_or(at, |w| w.min(at)));
                }
            }
        });
        for t in self.panes.values().filter_map(|p| p.activity.next_check()) {
            wake = Some(wake.map_or(t, |w| w.min(t)));
        }
        if self.script.is_some() {
            self.run_script(el);
            let soon = Instant::now() + Duration::from_millis(50);
            wake = Some(wake.map_or(soon, |w| w.min(soon)));
        }
        el.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn user_event(&mut self, el: &ActiveEventLoop, e: UserEvent) {
        match e {
            UserEvent::Open(r) => self.open_request(el, r),
            UserEvent::Osc(id, osc::Osc::Notify(text)) => {
                if self.use_window_of(id) {
                    self.notify(id, text);
                }
            }
            UserEvent::Osc(id, osc::Osc::Cwd(dir)) => {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.set_cwd(dir);
                    self.redraw_all();
                }
            }
            UserEvent::Term(id, e) => {
                if !self.use_window_of(id) {
                    return;
                }
                let Some(p) = self.panes.get_mut(&id) else { return };
                match e {
                    Event::Wakeup => {
                        if let Some(s) = self.script.as_mut() {
                            s.last_output = Instant::now();
                        }
                        if p.activity.output(Instant::now()) {
                            self.redraw();
                        }
                        // panes in hidden workspaces keep running but cost no drawing
                        if self.w.spaces.get(self.w.active).is_some_and(|w| w.root.contains(id)) {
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
                    // a program under a script never touches your clipboard
                    Event::ClipboardStore(..) | Event::ClipboardLoad(..) if self.script.is_some() => {}
                    Event::ClipboardStore(_, s) => platform::set_clipboard(&s),
                    Event::ClipboardLoad(_, f) => p.send(f(&platform::get_clipboard().unwrap_or_default()).into_bytes()),
                    Event::ColorRequest(i, f) => {
                        let c = draw::by_index(p.term.lock().colors(), i, &self.palette);
                        p.send(f(Rgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 }).into_bytes());
                    }
                    Event::TextAreaSizeRequest(f) => {
                        let ws = WindowSize { num_lines: p.size.rows as u16, num_cols: p.size.cols as u16, cell_width: self.fonts.cell_w as u16, cell_height: self.fonts.cell_h as u16 };
                        p.send(f(ws).into_bytes());
                    }
                    Event::PtyWrite(s) => p.send(s.into_bytes()),
                    Event::Exit | Event::ChildExit(_) => match self.script.as_mut() {
                        // closing is fine once every step ran
                        Some(s) if s.code.is_none() && s.steps.is_empty() => {
                            s.finish(None);
                            el.exit();
                        }
                        Some(s) if s.code.is_none() => self.script_fail("the program closed before the script ended", el),
                        Some(_) => {}
                        None => self.close_pane(id, el),
                    },
                    _ => {}
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if !self.use_window(id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => self.close_window(el),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(_) => self.fit(),
            WindowEvent::Occluded(o) => {
                self.w.occluded = o;
                self.redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => self.set_zoom(self.zoom),
            WindowEvent::Focused(f) => {
                self.w.focused = f;
                if !f {
                    // mouse-up outside the window never arrives, so stop any active drag auto-scroll
                    self.w.selecting = None;
                    self.w.drag = None;
                }
                // coming back to the window counts as seeing the pane you left focused
                if let Some(id) = self.focus_id().filter(|_| f) {
                    self.focus_pane(id);
                }
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.w.mods = m.state(),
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
                self.w.mouse = position;
                if let Some(id) = self.w.selecting {
                    self.extend_selection(id, position);
                }
                if let Some(id) = self.w.app_click {
                    self.report_motion(id);
                }
                if let (Some((_, from)), Some(w)) = (self.w.drag, &self.w.window)
                    && self.dragged(from)
                {
                    w.set_cursor(CursorIcon::Grabbing);
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => self.click(state == ElementState::Pressed, el),
            // right click copies a selection, or pastes when nothing is selected, like the Windows console
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                if let Some((id, _)) = self.pane_at(self.w.mouse) {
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

fn grid_point(r: Rect, head: i32, pad: f64, cell_w: usize, cell_h: usize, size: Size, offset: i32, px: f64, py: f64) -> (Point, Side) {
    let x = ((px - r.x as f64 - pad) / cell_w as f64).max(0.0);
    let col = (x as usize).min(size.cols - 1);
    let side = if x >= size.cols as f64 { Side::Right } else if x.fract() < 0.5 { Side::Left } else { Side::Right };
    let row = (((py - r.y as f64 - head as f64 - pad) / cell_h as f64).max(0.0) as usize).min(size.rows - 1);
    (Point::new(Line(row as i32 - offset), Column(col)), side)
}

fn edge_scroll_lines(r: Rect, head: i32, pad: f64, cell_h: usize, rows: usize, py: f64) -> i32 {
    let ch = cell_h.max(1) as f64;
    let top = r.y as f64 + head as f64 + pad;
    let bottom = top + (rows as f64) * ch;
    if py < top {
        ((top - py) / ch).ceil().clamp(1.0, 5.0) as i32
    } else if py >= bottom {
        -(((py - bottom) / ch + 1.0).floor().clamp(1.0, 5.0) as i32)
    } else {
        0
    }
}

fn apply_selection_click(existing: &mut Option<Selection>, pt: Point, side: Side, extend: bool) {
    if extend {
        if let Some(s) = existing.as_mut() {
            s.update(pt, side);
            return;
        }
    }
    *existing = Some(Selection::new(SelectionType::Simple, pt, side));
}

struct CopyLine {
    text: String,
    chars: usize,
    indent: usize,
    had_trailing_pad: bool,
}

/// Collapse runs of 4+ spaces inside a line while leaving leading code indentation intact.
fn collapse_padding_gaps(line: &str) -> String {
    let indent_bytes = line.len() - line.trim_start_matches([' ', '\t']).len();
    let (indent, rest) = line.split_at(indent_bytes);
    if !rest.contains("    ") {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    out.push_str(indent);
    let mut spaces = 0usize;
    for ch in rest.chars() {
        if ch == ' ' {
            spaces += 1;
        } else {
            if spaces > 0 {
                out.push_str(if spaces >= 4 { " " } else { &"   "[..spaces] });
                spaces = 0;
            }
            out.push(ch);
        }
    }
    out
}

fn is_separator_or_border(trimmed: &str) -> bool {
    let mut count = 0usize;
    let mut all_border = true;
    for c in trimmed.chars() {
        count += 1;
        if !matches!(c, '-' | '=' | '_' | '*' | '~' | '+' | '─' | '━' | '═' | '│' | '┌' | '┐' | '└' | '┘' | '├' | '┤' | '┬' | '┴' | '┼' | '╭' | '╮' | '╰' | '╯') {
            all_border = false;
            break;
        }
    }
    (count >= 3 && all_border) || trimmed.starts_with(['│', '┌', '├', '└', '╭', '╰'])
}

fn starts_new_block(trimmed: &str) -> bool {
    if is_separator_or_border(trimmed) {
        return true;
    }
    if ["PS ", ">>> ", "... ", "$ ", "% ", "> ", "- ", "* ", "+ ", "• ", "```", "~~~"]
        .iter()
        .any(|p| trimmed.starts_with(p))
    {
        return true;
    }
    if trimmed.starts_with('#') && trimmed.trim_start_matches('#').starts_with(' ') {
        return true;
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && [". ", ") ", "- "].iter().any(|p| trimmed[digits..].starts_with(p))
}

fn looks_like_code_line(trimmed: &str) -> bool {
    trimmed.ends_with([';', '{', '}', ':', ')', ']', '"', '\''])
        || [" = ", " := ", " == ", " != ", " <= ", " >= ", " => ", " -> "]
            .iter()
            .any(|op| trimmed.contains(op))
        || ["fn ", "let ", "const ", "pub ", "struct ", "enum ", "impl ", "use ", "mod ", "def ", "class ", "import ", "from ", "return ", "if ", "elif ", "else", "for ", "while ", "match ", "switch ", "case "]
            .iter()
            .any(|kw| trimmed.starts_with(kw))
}

fn wrap_join_sep(prev: &CopyLine, next: &CopyLine, cols: usize) -> Option<char> {
    let pt = prev.text.trim_start_matches([' ', '\t']);
    let nt = next.text.trim_start_matches([' ', '\t']);
    if pt.is_empty() || nt.is_empty() || is_separator_or_border(pt) || starts_new_block(nt) || pt.ends_with([';', '{', '}']) {
        return None;
    }

    let first_word_chars = nt.split_whitespace().next().map_or(0, |w| w.chars().count());
    let exact_col_wrap = cols > 0 && prev.chars >= cols;
    let word_col_wrap = cols > 0 && prev.chars >= cols / 2 && prev.chars + 1 + first_word_chars > cols;

    // Different indentation usually means a new code block, unless a line wrapped to col 0 or a hanging indent.
    let indent_ok = next.indent == prev.indent
        || ((exact_col_wrap || word_col_wrap || prev.had_trailing_pad)
            && (next.indent == 0 || next.indent == prev.indent + 2 || next.indent == prev.indent + 4));
    if !indent_ok {
        return None;
    }

    if exact_col_wrap {
        return Some(if next.indent > 0 { ' ' } else { '\0' });
    }
    if word_col_wrap {
        return Some(' ');
    }

    let tui_wrap = !looks_like_code_line(pt)
        && !pt.ends_with(['.', '!', '?', ':', ')', ']', '"', '\''])
        && ((prev.had_trailing_pad && prev.chars >= 30)
            || (prev.chars >= 45 && nt.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '-')));
    tui_wrap.then_some(' ')
}

/// Strip screen padding and broken line wraps from copied text while preserving code indentation.
fn clean_copy(text: &str, cols: usize) -> String {
    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<CopyLine> = norm
        .split('\n')
        .map(|raw| {
            let raw_chars = raw.chars().count();
            let trimmed_end = raw.trim_end_matches([' ', '\t']);
            let cleaned = collapse_padding_gaps(trimmed_end);
            let chars = cleaned.chars().count();
            let indent = cleaned.len() - cleaned.trim_start_matches([' ', '\t']).len();
            let had_trailing_pad = raw_chars.saturating_sub(trimmed_end.chars().count()) >= 4
                || (cols > 0 && raw_chars >= cols && chars < cols);
            CopyLine { text: cleaned, chars, indent, had_trailing_pad }
        })
        .collect();

    let start = lines.iter().position(|l| !l.text.is_empty()).unwrap_or(lines.len());
    let end = lines.iter().rposition(|l| !l.text.is_empty()).map_or(start, |i| i + 1);
    let lines = &lines[start..end];
    if lines.is_empty() {
        return String::new();
    }

    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut last_seg: Option<&CopyLine> = None;

    for line in lines {
        if let Some(prev) = last_seg {
            if let Some(join_with) = wrap_join_sep(prev, line, cols) {
                if let Some(target) = out.last_mut() {
                    if join_with == ' ' {
                        target.push(' ');
                    }
                    target.push_str(line.text.trim_start_matches([' ', '\t']));
                    last_seg = Some(line);
                    continue;
                }
            }
        }
        out.push(line.text.clone());
        last_seg = Some(line);
    }

    out.join("\n")
}

/// Trim stray leading and trailing blank lines on paste while keeping inner lines and indentation.
fn clean_paste(text: &str) -> String {
    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = norm.split('\n').collect();
    let start = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(lines.len());
    let end = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(start, |i| i + 1);
    lines[start..end].join("\n")
}

#[cfg(test)]
mod click_tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::index::{Column, Line, Point, Side};
    use alacritty_terminal::selection::{Selection, SelectionType};
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::Processor;

    use crate::layout::Rect;
    use crate::pane::Size;

    #[test]
    fn a_click_is_sent_as_sgr() {
        assert_eq!(super::sgr_click(0, 0, true), b"\x1b[<0;1;1M");
        assert_eq!(super::sgr_click(4, 2, false), b"\x1b[<0;5;3m");
    }

    #[test]
    fn copy_strips_padding_and_rejoins_wraps_keeping_code_indent() {
        // Trailing spaces, outer blank lines, and internal screen-padding gaps
        let raw = "\r\n  \r\necho hello          world   \t\r\n   \r\n";
        assert_eq!(super::clean_copy(raw, 80), "echo hello world");

        // Broken wrap at word boundary near terminal width
        let wrapped_cmd = "cargo test --manifest-path D:\\AZ\\Azaro\\Apps\\Azaro\\Terminal\\Cargo.toml\n--release   ";
        assert_eq!(
            super::clean_copy(wrapped_cmd, 80),
            "cargo test --manifest-path D:\\AZ\\Azaro\\Apps\\Azaro\\Terminal\\Cargo.toml --release"
        );

        // Exact-column mid-token wrap at terminal width
        let exact = "https://example.com/some/very/long/path/that/reaches/exact/columns/at/end\nly/here";
        let exact_cols = exact.lines().next().unwrap().chars().count();
        assert_eq!(
            super::clean_copy(exact, exact_cols),
            "https://example.com/some/very/long/path/that/reaches/exact/columns/at/endly/here"
        );

        // TUI padded prose wrap narrower than terminal width
        let tui = "  This is a wrapped explanation from a terminal app that\n  continues cleanly on the next line.";
        assert_eq!(
            super::clean_copy(tui, 120),
            "  This is a wrapped explanation from a terminal app that continues cleanly on the next line."
        );

        // Normal indented code stays intact
        let code = "fn demo() {   \n    let x = 1;  \n    let y = 2;\n\n    return;\n}";
        assert_eq!(
            super::clean_copy(code, 80),
            "fn demo() {\n    let x = 1;\n    let y = 2;\n\n    return;\n}"
        );
    }

    #[test]
    fn paste_trims_outer_blank_lines_and_keeps_inner_structure() {
        let raw = "\r\n   \r\n  let x = 1;\r\n\r\n    let y = 2;\r\n  \r\n";
        assert_eq!(super::clean_paste(raw), "  let x = 1;\n\n    let y = 2;");
        assert_eq!(super::clean_paste("   \n\t\n "), "");
        assert_eq!(super::clean_paste("echo hi\r\n"), "echo hi");
    }

    #[test]
    fn edge_scroll_and_shift_click_extend_across_scrollback() {
        let r = Rect { x: 0, y: 0, w: 400, h: 200 };
        assert_eq!(super::edge_scroll_lines(r, 24, 6.0, 20, 8, 50.0), 0);
        assert!(super::edge_scroll_lines(r, 24, 6.0, 20, 8, 10.0) > 0);
        assert!(super::edge_scroll_lines(r, 24, 6.0, 20, 8, 195.0) < 0);

        let size = Size { cols: 40, rows: 4 };
        let mut term = Term::new(Config { scrolling_history: 100, ..Default::default() }, &size, VoidListener);
        let mut parser: Processor = Processor::new();
        for i in 1..=10 {
            parser.advance(&mut term, format!("line-{i}\r\n").as_bytes());
        }

        // Scroll up into history, start selection, then scroll down and Shift-click to extend
        term.scroll_display(alacritty_terminal::grid::Scroll::Delta(6));
        let (pt1, side1) = super::grid_point(r, 24, 6.0, 10, 20, size, term.grid().display_offset() as i32, 8.0, 32.0);
        super::apply_selection_click(&mut term.selection, pt1, side1, false);

        term.scroll_display(alacritty_terminal::grid::Scroll::Delta(-4));
        let (pt2, side2) = super::grid_point(r, 24, 6.0, 10, 20, size, term.grid().display_offset() as i32, 120.0, 92.0);
        super::apply_selection_click(&mut term.selection, pt2, side2, true);

        let selected = term.selection_to_string().unwrap_or_default();
        assert!(selected.contains("line-2"), "expected earlier scrollback line in selection: {selected:?}");
        assert!(selected.contains("line-8"), "expected scrolled-to line in selection: {selected:?}");

        // Plain click without Shift replaces the selection
        let p_single = Point::new(Line(0), Column(0));
        term.selection = Some(Selection::new(SelectionType::Simple, p_single, Side::Left));
        super::apply_selection_click(&mut term.selection, Point::new(Line(0), Column(3)), Side::Right, false);
        assert!(term.selection.as_ref().is_some_and(|s| s.is_empty()));
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    fn space(id: usize) -> Workspace {
        Workspace { name: None, root: Node::Leaf(id), focus: id }
    }

    #[test]
    fn a_workspace_moves_between_windows() {
        let (mut a, mut b) = (Win::new(), Win::new());
        for id in 1..=3 {
            a.give_space(space(id));
        }
        a.active = 2;
        b.give_space(space(4));
        b.give_space(a.take_space(0).unwrap());
        assert!(b.contains(1) && !a.contains(1));
        // the same workspace stays on screen on both sides of the move
        assert_eq!((a.spaces[a.active].focus, b.spaces[b.active].focus), (3, 1));
        assert!(a.take_space(9).is_none());
    }
}
