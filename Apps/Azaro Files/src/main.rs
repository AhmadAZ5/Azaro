// No console window behind the explorer in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod draw;
mod font;
mod fs;
mod platform;

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use draw::{Canvas, HitMap, MenuAction, TopBtn, ViewState, row_height};
use fs::{Entry, SortKey, TreeNode, expand_tree_to, filter_entries, read_dir, sort_entries, toggle_tree_at};
use platform::{LaunchTarget, Pin, default_start_dir, drives_and_pins, focus_hwnd, open_file, open_in_terminal, parse_args, private_bytes, send_to_existing, start_instance_listener, trim_memory};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

const FONT_PX: f32 = 14.0;
const TITLE: &str = "Azaro Files";
const IDLE_TRIM: Duration = Duration::from_secs(10);
const RAM_EVERY: Duration = Duration::from_secs(3);

#[derive(Debug)]
enum AppEvent {
    Launch(LaunchTarget),
}

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fonts: font::Fonts,
    cwd: PathBuf,
    entries: Vec<Entry>,
    visible: Vec<usize>,
    selected: Option<usize>,
    hover_row: Option<usize>,
    scroll_y: i32,
    side_scroll: i32,
    back: Vec<PathBuf>,
    fwd: Vec<PathBuf>,
    sort_key: SortKey,
    sort_asc: bool,
    show_hidden: bool,
    drives: Vec<Pin>,
    pins: Vec<Pin>,
    tree: Vec<TreeNode>,
    editing_path: Option<String>,
    filter: String,
    filter_focused: bool,
    error: Option<String>,
    status_msg: Option<(String, Instant)>,
    ram_bytes: Option<u64>,
    next_ram: Instant,
    last_activity: Instant,
    trimmed: bool,
    dirty: bool,
    mods: ModifiersState,
    mouse: PhysicalPosition<f64>,
    last_click: Option<(Instant, usize)>,
    dragging_scroll: Option<(i32, i32)>,
    menu: Option<(i32, i32, usize)>,
    hits: HitMap,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let initial = parse_args(&args);

    // Reuse an already running Azaro Files window when invoked from Azaro Terminal or Explorer.
    if send_to_existing(&initial) {
        return;
    }

    let Some(fonts) = font::Fonts::load(FONT_PX) else {
        eprintln!("No UI font found (Segoe UI or DejaVu Sans)");
        return;
    };
    let el = match EventLoop::<AppEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => return eprintln!("Cannot start event loop: {e}"),
    };
    let proxy = el.create_proxy();
    start_instance_listener(move |target| {
        let _ = proxy.send_event(AppEvent::Launch(target));
    });

    let (drives, pins) = drives_and_pins();
    let tree = drives
        .iter()
        .map(|d| TreeNode::new(d.label.clone(), d.path.clone(), 0))
        .collect();

    let mut app = App {
        window: None,
        surface: None,
        fonts,
        cwd: default_start_dir(),
        entries: Vec::new(),
        visible: Vec::new(),
        selected: None,
        hover_row: None,
        scroll_y: 0,
        side_scroll: 0,
        back: Vec::new(),
        fwd: Vec::new(),
        sort_key: SortKey::Name,
        sort_asc: true,
        show_hidden: false,
        drives,
        pins,
        tree,
        editing_path: None,
        filter: String::new(),
        filter_focused: false,
        error: None,
        status_msg: None,
        ram_bytes: private_bytes(),
        next_ram: Instant::now() + RAM_EVERY,
        last_activity: Instant::now(),
        trimmed: false,
        dirty: true,
        mods: ModifiersState::empty(),
        mouse: PhysicalPosition::new(0.0, 0.0),
        last_click: None,
        dragging_scroll: None,
        menu: None,
        hits: HitMap::default(),
    };
    app.apply_target(initial, false);
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("{e}");
    }
}

impl App {
    fn scale(&self) -> f32 {
        self.window.as_ref().map_or(1.0, |w| w.scale_factor() as f32)
    }

    fn size(&self) -> (i32, i32) {
        self.window.as_ref().map_or((0, 0), |w| (w.inner_size().width as i32, w.inner_size().height as i32))
    }

    fn touch(&mut self) {
        self.last_activity = Instant::now();
        self.trimmed = false;
        self.dirty = true;
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status_msg = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
        self.touch();
    }

    fn apply_target(&mut self, target: LaunchTarget, record_history: bool) {
        match target {
            LaunchTarget::Folder(dir) => {
                if dir.is_dir() {
                    self.navigate(dir, record_history, None);
                } else {
                    self.set_status(format!("Folder not found: {}", dir.display()));
                }
            }
            LaunchTarget::Select(file) => {
                if let Some(parent) = file.parent().filter(|p| p.is_dir()) {
                    self.navigate(parent.to_path_buf(), record_history, Some(&file));
                } else if file.is_dir() {
                    self.navigate(file, record_history, None);
                } else {
                    self.set_status(format!("Path not found: {}", file.display()));
                }
            }
            LaunchTarget::Focus => {
                if self.entries.is_empty() && self.error.is_none() {
                    let start = self.cwd.clone();
                    self.navigate(start, false, None);
                }
            }
        }
    }

    fn update_title(&self) {
        if let Some(w) = &self.window {
            let name = self.cwd.file_name().and_then(|s| s.to_str()).filter(|s| !s.is_empty());
            let title = match name {
                Some(n) => format!("{n} - {TITLE}"),
                None => format!("{} - {TITLE}", self.cwd.display()),
            };
            w.set_title(&title);
        }
    }

    fn navigate(&mut self, dir: PathBuf, record_history: bool, select_path: Option<&Path>) {
        if record_history && dir != self.cwd {
            self.back.push(self.cwd.clone());
            self.fwd.clear();
        }
        self.cwd = dir;
        self.filter.clear();
        self.filter_focused = false;
        self.editing_path = None;
        self.menu = None;
        self.scroll_y = 0;
        expand_tree_to(&mut self.tree, &self.cwd, self.show_hidden);
        self.reload(select_path);
        self.update_title();
    }

    fn reload(&mut self, select_path: Option<&Path>) {
        match read_dir(&self.cwd, self.show_hidden) {
            Ok(mut list) => {
                sort_entries(&mut list, self.sort_key, self.sort_asc);
                self.entries = list;
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e);
            }
        }
        self.apply_filter(select_path);
        self.touch();
    }

    fn apply_filter(&mut self, select_path: Option<&Path>) {
        self.visible = filter_entries(&self.entries, &self.filter);
        self.selected = if let Some(target) = select_path {
            self.visible.iter().position(|&ei| self.entries[ei].path == target)
        } else if self.visible.is_empty() {
            None
        } else {
            Some(0)
        };
        self.ensure_selected_visible();
        self.touch();
    }

    fn max_scroll(&self) -> i32 {
        let rh = row_height(&self.fonts, self.scale());
        let total = self.visible.len() as i32 * rh;
        let view_h = if self.hits.list_rect.h > 0 {
            self.hits.list_rect.h
        } else {
            (self.size().1 - 90).max(rh)
        };
        (total - view_h).max(0)
    }

    fn ensure_selected_visible(&mut self) {
        let Some(sel) = self.selected else { return };
        let rh = row_height(&self.fonts, self.scale());
        let view_h = if self.hits.list_rect.h > 0 {
            self.hits.list_rect.h
        } else {
            (self.size().1 - 90).max(rh)
        };
        let top = sel as i32 * rh;
        let bot = top + rh;
        if top < self.scroll_y {
            self.scroll_y = top;
        } else if bot > self.scroll_y + view_h {
            self.scroll_y = (bot - view_h).max(0);
        }
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll());
    }

    fn selected_entry(&self) -> Option<&Entry> {
        let vi = self.selected?;
        self.entries.get(*self.visible.get(vi)?)
    }

    fn open_selected(&mut self) {
        let Some(e) = self.selected_entry().cloned() else { return };
        if e.is_dir {
            self.navigate(e.path, true, None);
        } else {
            match open_file(&e.path) {
                Ok(msg) => self.set_status(msg),
                Err(err) => self.set_status(err),
            }
        }
    }

    fn go_up(&mut self) {
        if let Some(parent) = self.cwd.parent().map(|p| p.to_path_buf()) {
            let prev = self.cwd.clone();
            self.navigate(parent, true, Some(&prev));
        }
    }

    fn go_back(&mut self) {
        if let Some(prev) = self.back.pop() {
            self.fwd.push(self.cwd.clone());
            self.navigate(prev, false, None);
        }
    }

    fn go_fwd(&mut self) {
        if let Some(next) = self.fwd.pop() {
            self.back.push(self.cwd.clone());
            self.navigate(next, false, None);
        }
    }

    fn copy_selected_path(&mut self) {
        let path = self.selected_entry().map(|e| e.path.as_path()).unwrap_or(self.cwd.as_path());
        if platform::copy_text(&path.to_string_lossy()) {
            self.set_status("Copied path to clipboard");
        }
    }

    fn focus_window(&self) {
        let Some(w) = &self.window else { return };
        w.focus_window();
        #[cfg(windows)]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = w.window_handle() {
                if let RawWindowHandle::Win32(win) = h.as_raw() {
                    focus_hwnd(win.hwnd.get());
                }
            }
        }
    }

    fn draw_frame(&mut self) {
        let (w, h) = self.size();
        if w <= 0 || h <= 0 {
            return;
        }
        let scale = self.scale();
        if let Some(surf) = &mut self.surface {
            let _ = surf.resize(NonZeroU32::new(w as u32).unwrap(), NonZeroU32::new(h as u32).unwrap());
            if let Ok(mut buf) = surf.buffer_mut() {
                let st = ViewState {
                    w,
                    h,
                    scale,
                    cwd: &self.cwd,
                    entries: &self.entries,
                    visible: &self.visible,
                    selected: self.selected,
                    hover_row: self.hover_row,
                    scroll_y: self.scroll_y,
                    side_scroll: self.side_scroll,
                    can_back: !self.back.is_empty(),
                    can_fwd: !self.fwd.is_empty(),
                    can_up: self.cwd.parent().is_some(),
                    show_hidden: self.show_hidden,
                    sort_key: self.sort_key,
                    sort_asc: self.sort_asc,
                    editing_path: self.editing_path.as_deref(),
                    filter: &self.filter,
                    filter_focused: self.filter_focused,
                    drives: &self.drives,
                    pins: &self.pins,
                    tree: &self.tree,
                    error: self.error.as_deref(),
                    status_msg: self.status_msg.as_ref().map(|(s, _)| s.as_str()),
                    ram_bytes: self.ram_bytes,
                    mouse: (self.mouse.x as i32, self.mouse.y as i32),
                    menu: self.menu,
                };
                let mut cv = Canvas { buf: &mut buf, w: w as usize, h: h as usize };
                self.hits = draw::render(&mut cv, &mut self.fonts, &st);
                let _ = buf.present();
            }
        }
        self.dirty = false;
    }

    fn handle_click(&mut self, button: MouseButton, mx: i32, my: i32) {
        if button == MouseButton::Back {
            self.go_back();
            return;
        }
        if button == MouseButton::Forward {
            self.go_fwd();
            return;
        }

        // Context menu clicks take priority when open.
        if let Some((_ox, _oy, vi)) = self.menu {
            if button == MouseButton::Left {
                let clicked = self.hits.menu_items.iter().find(|(r, _)| r.contains(mx, my)).map(|(_, a)| *a);
                self.menu = None;
                self.dirty = true;
                if let Some(act) = clicked {
                    self.selected = Some(vi);
                    match act {
                        MenuAction::Open => self.open_selected(),
                        MenuAction::OpenTerminal => {
                            let dir = self.selected_entry().map(|e| if e.is_dir { e.path.clone() } else { self.cwd.clone() }).unwrap_or_else(|| self.cwd.clone());
                            if let Err(e) = open_in_terminal(&dir) {
                                self.set_status(e);
                            }
                        }
                        MenuAction::CopyPath => self.copy_selected_path(),
                    }
                }
                return;
            }
            self.menu = None;
        }

        if button == MouseButton::Right {
            if let Some((_, vi)) = self.hits.rows.iter().find(|(r, _)| r.contains(mx, my)) {
                self.selected = Some(*vi);
                self.menu = Some((mx, my, *vi));
                self.touch();
            }
            return;
        }

        if button != MouseButton::Left {
            return;
        }

        // Top buttons
        if let Some((_, kind)) = self.hits.top_btns.iter().find(|(r, _)| r.contains(mx, my)) {
            match *kind {
                TopBtn::Back => self.go_back(),
                TopBtn::Forward => self.go_fwd(),
                TopBtn::Up => self.go_up(),
                TopBtn::Refresh => self.reload(None),
                TopBtn::Hidden => {
                    self.show_hidden = !self.show_hidden;
                    self.reload(None);
                }
                TopBtn::Terminal => {
                    if let Err(e) = open_in_terminal(&self.cwd) {
                        self.set_status(e);
                    }
                }
            }
            return;
        }

        // Breadcrumbs or path edit
        if self.editing_path.is_none() {
            if let Some((_, path)) = self.hits.crumbs.iter().find(|(r, _)| r.contains(mx, my)) {
                self.navigate(path.clone(), true, None);
                return;
            }
        }
        if self.hits.path_bar.contains(mx, my) {
            self.editing_path = Some(self.cwd.to_string_lossy().into_owned());
            self.filter_focused = false;
            self.touch();
            return;
        } else if self.editing_path.is_some() {
            self.editing_path = None;
        }

        // Filter box
        if self.hits.filter_box.contains(mx, my) {
            self.filter_focused = true;
            self.touch();
            return;
        } else {
            self.filter_focused = false;
        }

        // Sidebar pins / drives / tree
        if let Some((_, path)) = self.hits.pin_hits.iter().find(|(r, _)| r.contains(mx, my)) {
            self.navigate(path.clone(), true, None);
            return;
        }
        if let Some((_, chev, path)) = self.hits.tree_rows.iter().find(|(r, _, _)| r.contains(mx, my)).cloned() {
            if chev.contains(mx, my) {
                toggle_tree_at(&mut self.tree, &path, self.show_hidden);
                self.touch();
            } else {
                self.navigate(path, true, None);
            }
            return;
        }

        // Column headers
        if let Some((_, key)) = self.hits.col_headers.iter().find(|(r, _)| r.contains(mx, my)) {
            if self.sort_key == *key {
                self.sort_asc = !self.sort_asc;
            } else {
                self.sort_key = *key;
                self.sort_asc = true;
            }
            let sel_path = self.selected_entry().map(|e| e.path.clone());
            sort_entries(&mut self.entries, self.sort_key, self.sort_asc);
            self.apply_filter(sel_path.as_deref());
            return;
        }

        // Scrollbar thumb drag
        if self.hits.scroll_thumb.contains(mx, my) {
            self.dragging_scroll = Some((my, self.scroll_y));
            return;
        }

        // List rows (single click selects, double click opens)
        if let Some((_, vi)) = self.hits.rows.iter().find(|(r, _)| r.contains(mx, my)).copied() {
            let now = Instant::now();
            let dbl = self.last_click.is_some_and(|(t, prev)| prev == vi && now.duration_since(t) < Duration::from_millis(450));
            self.selected = Some(vi);
            self.last_click = if dbl { None } else { Some((now, vi)) };
            self.touch();
            if dbl {
                self.open_selected();
            }
        }
    }

    fn handle_key(&mut self, event: &winit::event::KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }
        let ctrl = self.mods.control_key();
        let shift = self.mods.shift_key();
        let alt = self.mods.alt_key();

        // Active path text input mode
        if let Some(buf) = &mut self.editing_path {
            match &event.logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.editing_path = None;
                    self.touch();
                }
                Key::Named(NamedKey::Enter) => {
                    let target = PathBuf::from(buf.trim().trim_matches('"'));
                    self.editing_path = None;
                    self.apply_target(LaunchTarget::Folder(target), true);
                }
                Key::Named(NamedKey::Backspace) => {
                    buf.pop();
                    self.touch();
                }
                _ => {
                    if let Some(txt) = &event.text {
                        if !ctrl && !alt && txt.chars().all(|c| !c.is_control()) {
                            buf.push_str(txt.as_str());
                            self.touch();
                        }
                    }
                }
            }
            return;
        }

        // Global shortcuts
        if ctrl && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("l")) {
            self.editing_path = Some(self.cwd.to_string_lossy().into_owned());
            self.filter_focused = false;
            self.touch();
            return;
        }
        if ctrl && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("f")) {
            self.filter_focused = true;
            self.touch();
            return;
        }
        if ctrl && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("h")) {
            self.show_hidden = !self.show_hidden;
            self.reload(None);
            return;
        }
        if ctrl && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("r"))
            || matches!(&event.logical_key, Key::Named(NamedKey::F5))
        {
            self.reload(None);
            return;
        }
        if ctrl && shift && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("c")) {
            self.copy_selected_path();
            return;
        }
        if alt && matches!(&event.logical_key, Key::Named(NamedKey::ArrowLeft)) {
            self.go_back();
            return;
        }
        if alt && matches!(&event.logical_key, Key::Named(NamedKey::ArrowRight)) {
            self.go_fwd();
            return;
        }
        if alt && matches!(&event.logical_key, Key::Named(NamedKey::ArrowUp)) {
            self.go_up();
            return;
        }

        // Filter typing (when filter is focused, or user types printable text directly)
        if self.filter_focused {
            match &event.logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.filter.clear();
                    self.filter_focused = false;
                    self.apply_filter(None);
                    return;
                }
                Key::Named(NamedKey::Backspace) => {
                    self.filter.pop();
                    self.apply_filter(None);
                    return;
                }
                Key::Named(NamedKey::Enter) => {
                    self.filter_focused = false;
                    self.open_selected();
                    return;
                }
                _ => {
                    if let Some(txt) = &event.text {
                        if !ctrl && !alt && txt.chars().all(|c| !c.is_control()) {
                            self.filter.push_str(txt.as_str());
                            self.apply_filter(None);
                            return;
                        }
                    }
                }
            }
        }

        // List navigation
        let n = self.visible.len();
        match &event.logical_key {
            Key::Named(NamedKey::ArrowDown) if n > 0 => {
                self.selected = Some(self.selected.map_or(0, |i| (i + 1).min(n - 1)));
                self.ensure_selected_visible();
                self.touch();
            }
            Key::Named(NamedKey::ArrowUp) if n > 0 => {
                self.selected = Some(self.selected.map_or(0, |i| i.saturating_sub(1)));
                self.ensure_selected_visible();
                self.touch();
            }
            Key::Named(NamedKey::PageDown) if n > 0 => {
                let page = (self.hits.list_rect.h / row_height(&self.fonts, self.scale())).max(1) as usize;
                self.selected = Some(self.selected.map_or(0, |i| (i + page).min(n - 1)));
                self.ensure_selected_visible();
                self.touch();
            }
            Key::Named(NamedKey::PageUp) if n > 0 => {
                let page = (self.hits.list_rect.h / row_height(&self.fonts, self.scale())).max(1) as usize;
                self.selected = Some(self.selected.map_or(0, |i| i.saturating_sub(page)));
                self.ensure_selected_visible();
                self.touch();
            }
            Key::Named(NamedKey::Home) if n > 0 => {
                self.selected = Some(0);
                self.ensure_selected_visible();
                self.touch();
            }
            Key::Named(NamedKey::End) if n > 0 => {
                self.selected = Some(n - 1);
                self.ensure_selected_visible();
                self.touch();
            }
            Key::Named(NamedKey::Enter) => self.open_selected(),
            Key::Named(NamedKey::Backspace) => self.go_up(),
            Key::Named(NamedKey::Escape) => {
                if self.menu.is_some() {
                    self.menu = None;
                    self.touch();
                } else if !self.filter.is_empty() {
                    self.filter.clear();
                    self.apply_filter(None);
                }
            }
            _ => {
                // Quick type-to-filter when typing directly in the folder view
                if !ctrl && !alt {
                    if let Some(txt) = &event.text {
                        if txt.chars().any(|c| !c.is_control() && c != ' ') {
                            self.filter_focused = true;
                            self.filter.push_str(txt.as_str());
                            self.apply_filter(None);
                        }
                    }
                }
            }
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(TITLE)
            .with_inner_size(LogicalSize::new(980.0, 640.0));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Icon 1 is brand/logo/apps/files/azaro-files.ico, put into the exe by build.rs
            attrs.with_window_icon(Icon::from_resource(1, None).ok()).with_taskbar_icon(Icon::from_resource(1, None).ok())
        };
        let Ok(win) = el.create_window(attrs) else {
            return el.exit();
        };
        let win = Rc::new(win);
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        let surf = softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface");
        self.fonts.set_size(FONT_PX * win.scale_factor() as f32);
        self.window = Some(win);
        self.surface = Some(surf);
        let cur = self.cwd.clone();
        if self.entries.is_empty() && self.error.is_none() {
            self.navigate(cur, false, None);
        } else {
            self.ensure_selected_visible();
            self.update_title();
        }
        self.dirty = true;
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Launch(target) => {
                self.apply_target(target, true);
                self.focus_window();
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => {
                self.scroll_y = self.scroll_y.clamp(0, self.max_scroll());
                self.dirty = true;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.fonts.set_size(FONT_PX * scale_factor as f32);
                self.dirty = true;
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = position;
                let (mx, my) = (position.x as i32, position.y as i32);
                if let Some((start_y, start_scroll)) = self.dragging_scroll {
                    let track_h = (self.hits.scroll_track.h - self.hits.scroll_thumb.h).max(1);
                    let delta = ((my - start_y) as i64 * self.max_scroll() as i64 / track_h as i64) as i32;
                    self.scroll_y = (start_scroll + delta).clamp(0, self.max_scroll());
                    self.dirty = true;
                } else {
                    let next_hover = self.hits.rows.iter().find(|(r, _)| r.contains(mx, my)).map(|(_, i)| *i);
                    if next_hover != self.hover_row {
                        self.hover_row = next_hover;
                        self.dirty = true;
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Released {
                    self.dragging_scroll = None;
                } else {
                    self.handle_click(button, self.mouse.x as i32, self.mouse.y as i32);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -(y * 42.0) as i32,
                    MouseScrollDelta::PixelDelta(p) => -p.y as i32,
                };
                let (mx, my) = (self.mouse.x as i32, self.mouse.y as i32);
                if self.hits.sidebar_rect.contains(mx, my) {
                    self.side_scroll = (self.side_scroll + lines).max(0);
                } else {
                    self.scroll_y = (self.scroll_y + lines).clamp(0, self.max_scroll());
                }
                self.touch();
            }
            WindowEvent::KeyboardInput { event, .. } => self.handle_key(&event),
            WindowEvent::RedrawRequested => self.draw_frame(),
            _ => {}
        }
        if self.dirty {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        if let Some((_, exp)) = self.status_msg {
            if now >= exp {
                self.status_msg = None;
                self.dirty = true;
            }
        }
        if now >= self.next_ram {
            self.ram_bytes = private_bytes();
            self.next_ram = now + RAM_EVERY;
            self.dirty = true;
        }
        if !self.trimmed && now.duration_since(self.last_activity) >= IDLE_TRIM {
            trim_memory();
            self.trimmed = true;
        }
        if self.dirty {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        // Keep idle CPU at 0%: only wake for the next RAM refresh or status timeout.
        let wake = self.next_ram.min(self.status_msg.as_ref().map_or(self.next_ram, |(_, e)| *e));
        el.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}
