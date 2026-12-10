// Azaro Rema: transparent right-edge companion powered by Azaro Zwake.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bubble;
mod mood;
mod sprite;
mod status;
mod tray;
mod win;

use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId, WindowLevel};

use bubble::{BubbleState, FontCache, InputBox, Rect, WardrobeRects};
use mood::MoodMachine;
use sprite::{SPRITE_H, SPRITE_W, SpriteAssets, WardrobeLook};
use status::{StatusEvent, StatusWatcher};

const WIN_W: f64 = 430.0;
const WIN_H: f64 = 480.0;
const SPRITE_DISPLAY_H: f32 = 345.0;

enum AppEvent {
    Hotkey(GlobalHotKeyEvent),
    Wake,
    Tray(tray::TrayAction),
    Reply(Result<(String, String), String>),
}

struct RemaApp {
    proxy: EventLoopProxy<AppEvent>,
    window: Option<Window>,
    shown: bool,
    /// parked in the hidden icons, nothing is drawn
    hidden: bool,
    fonts: Option<FontCache>,
    assets: SpriteAssets,
    look: WardrobeLook,
    main_dir: Option<PathBuf>,
    mood: MoodMachine,
    watcher: Option<StatusWatcher>,
    zwake_exe: Option<PathBuf>,
    hotkeys: Option<GlobalHotKeyManager>,
    hotkey_id: Option<u32>,
    bubble: Option<BubbleState>,
    input: InputBox,
    wardrobe_open: bool,
    thinking: bool,
    sprite_rect: Rect,
    bubble_rect: Rect,
    input_rect: Rect,
    wardrobe_rect: WardrobeRects,
    cursor: (f32, f32),
    last_frame: Instant,
}

impl RemaApp {
    fn hwnd(&self) -> isize {
        let Some(w) = &self.window else { return 0 };
        match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        }
    }

    fn register_hotkey(&mut self) {
        let Ok(mgr) = GlobalHotKeyManager::new() else { return };
        let candidates = [
            HotKey::new(Some(Modifiers::ALT), Code::KeyR),
            HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyR),
            HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyR),
        ];
        for key in candidates {
            if mgr.register(key).is_ok() {
                self.hotkey_id = Some(key.id());
                self.hotkeys = Some(mgr);
                return;
            }
        }
        // Safe fallback: if every shortcut is owned by another app, click on Rema still opens chat.
        self.hotkeys = Some(mgr);
    }

    fn set_hidden(&mut self, hidden: bool) {
        if hidden {
            self.toggle_input(false);
            self.wardrobe_open = false;
            win::hide(self.hwnd());
            self.shown = false;
        } else {
            self.mood.apply_event("back");
            self.last_frame = Instant::now();
        }
        self.hidden = hidden;
    }

    fn toggle_input(&mut self, open: bool) {
        if open && self.thinking {
            return;
        }
        self.input.open = open;
        self.input.blink_time = 0.0;
        if open {
            self.wardrobe_open = false;
        }
        let hwnd = self.hwnd();
        if hwnd != 0 {
            win::set_typing_focus(hwnd, open);
        }
        if open {
            self.mood.apply_event("back");
        }
    }

    fn open_wardrobe(&mut self) {
        self.toggle_input(false);
        self.look = WardrobeLook::load(self.main_dir.as_deref());
        self.wardrobe_open = true;
    }

    fn send_prompt(&mut self, prompt: String) {
        if self.thinking {
            return;
        }
        let Some(exe) = self.zwake_exe.clone().or_else(status::find_zwake_exe) else {
            self.mood.apply_event("failed");
            self.bubble = Some(BubbleState {
                header: "REMA".into(),
                text: "Cannot find Azaro Zwake.exe beside me yet.".into(),
                is_error: true,
                is_reply: false,
                ttl: 6.0, rest: Vec::new(),
            });
            return;
        };
        self.zwake_exe = Some(exe.clone());
        self.thinking = true;
        self.bubble = Some(BubbleState {
            header: "REMA · thinking".into(),
            text: "Checking with Zwake...".into(),
            is_error: false,
            is_reply: false,
            ttl: 30.0, rest: Vec::new(),
        });
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let res = win::ask_zwake(&exe, &prompt);
            let _ = proxy.send_event(AppEvent::Reply(res));
        });
    }

    /// Shows a reply as short pages, her mouth moves while each page is up
    fn say(&mut self, header: String, text: &str, is_error: bool) {
        let scale = self.window.as_ref().map(|w| w.scale_factor() as f32).unwrap_or(1.0);
        // card is 220 wide with 12 padding either side (see draw_bubble)
        let max_w = (220.0 - 24.0) * scale;
        let mut pages = match &mut self.fonts {
            Some(f) => bubble::paginate(f, text, max_w),
            None => vec![text.to_string()],
        };
        let first = pages.remove(0);
        self.bubble = Some(BubbleState { header, text: first, is_error, is_reply: true, ttl: 0.0, rest: pages });
        self.start_page();
    }

    fn start_page(&mut self) {
        let Some(b) = &mut self.bubble else { return };
        let read = (b.text.chars().count() as f64 * 0.05).clamp(1.5, 6.0);
        b.ttl = if b.rest.is_empty() { read + 4.0 } else { read + 0.8 };
        if !b.is_error {
            self.mood.speak(read);
        }
    }

    /// Next page of the bubble, or closes it after the last one
    fn advance_bubble(&mut self) {
        let Some(b) = &mut self.bubble else { return };
        if b.rest.is_empty() {
            self.bubble = None;
        } else {
            b.text = b.rest.remove(0);
            self.start_page();
        }
    }

    fn render_frame(&mut self) {
        if self.hidden {
            return;
        }
        let Some(w) = &self.window else { return };
        let scale = w.scale_factor() as f32;
        let phys_w = (WIN_W as f32 * scale).round() as u32;
        let phys_h = (WIN_H as f32 * scale).round() as u32;
        let Some(mut pm) = Pixmap::new(phys_w, phys_h) else { return };

        let sprite_h = SPRITE_DISPLAY_H * scale;
        let sprite_w = sprite_h * (SPRITE_W as f32 / SPRITE_H as f32);
        let sx = phys_w as f32 - sprite_w;
        let sy = phys_h as f32 - sprite_h;
        let pose = self.mood.pose(sprite_w + 24.0 * scale, self.thinking);
        self.sprite_rect = if pose.visible {
            Rect { x: sx + pose.dx, y: sy + pose.dy, w: sprite_w, h: sprite_h }
        } else {
            Rect::default()
        };

        self.assets.draw(&mut pm, &pose, &self.look, sx, sy, sprite_h, self.mood.time());

        if let Some(fonts) = &mut self.fonts {
            self.bubble_rect = match &self.bubble {
                Some(b) if pose.visible => bubble::draw_bubble(&mut pm, fonts, b, scale, sx + 18.0 * scale, 18.0 * scale),
                _ => Rect::default(),
            };
            self.input_rect = if self.input.open {
                bubble::draw_input(&mut pm, fonts, &self.input, scale, phys_w as f32, phys_h as f32)
            } else {
                Rect::default()
            };
            self.wardrobe_rect = if self.wardrobe_open {
                bubble::draw_wardrobe(&mut pm, fonts, &self.look, scale, phys_h as f32)
            } else {
                WardrobeRects::default()
            };
        }

        let (_wl, _wt, wr, wb) = win::work_area_for_cursor();
        let x = wr - phys_w as i32;
        let y = wb - phys_h as i32;
        let show_now = !self.shown;
        self.shown = true;
        win::present_layered(self.hwnd(), x, y, phys_w, phys_h, pm.data(), show_now);
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;
        self.input.blink_time += dt as f32;
        if self.hidden {
            // drop status news while parked so it does not replay when she comes out
            if let Some(w) = &mut self.watcher {
                let _ = w.poll();
            }
            return;
        }

        if let Some(w) = &mut self.watcher
            && let Some(ev) = w.poll()
        {
            apply_status_event(&ev, self.thinking, &mut self.bubble, &mut self.mood);
        }

        if let Some(b) = &mut self.bubble {
            b.ttl -= dt;
            if b.ttl <= 0.0 && !self.thinking {
                self.advance_bubble();
            }
        }

        let idle = win::idle_seconds();
        self.mood.update(dt, idle, self.input.open || self.thinking);
        self.render_frame();
    }
}

impl ApplicationHandler<AppEvent> for RemaApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("Azaro Rema")
            .with_inner_size(LogicalSize::new(WIN_W, WIN_H))
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop);
        #[cfg(windows)]
        {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            attrs = attrs.with_window_icon(Icon::from_resource(1, None).ok()).with_taskbar_icon(Icon::from_resource(1, None).ok());
        }
        let Ok(win) = el.create_window(attrs) else { return };
        let scale = win.scale_factor() as f32;
        self.fonts = FontCache::load(14.0 * scale);
        self.window = Some(win);
        win::configure_layered(self.hwnd());
        self.register_hotkey();
        self.render_frame();
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Hotkey(e) if e.state == HotKeyState::Pressed && self.hotkey_id == Some(e.id) => {
                if self.hidden {
                    self.set_hidden(false);
                    // Present and anchor on the right edge before SetForegroundWindow shows the window.
                    self.render_frame();
                }
                self.toggle_input(!self.input.open);
                self.render_frame();
            }
            AppEvent::Tray(tray::TrayAction::Toggle) => {
                self.set_hidden(!self.hidden);
                self.render_frame();
            }
            AppEvent::Tray(tray::TrayAction::Quit) => _el.exit(),
            AppEvent::Wake => {
                self.set_hidden(false);
                self.shown = false;
                self.mood.apply_event("back");
                self.bubble = Some(BubbleState {
                    header: "REMA".into(),
                    text: "Ready whenever you are.".into(),
                    is_error: false,
                    is_reply: false,
                    ttl: 4.5, rest: Vec::new(),
                });
                self.render_frame();
            }
            AppEvent::Reply(res) => {
                self.thinking = false;
                win::set_typing_focus(self.hwnd(), false);
                match res {
                    Ok((reply, provider)) => {
                        self.say(format!("REMA · {}", provider.to_ascii_uppercase()), &reply, false);
                    }
                    Err(err) => {
                        self.mood.apply_event("failed");
                        self.say("REMA".into(), &err, true);
                    }
                }
                self.render_frame();
            }
            _ => {}
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(f) = &mut self.fonts {
                    f.set_size(14.0 * scale_factor as f32);
                }
                self.render_frame();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                let (x, y) = self.cursor;
                if button == MouseButton::Right {
                    if self.wardrobe_open && (self.sprite_rect.contains(x, y) || self.wardrobe_rect.card.contains(x, y)) {
                        self.wardrobe_open = false;
                    } else if self.sprite_rect.contains(x, y) {
                        self.open_wardrobe();
                    }
                } else if button == MouseButton::Left {
                    if self.wardrobe_open && self.wardrobe_rect.close.contains(x, y) {
                        self.wardrobe_open = false;
                    } else if self.wardrobe_open
                        && let Some((row, delta)) = wardrobe_arrow_hit(&self.wardrobe_rect, x, y)
                    {
                        self.look.cycle(row, delta);
                        if let Some(dir) = &self.main_dir {
                            let _ = self.look.save_to_desk(dir);
                        }
                    } else if self.wardrobe_open && self.wardrobe_rect.card.contains(x, y) {
                        // Consume clicks inside the wardrobe card so they never open the chat box.
                    } else if self.bubble_rect.contains(x, y) && !self.thinking {
                        self.advance_bubble();
                    } else if self.input.open && !self.input_rect.contains(x, y) {
                        self.toggle_input(false);
                    } else if self.sprite_rect.contains(x, y) {
                        self.toggle_input(!self.input.open);
                    }
                }
                self.render_frame();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && self.input.open => {
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) => self.toggle_input(false),
                    Key::Named(NamedKey::Backspace) => self.input.backspace(),
                    Key::Named(NamedKey::Enter) => {
                        if let Some(prompt) = self.input.take_submit() {
                            self.toggle_input(false);
                            self.send_prompt(prompt);
                        } else {
                            self.toggle_input(false);
                        }
                    }
                    _ => {
                        if let Some(t) = &event.text {
                            self.input.push_str(t);
                        }
                    }
                }
                self.render_frame();
            }
            WindowEvent::Focused(false) if self.input.open => {
                self.toggle_input(false);
                self.render_frame();
            }
            WindowEvent::RedrawRequested => self.render_frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.tick();
        let wait = if self.hidden {
            Duration::from_millis(500)
        } else if self.mood.is_animating() || self.thinking || self.input.open {
            Duration::from_millis(33)
        } else if self.mood.is_away() {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(120)
        };
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + wait));
    }
}

fn dump_preview(out_path: &str) -> Result<(), String> {
    let main_dir = status::find_main_data_dir();
    let mut assets = SpriteAssets::load(main_dir.as_deref());
    let look = WardrobeLook::load(main_dir.as_deref());
    let mut fonts = FontCache::load(14.0).ok_or("No UI font")?;
    let events = [("Calm", "calm"), ("Done / Clap", "done"), ("Talking", "talking"), ("Sleepy", "idle"), ("Giggle", "giggle"), ("Worried", "failed")];
    let (cw, ch) = (420u32, 440u32);
    let sprite_w = 345.0 * (SPRITE_W as f32 / SPRITE_H as f32);
    let sx = cw as f32 - sprite_w - 10.0;
    let sy = ch as f32 - 345.0;
    let mut sheet = Pixmap::new(cw * 3, ch * 2).ok_or("OOM")?;
    sheet.fill(tiny_skia::Color::from_rgba8(14, 14, 16, 255));
    for (idx, (label, ev)) in events.iter().enumerate() {
        let mut cell = Pixmap::new(cw, ch).ok_or("OOM")?;
        let mut m = MoodMachine::new();
        m.apply_event(ev);
        for _ in 0..4 {
            m.update(0.25, 0.0, false);
        }
        let pose = m.pose(200.0, false);
        assets.draw(&mut cell, &pose, &look, sx, sy, 345.0, 1.0);
        fonts.draw_text(&mut cell, label, 14.0, 12.0, tiny_skia::Color::from_rgba8(255, 246, 1, 255), true, 220.0);
        if idx == 2 {
            let b = BubbleState { header: "REMA · CLAUDE".into(), text: "Ready on the right side whenever you need me.".into(), is_error: false, is_reply: false, ttl: 5.0, rest: Vec::new() };
            bubble::draw_bubble(&mut cell, &mut fonts, &b, 1.0, 248.0, 44.0);
            let inp = InputBox { open: true, text: "organize drops".into(), blink_time: 0.0 };
            bubble::draw_input(&mut cell, &mut fonts, &inp, 1.0, cw as f32, ch as f32);
        }
        let col = (idx % 3) as i32 * cw as i32;
        let row = (idx / 3) as i32 * ch as i32;
        sheet.draw_pixmap(col, row, cell.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    }
    sheet.save_png(out_path).map_err(|e| e.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, path] = args.as_slice()
        && flag == "--dump-preview"
    {
        if let Err(e) = dump_preview(path) {
            eprintln!("Preview failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    let Ok(el) = EventLoop::<AppEvent>::with_user_event().build() else { return };
    let proxy = el.create_proxy();
    let wake_proxy = proxy.clone();
    if !win::single_instance(move || { let _ = wake_proxy.send_event(AppEvent::Wake); }) {
        return;
    }
    let hk_proxy = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |e| { let _ = hk_proxy.send_event(AppEvent::Hotkey(e)); }));

    let tray_proxy = proxy.clone();
    tray::start(move |a| { let _ = tray_proxy.send_event(AppEvent::Tray(a)); });

    let main_dir = status::find_main_data_dir();
    let assets = SpriteAssets::load(main_dir.as_deref());
    let look = WardrobeLook::load(main_dir.as_deref());
    let watcher = main_dir.clone().map(StatusWatcher::new);
    let _ = channel::<()>();

    let mut app = RemaApp {
        proxy,
        window: None,
        shown: false,
        hidden: false,
        fonts: None,
        assets,
        look,
        main_dir,
        mood: MoodMachine::new(),
        watcher,
        zwake_exe: status::find_zwake_exe(),
        hotkeys: None,
        hotkey_id: None,
        bubble: Some(BubbleState {
            header: "REMA".into(),
            text: "Ready on your desk. Click me or press Alt+R to talk.".into(),
            is_error: false,
            is_reply: false,
            ttl: 5.0, rest: Vec::new(),
        }),
        input: InputBox::default(),
        wardrobe_open: false,
        thinking: false,
        sprite_rect: Rect::default(),
        bubble_rect: Rect::default(),
        input_rect: Rect::default(),
        wardrobe_rect: WardrobeRects::default(),
        cursor: (0.0, 0.0),
        last_frame: Instant::now(),
    };
    let _ = el.run_app(&mut app);
    tray::remove();
}

fn wardrobe_arrow_hit(rects: &WardrobeRects, x: f32, y: f32) -> Option<(usize, i32)> {
    for (row, (prev, next)) in rects.rows.iter().enumerate() {
        if prev.contains(x, y) {
            return Some((row, -1));
        }
        if next.contains(x, y) {
            return Some((row, 1));
        }
    }
    None
}

/// Skip status-file updates while waiting on Zwake or showing any page of a reply so neither text nor talking animation is cut off.
fn apply_status_event(ev: &StatusEvent, thinking: bool, bubble: &mut Option<BubbleState>, mood: &mut MoodMachine) -> bool {
    if thinking || bubble.as_ref().is_some_and(|b| b.is_reply) {
        return false;
    }
    mood.apply_event(&ev.event);
    if !ev.message.is_empty() {
        *bubble = Some(BubbleState {
            header: "REMA".into(),
            text: ev.message.clone(),
            is_error: ev.event == "failed",
            is_reply: false,
            ttl: 5.0,
            rest: Vec::new(),
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_event_skips_active_reply_pages_and_animation() {
        let mut mood = MoodMachine::new();
        mood.speak(4.0);
        let mut bubble = Some(BubbleState {
            header: "REMA · CLAUDE".into(),
            text: "Page one".into(),
            is_error: false,
            is_reply: true,
            ttl: 3.0,
            rest: vec!["Page two".into()],
        });
        let ev = StatusEvent {
            event: "done".into(),
            source: "claude".into(),
            message: "claude finished".into(),
            updated_at: 10,
        };

        assert!(!apply_status_event(&ev, false, &mut bubble, &mut mood));
        assert_eq!(bubble.as_ref().unwrap().text, "Page one");
        assert_eq!(mood.pose(200.0, false).mood, mood::FaceMood::Talking);

        // Even after advancing to page 2, status updates must still stay blocked.
        let b = bubble.as_mut().unwrap();
        b.text = b.rest.remove(0);
        assert!(!apply_status_event(&ev, false, &mut bubble, &mut mood));
        assert_eq!(bubble.as_ref().unwrap().text, "Page two");

        // Once the reply closes, status updates apply normally.
        bubble = None;
        assert!(apply_status_event(&ev, false, &mut bubble, &mut mood));
        assert_eq!(bubble.as_ref().unwrap().header, "REMA");
        assert_eq!(bubble.as_ref().unwrap().text, "claude finished");
        assert_eq!(mood.pose(200.0, false).mood, mood::FaceMood::Happy);
    }

    #[test]
    fn wardrobe_arrow_clicks_hit_all_five_rows_and_toggle_body() {
        let Some(mut fonts) = FontCache::load(14.0) else { return };
        let mut pm = Pixmap::new(430, 480).unwrap();
        let mut look = WardrobeLook::default();
        let rects = bubble::draw_wardrobe(&mut pm, &mut fonts, &look, 1.0, 480.0);

        for (idx, (prev, next)) in rects.rows.iter().enumerate() {
            assert_eq!(wardrobe_arrow_hit(&rects, prev.x + 2.0, prev.y + 2.0), Some((idx, -1)));
            assert_eq!(wardrobe_arrow_hit(&rects, next.x + 2.0, next.y + 2.0), Some((idx, 1)));
        }
        assert_eq!(wardrobe_arrow_hit(&rects, rects.close.x + 2.0, rects.close.y + 2.0), None);

        let (row, delta) = wardrobe_arrow_hit(&rects, rects.rows[0].1.x + 2.0, rects.rows[0].1.y + 2.0).unwrap();
        look.cycle(row, delta);
        assert_eq!(look.row_label(0), "Bare");
        look.cycle(row, delta);
        assert_eq!(look.row_label(0), "Clothed");
    }

    #[test]
    fn long_reply_advances_page_by_page_to_the_end() {
        let Some(mut fonts) = FontCache::load(14.0) else { return };
        let mut text = "Opening line. ".to_string();
        text.push_str(&"Middle sentence for pagination test. ".repeat(24));
        text.push_str("LastWordHere.");
        let mut pages = bubble::paginate(&mut fonts, &text, 196.0);
        let total = pages.len();
        assert!(total >= 6);

        let first = pages.remove(0);
        let mut bubble = Some(BubbleState { header: "REMA · CLAUDE".into(), text: first, is_error: false, is_reply: true, ttl: 2.0, rest: pages });
        let mut seen = Vec::new();
        while let Some(b) = &mut bubble {
            seen.push(b.text.clone());
            if b.rest.is_empty() {
                bubble = None;
            } else {
                b.text = b.rest.remove(0);
            }
        }
        assert_eq!(seen.len(), total);
        assert!(seen.last().unwrap().contains("LastWordHere."));
    }
}
