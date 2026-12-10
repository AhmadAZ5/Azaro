//! Azaro Voice: hold a key, talk, and the text is typed where you are. Fully offline.

// No console window behind the app in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod draw;
mod font;
mod logkeeper;
mod logpage;
mod platform;
mod settings;
mod stt;
mod taps;
mod ui;
mod vocab;

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use global_hotkey::hotkey::{Code, HotKey};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton as TrayButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId, WindowLevel};

use settings::{Day, Entry, HISTORY_MAX, HOTKEYS, LANGS, Settings, Store, UNLOAD_MINUTES, day_label, day_number};
use taps::{Cmd, TalkKey};
use ui::{Action, BARS, Bar, Page, Row, Value};
use vocab::Vocab;

const TITLE: &str = "Azaro Voice";
const FONT_PX: f32 = 14.0;
const FRAME: Duration = Duration::from_millis(50);
const PUMP: Duration = Duration::from_secs(1);

enum AppEvent {
    Hotkey(GlobalHotKeyEvent),
    Menu(String),
    Show,
    Transcribed(Result<String, String>),
    Pasted(Result<(), String>),
    ModelError(String),
    Piece { meeting: u64, who: logkeeper::Who, secs: u64, result: Result<String, String> },
    Summary { meeting: u64, covered: usize, result: Result<String, String> },
}

enum Job {
    Settings { model: PathBuf, unload_minutes: u64 },
    Warm,
    Run { audio: Vec<f32>, lang: String, prompt: String },
    /// A piece of a Log Keeper recording
    Piece { meeting: u64, who: logkeeper::Who, secs: u64, audio: Vec<f32>, lang: String, prompt: String },
}

/// Owns the model, so loading and transcribing never block the window
fn speech_thread(jobs: Receiver<Job>, proxy: EventLoopProxy<AppEvent>) {
    let mut model = PathBuf::new();
    let mut unload = 0;
    let mut engine: Option<stt::Engine> = None;
    loop {
        let job = if engine.is_some() && unload > 0 {
            match jobs.recv_timeout(Duration::from_secs(unload * 60)) {
                Ok(j) => j,
                Err(RecvTimeoutError::Timeout) => {
                    engine = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match jobs.recv() {
                Ok(j) => j,
                Err(_) => return,
            }
        };
        let load = |model: &PathBuf| {
            let mut e = stt::Engine::load(model)?;
            e.warm_up();
            Ok::<_, String>(e)
        };
        let mut run = |audio: &[f32], lang: &str, prompt: &str| match engine.take().map_or_else(|| load(&model), Ok) {
            Ok(mut e) => {
                let r = e.transcribe(audio, lang, prompt);
                engine = Some(e);
                r
            }
            Err(e) => Err(e),
        };
        match job {
            Job::Run { audio, lang, prompt } => {
                let _ = proxy.send_event(AppEvent::Transcribed(run(&audio, &lang, &prompt)));
            }
            Job::Piece { meeting, who, secs, audio, lang, prompt } => {
                let result = run(&audio, &lang, &prompt);
                let _ = proxy.send_event(AppEvent::Piece { meeting, who, secs, result });
            }
            Job::Settings { model: m, unload_minutes } => {
                unload = unload_minutes;
                if m != model {
                    model = m;
                    engine = None;
                }
            }
            Job::Warm => {
                if engine.is_none() {
                    match load(&model) {
                        Ok(e) => engine = Some(e),
                        Err(e) => _ = proxy.send_event(AppEvent::ModelError(e)),
                    }
                }
            }
        }
    }
}

#[derive(PartialEq)]
enum State {
    Idle,
    Recording,
    Working,
}

struct Win {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    fonts: font::Fonts,
}

impl Win {
    fn new(window: Window) -> Result<Win, String> {
        let window = Rc::new(window);
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        let fonts = font::Fonts::load(FONT_PX * window.scale_factor() as f32).ok_or("No UI font found")?;
        Ok(Win { window, surface, fonts })
    }

    fn hwnd(&self) -> isize {
        match self.window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(w)) => w.hwnd.get(),
            _ => 0,
        }
    }

    fn paint(&mut self, f: impl FnOnce(&mut draw::Canvas, &mut font::Fonts, f32)) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        if self.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buf) = self.surface.buffer_mut() else { return };
        let mut cv = draw::Canvas { buf: &mut buf, w: w.get() as usize, h: h.get() as usize };
        f(&mut cv, &mut self.fonts, self.window.scale_factor() as f32);
        let _ = buf.present();
    }
}

struct App {
    proxy: EventLoopProxy<AppEvent>,
    store: Store,
    settings: Settings,
    /// Newest first
    history: Vec<Entry>,
    jobs: Sender<Job>,
    hotkeys: GlobalHotKeyManager,
    talk: Option<HotKey>,
    tray: Option<TrayIcon>,
    main: Option<Win>,
    bar: Option<Win>,
    state: State,
    recorder: Option<audio::Recorder>,
    levels: [f32; BARS],
    keys: TalkKey,
    message: Option<(String, Instant)>,
    status: Option<(String, bool)>,
    page: Page,
    scroll: i32,
    mouse: PhysicalPosition<f64>,
    hits: ui::Hits,
    start_hidden: bool,
    meeting: Option<logpage::Meeting>,
    /// Counts logs, so late results of an old one are ignored
    meetings: u64,
    meeting_item: Option<MenuItem>,
    next_pump: Instant,
}

fn today() -> Day {
    let (y, m, d, ..) = platform::now();
    day_number(y, m, d)
}

/// One heading per day, oldest at the top and newest at the bottom
fn history_rows(history: &[Entry], today: Day) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last = None;
    for (i, entry) in history.iter().enumerate().rev() {
        if last != Some(entry.day) {
            rows.push(Row { label: day_label(entry.day, today), value: Value::Heading, action: None });
            last = Some(entry.day);
        }
        rows.push(Row { label: entry.text.clone(), value: Value::None, action: Some(Action::Copy(i)) });
    }
    rows
}

/// Further than any list goes, painting clamps it to the real bottom
const BOTTOM: i32 = i32::MAX;

fn escape_key() -> HotKey {
    HotKey::new(None, Code::Escape)
}

impl App {
    fn model_file(&self) -> String {
        let all = self.store.models();
        if all.contains(&self.settings.model) {
            self.settings.model.clone()
        } else {
            all.into_iter().next().unwrap_or_default()
        }
    }

    fn send_settings(&self) {
        let _ = self.jobs.send(Job::Settings {
            model: self.store.models_dir().join(self.model_file()),
            unload_minutes: self.settings.unload_minutes,
        });
    }

    fn register_talk_key(&mut self) {
        if let Some(old) = self.talk.take() {
            let _ = self.hotkeys.unregister(old);
        }
        let name = &self.settings.hotkey;
        let result = name
            .parse::<HotKey>()
            .map_err(|e| e.to_string())
            .and_then(|k| self.hotkeys.register(k).map(|()| k).map_err(|e| e.to_string()));
        match result {
            Ok(k) => {
                self.talk = Some(k);
                self.status = None;
            }
            Err(_) => self.status = Some((format!("{name} is taken by another app, pick another talk key"), true)),
        }
        if let Some(tray) = &self.tray {
            let _ = tray.set_tooltip(Some(format!("{TITLE} ({})", self.settings.hotkey)));
        }
    }

    fn create_tray(&mut self) {
        let menu = Menu::new();
        let open = MenuItem::with_id("open", "Open Azaro Voice", true, None);
        let log = MenuItem::with_id("log", "Start Log Keeper", true, None);
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        if menu.append_items(&[&open, &log, &quit]).is_err() {
            return;
        }
        let mut tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip(TITLE);
        #[cfg(windows)]
        if let Ok(icon) = tray_icon::Icon::from_resource(1, None) {
            // Icon 1 is put into the exe by build.rs
            tray = tray.with_icon(icon);
        }
        match tray.build() {
            Ok(t) => {
                self.tray = Some(t);
                self.meeting_item = Some(log);
            }
            Err(e) => self.status = Some((format!("No tray icon: {e}"), true)),
        }
    }

    fn create_bar(&mut self, el: &ActiveEventLoop) {
        let attrs = Window::default_attributes()
            .with_title("Azaro Voice bar")
            .with_inner_size(LogicalSize::new(ui::BAR_W, ui::BAR_H))
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop);
        let Ok(bar) = el.create_window(attrs).map_err(|e| e.to_string()).and_then(Win::new) else { return };
        let size: PhysicalSize<u32> = bar.window.inner_size();
        platform::make_overlay(bar.hwnd(), size.width as i32, size.height as i32);
        if let Some(m) = el.primary_monitor() {
            let (pos, area) = (m.position(), m.size());
            let gap = (90.0 * m.scale_factor()) as i32;
            bar.window.set_outer_position(PhysicalPosition::new(
                pos.x + (area.width as i32 - size.width as i32) / 2,
                pos.y + area.height as i32 - size.height as i32 - gap,
            ));
        }
        self.bar = Some(bar);
    }

    fn open_window(&mut self, el: &ActiveEventLoop) {
        if self.main.is_none() {
            let attrs = Window::default_attributes()
                .with_title(TITLE)
                .with_inner_size(LogicalSize::new(720.0, 540.0))
                .with_min_inner_size(LogicalSize::new(560.0, 360.0));
            #[cfg(windows)]
            let attrs = {
                use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
                use winit::window::Icon;
                attrs.with_window_icon(Icon::from_resource(1, None).ok()).with_taskbar_icon(Icon::from_resource(1, None).ok())
            };
            match el.create_window(attrs).map_err(|e| e.to_string()).and_then(Win::new) {
                Ok(w) => self.main = Some(w),
                Err(e) => return eprintln!("Cannot open the window: {e}"),
            }
        }
        if self.page == Page::History {
            self.scroll = BOTTOM;
        }
        if let Some(w) = &self.main {
            platform::focus_window(w.hwnd());
            w.window.request_redraw();
        }
    }

    fn redraw(&self) {
        if let Some(w) = &self.main {
            w.window.request_redraw();
        }
    }

    fn paint_bar(&mut self) {
        let bar = match (&self.state, &self.message) {
            (State::Recording, _) => Bar::Listening(&self.levels, self.keys.locked),
            (State::Working, _) => Bar::Working,
            (State::Idle, Some((m, _))) => Bar::Message(m),
            (State::Idle, None) => return,
        };
        if let Some(w) = &mut self.bar {
            w.paint(|cv, fonts, scale| ui::render_bar(cv, fonts, scale, &bar));
        }
    }

    fn show_bar(&mut self) {
        let show = self.state != State::Idle || self.message.is_some();
        if let Some(w) = &self.bar {
            platform::show_overlay(w.hwnd(), show);
        }
        self.paint_bar();
    }

    /// Shows a short problem on the bar and keeps it in the window footer
    fn fail(&mut self, text: String) {
        // A recording started meanwhile keeps its bar
        if self.recorder.is_none() {
            self.state = State::Idle;
        }
        self.status = Some((text.clone(), true));
        self.message = Some((text, Instant::now() + Duration::from_secs(4)));
        self.show_bar();
        self.redraw();
    }

    fn start_recording(&mut self) {
        if self.state != State::Idle {
            return;
        }
        if self.model_file().is_empty() {
            return self.fail("No model in the models folder".into());
        }
        self.recorder = Some(audio::Recorder::start(&self.settings.mic));
        self.state = State::Recording;
        self.levels = [0.0; BARS];
        self.message = None;
        // Load while the user is still talking
        let _ = self.jobs.send(Job::Warm);
        if !self.settings.hold {
            // Escape is only taken while recording, so other apps keep it the rest of the time
            let _ = self.hotkeys.register(escape_key());
        }
        self.show_bar();
    }

    /// Ends the recording, giving back the audio
    fn end_recording(&mut self) -> Option<Vec<f32>> {
        let recorder = self.recorder.take()?;
        self.keys.reset();
        let _ = self.hotkeys.unregister(escape_key());
        Some(recorder.stop())
    }

    fn finish_recording(&mut self) {
        let Some(audio) = self.end_recording() else { return };
        self.state = State::Working;
        let prompt = self.vocab().prompt();
        let _ = self.jobs.send(Job::Run { audio, lang: self.settings.lang.clone(), prompt });
        self.show_bar();
    }

    fn cancel_recording(&mut self) {
        if self.end_recording().is_some() {
            self.state = State::Idle;
            self.show_bar();
        }
    }

    fn on_hotkey(&mut self, event: GlobalHotKeyEvent) {
        let pressed = event.state == HotKeyState::Pressed;
        if event.id == escape_key().id() {
            if pressed {
                self.cancel_recording();
            }
        } else if self.talk.is_some_and(|k| k.id() == event.id) {
            if !self.settings.hold {
                match (pressed, self.state == State::Recording) {
                    (true, false) => self.start_recording(),
                    (true, true) => self.finish_recording(),
                    _ => {}
                }
                return;
            }
            let now = Instant::now();
            // While the last sentence is being written, a new press is ignored
            if pressed && self.state == State::Working {
                return;
            }
            let cmd = if pressed { self.keys.press(now) } else { self.keys.release(now) };
            self.run(cmd);
        }
    }

    fn run(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Start => {
                self.start_recording();
                if self.recorder.is_none() {
                    self.keys.reset();
                }
            }
            Cmd::Finish => self.finish_recording(),
            Cmd::Lock => {
                let _ = self.hotkeys.register(escape_key());
                self.paint_bar();
            }
            Cmd::Discard => self.cancel_recording(),
            Cmd::Nothing => {}
        }
    }

    fn vocab_path(&self) -> PathBuf {
        self.store.root.join("data").join("vocab.md")
    }

    fn vocab(&self) -> Vocab {
        Vocab::parse(&std::fs::read_to_string(self.vocab_path()).unwrap_or_default())
    }

    /// Opens the word list in Notepad, starting it from the template the first time
    fn edit_vocab(&self) -> Result<(), String> {
        let path = self.vocab_path();
        let fail = |e: std::io::Error| format!("Cannot open {}: {e}", path.display());
        if !path.exists() {
            std::fs::create_dir_all(self.store.root.join("data")).map_err(fail)?;
            std::fs::write(&path, vocab::TEMPLATE).map_err(fail)?;
        }
        std::process::Command::new("notepad").arg(&path).spawn().map(|_| ()).map_err(fail)
    }

    fn on_text(&mut self, result: Result<String, String>) {
        let text = match result {
            Ok(t) => t,
            Err(e) => return self.fail(e),
        };
        let text = self.vocab().apply(&text);
        if text.is_empty() {
            return self.fail("Heard nothing".into());
        }
        if self.settings.history {
            // Follow the new message only if the user had not scrolled up
            if self.page == Page::History && self.scroll >= self.hits.max_scroll {
                self.scroll = BOTTOM;
            }
            self.history.insert(0, Entry { day: Some(today()), text: text.clone() });
            self.history.truncate(HISTORY_MAX);
            if let Err(e) = self.store.save_history(&self.history) {
                self.status = Some((e, true));
            }
            self.redraw();
        }
        let (proxy, keep) = (self.proxy.clone(), self.settings.keep_clipboard);
        std::thread::spawn(move || {
            let _ = proxy.send_event(AppEvent::Pasted(paste(&text, keep)));
        });
    }

    fn rows(&self) -> Vec<Row> {
        let choice = |label: &str, value: String, action| Row { label: label.into(), value: Value::Choice(value), action: Some(action) };
        let switch = |label: &str, on, action| Row { label: label.into(), value: Value::Switch(on), action: Some(action) };
        let plain = |label: String| Row { label, value: Value::None, action: None };
        let s = &self.settings;
        match self.page {
            Page::General => {
                let mode = if s.hold { "Hold to talk" } else { "Press to start and stop" };
                let lang = LANGS.iter().find(|(c, _)| *c == s.lang).map_or("Auto detect", |(_, n)| n);
                let mic = if s.mic.is_empty() { "System default".to_string() } else { s.mic.clone() };
                let unload = if s.unload_minutes == 0 { "Never".to_string() } else { format!("After {} minutes", s.unload_minutes) };
                vec![
                    choice("Talk key", s.hotkey.clone(), Action::Hotkey),
                    choice("Mode", mode.into(), Action::Mode),
                    choice("Language", lang.into(), Action::Language),
                    choice("Microphone", mic, Action::Mic),
                    choice("My words", "Edit".into(), Action::Words),
                    switch("Start with Windows", platform::autostart(), Action::Autostart),
                    switch("Keep history", s.history, Action::History),
                    switch("Leave the text on the clipboard", s.keep_clipboard, Action::KeepClipboard),
                    choice("Free the memory when idle", unload, Action::Unload),
                ]
            }
            Page::Models => {
                let current = self.model_file();
                let all = self.store.models();
                if all.is_empty() {
                    return vec![plain(format!("Put a Whisper .bin model in {}", self.store.models_dir().display()))];
                }
                all.into_iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let value = if name == current { "In use" } else { "Use" };
                        choice(&name, value.into(), Action::Model(i))
                    })
                    .collect()
            }
            Page::History => {
                if self.history.is_empty() {
                    return vec![plain("Nothing yet".into())];
                }
                history_rows(&self.history, today())
            }
            Page::Log => self.meeting_rows(),
            Page::About => vec![
                plain(format!("Azaro Voice {}", env!("CARGO_PKG_VERSION"))),
                plain("Your voice never leaves this computer".into()),
                plain("Speech: Whisper through whisper.cpp".into()),
                plain("Layout inspired by Handy by CJ Pais".into()),
                plain("Azaro by AZ, free under the MIT licence".into()),
            ],
        }
    }

    fn act(&mut self, action: Action) {
        let next = |all: &[String], now: &str| {
            let i = all.iter().position(|v| v == now).map_or(0, |i| (i + 1) % all.len());
            all.get(i).cloned().unwrap_or_default()
        };
        self.status = None;
        match action {
            Action::Open(page) => {
                self.page = page;
                self.scroll = if page == Page::History { BOTTOM } else { 0 };
                return self.redraw();
            }
            Action::Hotkey => {
                self.cancel_recording();
                self.settings.hotkey = next(&HOTKEYS.map(String::from), &self.settings.hotkey);
                self.register_talk_key();
            }
            Action::Mode => {
                self.cancel_recording();
                self.settings.hold = !self.settings.hold;
            }
            Action::Language => self.settings.lang = next(&LANGS.map(|(c, _)| c.to_string()), &self.settings.lang),
            Action::Mic => {
                let mut all = vec![String::new()];
                all.extend(audio::mic_names());
                self.settings.mic = next(&all, &self.settings.mic);
            }
            Action::Autostart => {
                if let Err(e) = platform::set_autostart(!platform::autostart()) {
                    self.status = Some((e, true));
                }
                return self.redraw();
            }
            Action::Words => {
                if let Err(e) = self.edit_vocab() {
                    self.status = Some((e, true));
                }
                return self.redraw();
            }
            Action::History => self.settings.history = !self.settings.history,
            Action::KeepClipboard => self.settings.keep_clipboard = !self.settings.keep_clipboard,
            Action::Unload => {
                let i = UNLOAD_MINUTES.iter().position(|&m| m == self.settings.unload_minutes).map_or(0, |i| i + 1);
                self.settings.unload_minutes = UNLOAD_MINUTES[i % UNLOAD_MINUTES.len()];
            }
            Action::Model(i) => {
                if let Some(name) = self.store.models().get(i) {
                    self.settings.model = name.clone();
                }
            }
            Action::Copy(i) => {
                if let Some(Entry { text, .. }) = self.history.get(i) {
                    self.status = Some(match arboard::Clipboard::new().and_then(|mut c| c.set_text(text.clone())) {
                        Ok(()) => ("Copied".into(), false),
                        Err(e) => (format!("Cannot copy: {e}"), true),
                    });
                }
                return self.redraw();
            }
            Action::Meeting => {
                self.toggle_meeting();
                return self.redraw();
            }
            Action::Summarize => return self.summarize_meeting(),
            Action::SummaryModel => {
                let all = logkeeper::models();
                if all.is_empty() {
                    self.status = Some(("Open Ollama to choose a model".into(), true));
                    return self.redraw();
                }
                self.settings.summary_model = next(&all, &self.settings.summary_model);
            }
            Action::OpenNotes => {
                let dir = self.notes_dir();
                let opened = std::fs::create_dir_all(&dir).and_then(|()| std::process::Command::new("explorer").arg(&dir).spawn().map(|_| ()));
                if let Err(e) = opened {
                    self.status = Some((format!("Cannot open {}: {e}", dir.display()), true));
                }
                return self.redraw();
            }
            Action::ClearHistory => {
                self.history.clear();
                if let Err(e) = self.store.save_history(&self.history) {
                    self.status = Some((e, true));
                }
                return self.redraw();
            }
        }
        if let Err(e) = self.store.save(&self.settings) {
            self.status = Some((e, true));
        }
        self.send_settings();
        self.redraw();
    }

    fn paint_main(&mut self) {
        let rows = self.rows();
        let default_status = format!("{} {} to talk", if self.settings.hold { "Hold" } else { "Press" }, self.settings.hotkey);
        let (status, error) = self.status.as_ref().map_or((default_status.as_str(), false), |(s, e)| (s.as_str(), *e));
        let Some(w) = &mut self.main else { return };
        let size = w.window.inner_size();
        let (page, scroll, mouse) = (self.page, self.scroll, (self.mouse.x as i32, self.mouse.y as i32));
        let mut hits = ui::Hits::default();
        w.paint(|cv, fonts, scale| {
            let view = ui::View { w: size.width as i32, h: size.height as i32, scale, page, rows: &rows, scroll, mouse, status, error };
            hits = ui::render(cv, fonts, &view);
        });
        self.scroll = self.scroll.clamp(0, hits.max_scroll);
        self.hits = hits;
    }
}

/// Puts the text on the clipboard, presses Ctrl+V, then gives the old clipboard text back
fn paste(text: &str, keep: bool) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("Clipboard: {e}"))?;
    // Only text can be restored, a copied image is replaced
    let old = clipboard.get_text().ok();
    clipboard.set_text(text).map_err(|e| format!("Clipboard: {e}"))?;
    std::thread::sleep(Duration::from_millis(60));
    // On failure the text stays on the clipboard, so nothing said is lost
    platform::send_paste()?;
    if let Some(old) = old.filter(|_| !keep) {
        // Slow apps read the clipboard late
        std::thread::sleep(Duration::from_millis(600));
        let _ = clipboard.set_text(old);
    }
    Ok(())
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.bar.is_some() {
            return;
        }
        self.create_bar(el);
        self.create_tray();
        self.register_talk_key();
        self.send_settings();
        // The first run on a graphics card takes several seconds, spend them now
        let _ = self.jobs.send(Job::Warm);
        // A problem must be seen, even when started with Windows
        if !self.start_hidden || self.status.is_some() || self.tray.is_none() {
            self.open_window(el);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Hotkey(e) => self.on_hotkey(e),
            AppEvent::Menu(id) if id == "quit" => el.exit(),
            AppEvent::Menu(id) if id == "log" => {
                self.toggle_meeting();
                // Recording other people must never start unseen
                self.page = Page::Log;
                self.scroll = 0;
                self.open_window(el);
            }
            AppEvent::Piece { meeting, who, secs, result } => self.on_piece(meeting, who, secs, result),
            AppEvent::Summary { meeting, covered, result } => self.on_summary(meeting, covered, result),
            AppEvent::Menu(_) | AppEvent::Show => self.open_window(el),
            AppEvent::Transcribed(r) => self.on_text(r),
            AppEvent::Pasted(Ok(())) => {
                // A new recording may already be running
                if self.state == State::Working {
                    self.state = State::Idle;
                    self.show_bar();
                }
            }
            AppEvent::Pasted(Err(e)) => self.fail(e),
            AppEvent::ModelError(e) => {
                self.status = Some((e, true));
                self.redraw();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.bar.as_ref().is_some_and(|w| w.window.id() == id) {
            if matches!(event, WindowEvent::RedrawRequested) {
                self.paint_bar();
            }
            return;
        }
        match event {
            // Closing only hides to the tray, and gives the window's memory back
            WindowEvent::CloseRequested => {
                self.main = None;
                if self.tray.is_none() {
                    el.exit();
                }
            }
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(w) = &mut self.main {
                    w.fonts.set_size(FONT_PX * scale_factor as f32);
                }
                self.redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let over = |p: PhysicalPosition<f64>| self.hits.items.iter().position(|(r, _)| r.contains(p.x as i32, p.y as i32));
                let changed = over(self.mouse) != over(position);
                self.mouse = position;
                if changed {
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let (x, y) = (self.mouse.x as i32, self.mouse.y as i32);
                if let Some(&(_, action)) = self.hits.items.iter().find(|(r, _)| r.contains(x, y)) {
                    self.act(action);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let pixels = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -(y * 46.0) as i32,
                    MouseScrollDelta::PixelDelta(p) => -p.y as i32,
                };
                self.scroll = self.scroll.saturating_add(pixels).clamp(0, self.hits.max_scroll);
                self.redraw();
            }
            WindowEvent::RedrawRequested => self.paint_main(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        if self.message.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.message = None;
            self.show_bar();
        }
        if let Some(e) = self.recorder.as_ref().and_then(audio::Recorder::error) {
            self.end_recording();
            self.fail(e);
        }
        let cmd = self.keys.tick(now);
        self.run(cmd);
        let logging = self.meeting.as_ref().is_some_and(logpage::Meeting::recording);
        if logging && now >= self.next_pump {
            self.next_pump = now + PUMP;
            self.pump_meeting();
        }
        // Only wake while there is something moving, so idle CPU stays at zero
        let flow = if let Some(recorder) = &self.recorder {
            let level = recorder.level();
            self.levels.rotate_left(1);
            self.levels[BARS - 1] = level;
            self.paint_bar();
            ControlFlow::WaitUntil(now + FRAME)
        } else if let Some((_, until)) = &self.message {
            ControlFlow::WaitUntil(*until)
        } else if logging {
            ControlFlow::WaitUntil(self.next_pump)
        } else {
            ControlFlow::Wait
        };
        el.set_control_flow(flow);
    }
}

fn main() {
    let start_hidden = std::env::args().any(|a| a == "--hidden");
    let el = match EventLoop::<AppEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => return eprintln!("Cannot start event loop: {e}"),
    };

    let proxy = el.create_proxy();
    let show = proxy.clone();
    if !platform::single_instance(move || _ = show.send_event(AppEvent::Show)) {
        return;
    }
    let p = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |e| _ = p.send_event(AppEvent::Hotkey(e))));
    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| _ = p.send_event(AppEvent::Menu(e.id.0)))));
    let p = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |e| {
        if let TrayIconEvent::Click { button: TrayButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = p.send_event(AppEvent::Show);
        }
    }));

    let hotkeys = match GlobalHotKeyManager::new() {
        Ok(h) => h,
        Err(e) => return eprintln!("Cannot listen for the talk key: {e}"),
    };
    let (jobs, receiver) = channel();
    let p = proxy.clone();
    std::thread::spawn(move || speech_thread(receiver, p));

    let root = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).unwrap_or_default();
    let store = Store::new(root);
    let mut app = App {
        proxy,
        settings: store.load(),
        history: store.history(),
        store,
        jobs,
        hotkeys,
        talk: None,
        tray: None,
        main: None,
        bar: None,
        state: State::Idle,
        recorder: None,
        levels: [0.0; BARS],
        keys: TalkKey::default(),
        message: None,
        status: None,
        page: Page::General,
        scroll: 0,
        mouse: PhysicalPosition::new(0.0, 0.0),
        hits: ui::Hits::default(),
        start_hidden,
        meeting: None,
        meetings: 0,
        meeting_item: None,
        next_pump: Instant::now(),
    };
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_is_grouped_by_day_newest_last() {
        let entry = |day, text: &str| Entry { day, text: text.into() };
        let newest_first = [entry(Some(10), "d"), entry(Some(10), "c"), entry(Some(9), "b"), entry(None, "a")];
        let rows = history_rows(&newest_first, 10);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["Earlier", "a", "Yesterday", "b", "Today", "c", "d"]);
        // Copy still points at the message that was clicked
        assert_eq!(rows[6].action, Some(Action::Copy(0)));
    }
}
