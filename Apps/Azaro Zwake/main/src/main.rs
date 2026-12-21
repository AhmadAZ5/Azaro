// Azaro Zwake Main: standalone interactive room of operations outside the terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod board;
mod draw;
mod font;
mod platform;
mod state;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use draw::{HitAction, HitMap};
use state::{BoardTab, InlineDraft, MainState};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

const FONT_PX: f32 = 15.0;
const TITLE: &str = "Azaro Zwake Main";

#[derive(Debug)]
enum AppEvent {
    Wake,
}

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fonts: font::Fonts,
    state: MainState,
    hits: HitMap,
    mods: ModifiersState,
    mouse: PhysicalPosition<f64>,
    dirty: bool,
    surface_size: (u32, u32),
    last_frame: Instant,
}

impl App {
    fn redraw(&mut self) {
        self.dirty = true;
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn draw_now(&mut self) {
        let Some(w) = self.window.clone() else { return };
        let px = w.inner_size();
        let (Some(bw), Some(bh)) = (NonZeroU32::new(px.width), NonZeroU32::new(px.height)) else { return };
        let Some(surface) = self.surface.as_mut() else { return };
        if self.surface_size != (px.width, px.height) {
            if surface.resize(bw, bh).is_err() {
                return;
            }
            self.surface_size = (px.width, px.height);
        }
        let Ok(mut buffer) = surface.buffer_mut() else { return };
        self.hits = draw::render(
            &mut buffer,
            px.width as usize,
            px.height as usize,
            &mut self.fonts,
            &mut self.state,
            (self.mouse.x as i32, self.mouse.y as i32),
        );
        let _ = buffer.present();
        self.dirty = false;
    }

    fn handle_action(&mut self, action: HitAction) {
        match action {
            HitAction::AdvanceIntro => {
                self.state.intro.advance();
            }
            HitAction::TimerToggle => {
                self.state.timer.toggle();
                self.state.status_line = if self.state.timer.running { "Timer running".into() } else { "Timer paused".into() };
            }
            HitAction::TimerReset => {
                self.state.timer.reset();
                self.state.status_line = "Timer reset".into();
            }
            HitAction::TimerPreset(m) => {
                self.state.timer.set_minutes(m);
                self.state.status_line = format!("Timer set to {m}m");
            }
            HitAction::SyncCal => self.state.sync_calendars(),
            HitAction::StopActive => self.state.stop_active(),
            HitAction::SendInput => self.state.send_input(),
            HitAction::GateAllow => self.state.answer_gate_bool(true),
            HitAction::GateDeny => self.state.answer_gate_bool(false),
            HitAction::ToggleMenu => self.state.menu_open = !self.state.menu_open,
            HitAction::Noop => {}
            HitAction::PlanYes => self.state.plan_answer(true),
            HitAction::PlanNo => self.state.plan_answer(false),
            HitAction::WelcomeDone => self.state.finish_welcome(),
            HitAction::SelectTab(tab) => {
                self.state.tab = tab;
                self.state.refresh_cards();
                self.state.board_scroll = 0;
                self.state.menu_open = true;
            }
            HitAction::PickTheme(i) => self.state.pick_theme(i),
            HitAction::PrevMonth => self.state.prev_month(),
            HitAction::NextMonth => self.state.next_month(),
            HitAction::SelectDay(day) => self.state.select_day(day),
            HitAction::StartInline(kind) => self.state.draft = Some(InlineDraft { kind, text: String::new() }),
            HitAction::SubmitInline => self.state.submit_draft(),
            HitAction::CancelInline => self.state.draft = None,
            HitAction::TogglePlan(i) => self.state.toggle_plan(i),
            HitAction::DeletePlan(i) => self.state.delete_plan(i),
            HitAction::ToggleWeek(i) => self.state.toggle_week(i),
            HitAction::DeleteWeek(i) => self.state.delete_week(i),
            HitAction::DeleteEvent(i) => self.state.delete_event(i),
            HitAction::CycleTask(i) => self.state.cycle_task(i),
            HitAction::DeleteTask(i) => self.state.delete_task(i),
            HitAction::ToggleReminder(i) => self.state.toggle_reminder(i),
            HitAction::DeleteReminder(i) => self.state.delete_reminder(i),
            HitAction::ToggleStudy(i) => self.state.toggle_study(i),
            HitAction::DeleteStudy(i) => self.state.delete_study(i),
            HitAction::OpenRoom(i) => self.state.open_room_in_terminal(i),
            HitAction::DelegateRoom(i) => {
                self.state.draft = Some(InlineDraft { kind: state::InlineKind::DelegateRoom(i), text: String::new() });
            }
            HitAction::DeleteRoom(i) => self.state.delete_room(i),
            HitAction::OpenDropFolder => platform::open_folder(&self.state.workspace.join("DropPoint")),
            HitAction::AskDeskPreset(prompt) => self.state.send_to_desk(&prompt),
        }
        self.redraw();
    }

    fn handle_key(&mut self, key: &winit::event::KeyEvent) {
        if self.state.intro.active() {
            if apply_intro_key(&mut self.state, &key.logical_key) {
                self.redraw();
            }
            return;
        }
        if self.state.welcome {
            if matches!(&key.logical_key, Key::Named(NamedKey::Enter | NamedKey::Space | NamedKey::Escape)) {
                self.state.finish_welcome();
                self.redraw();
            }
            return;
        }
        let ctrl = self.mods.control_key();
        let shift = self.mods.shift_key();
        if ctrl && matches!(&key.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v")) {
            if let Some(clip) = platform::get_clipboard() {
                let clean = clip.replace("\r\n", "\n");
                if let Some(d) = self.state.draft.as_mut() {
                    d.text.push_str(&clean.replace('\n', " "));
                } else {
                    self.state.input.push_str(&clean);
                }
                self.redraw();
            }
            return;
        }
        if ctrl && matches!(&key.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("c")) {
            let text = if let Some(d) = &self.state.draft {
                d.text.clone()
            } else if !self.state.input.is_empty() {
                self.state.input.clone()
            } else {
                self.state.chat.last().map(|m| m.text.clone()).unwrap_or_default()
            };
            if !text.is_empty() {
                platform::set_clipboard(&text);
                self.state.status_line = "Copied to clipboard".into();
                self.redraw();
            }
            return;
        }

        match &key.logical_key {
            Key::Named(NamedKey::Escape) => {
                if self.state.menu_open {
                    self.state.menu_open = false;
                } else if self.state.draft.is_some() {
                    self.state.draft = None;
                } else {
                    self.state.stop_active();
                }
            }
            Key::Named(NamedKey::F1) => self.handle_action(HitAction::SelectTab(BoardTab::Today)),
            Key::Named(NamedKey::F2) => self.handle_action(HitAction::SelectTab(BoardTab::Tasks)),
            Key::Named(NamedKey::F3) => self.handle_action(HitAction::SelectTab(BoardTab::Study)),
            Key::Named(NamedKey::F4) => self.handle_action(HitAction::SelectTab(BoardTab::Rooms)),
            Key::Named(NamedKey::F5) => self.handle_action(HitAction::SelectTab(BoardTab::Ops)),
            Key::Named(NamedKey::F6) => self.handle_action(HitAction::SelectTab(BoardTab::More)),
            Key::Named(NamedKey::Enter) => {
                if self.state.draft.is_some() {
                    self.state.submit_draft();
                } else if shift {
                    self.state.input.push('\n');
                } else {
                    self.state.send_input();
                }
            }
            Key::Named(NamedKey::Backspace) => {
                if let Some(d) = self.state.draft.as_mut() {
                    d.text.pop();
                } else {
                    self.state.input.pop();
                }
            }
            Key::Named(NamedKey::Space) => {
                if let Some(d) = self.state.draft.as_mut() {
                    d.text.push(' ');
                } else {
                    self.state.input.push(' ');
                }
            }
            Key::Character(s) if !ctrl => {
                if let Some(d) = self.state.draft.as_mut() {
                    d.text.push_str(s.as_str());
                } else {
                    self.state.input.push_str(s.as_str());
                }
            }
            _ => return,
        }
        self.redraw();
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(TITLE)
            .with_inner_size(LogicalSize::new(1180.0, 760.0))
            .with_min_inner_size(LogicalSize::new(760.0, 520.0));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Icon 1 is the Zwake logo (docs/icon/azaro-zwake.ico), embedded by build.rs
            attrs
                .with_window_icon(Icon::from_resource(1, None).ok())
                .with_taskbar_icon(Icon::from_resource(1, None).ok())
        };
        #[cfg(not(windows))]
        let attrs = {
            let png = include_bytes!("../../docs/icon/azaro-zwake-48.png");
            let icon = tiny_skia::Pixmap::decode_png(png)
                .ok()
                .and_then(|p| winit::window::Icon::from_rgba(p.data().to_vec(), p.width(), p.height()).ok());
            attrs.with_window_icon(icon)
        };
        let Ok(win) = el.create_window(attrs).map(Rc::new) else {
            return el.exit();
        };
        let ctx = match softbuffer::Context::new(win.clone()) {
            Ok(c) => c,
            Err(_) => return el.exit(),
        };
        let surf = match softbuffer::Surface::new(&ctx, win.clone()) {
            Ok(s) => s,
            Err(_) => return el.exit(),
        };
        self.window = Some(win);
        self.surface = Some(surf);
        self.redraw();
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Wake => {
                if self.state.drain_messages() {
                    self.redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;

        let mut changed = self.state.drain_messages();
        if self.state.tick_timer() {
            changed = true;
        }
        if self.state.intro.active() {
            self.state.intro.tick(dt);
            changed = true;
            el.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(33)));
        } else if self.state.timer.running {
            changed = true;
            el.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_secs(1)));
        } else {
            el.set_control_flow(ControlFlow::Wait);
        }
        if changed || self.dirty {
            self.redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => {
                self.state.stop_active();
                el.exit();
            }
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::RedrawRequested => {
                self.state.drain_messages();
                self.draw_now();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => self.handle_key(&event),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = position;
                self.redraw();
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                if self.state.intro.active() {
                    if self.state.intro.advance() {
                        self.redraw();
                    }
                    return;
                }
                let (mx, my) = (self.mouse.x as i32, self.mouse.y as i32);
                if let Some(act) = self.hits.hit(mx, my) {
                    self.handle_action(act);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.state.intro.active() {
                    return;
                }
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y * 2.0) as i32,
                    MouseScrollDelta::PixelDelta(p) => (p.y / self.fonts.line_h as f64) as i32,
                };
                let (mx, my) = (self.mouse.x as i32, self.mouse.y as i32);
                if self.hits.chat_rect.contains(mx, my) {
                    if lines > 0 {
                        self.state.chat_scroll = self.state.chat_scroll.saturating_add(lines as usize);
                    } else {
                        self.state.chat_scroll = self.state.chat_scroll.saturating_sub((-lines) as usize);
                    }
                    self.redraw();
                } else if self.hits.board_rect.contains(mx, my) {
                    if lines < 0 {
                        self.state.board_scroll = self.state.board_scroll.saturating_add((-lines) as usize);
                    } else {
                        self.state.board_scroll = self.state.board_scroll.saturating_sub(lines as usize);
                    }
                    self.redraw();
                }
            }
            WindowEvent::DroppedFile(path) => {
                self.state.drop_file(&path);
                self.redraw();
            }
            _ => {}
        }
    }
}

fn main() {
    let Some(fonts) = font::Fonts::load(FONT_PX) else {
        eprintln!("No UI font found (Segoe UI or DejaVu Sans)");
        return;
    };
    let el = match EventLoop::<AppEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => return eprintln!("Cannot start event loop: {e}"),
    };
    let proxy = el.create_proxy();
    let wake_cb = Arc::new(move || {
        let _ = proxy.send_event(AppEvent::Wake);
    });
    let state = MainState::open(wake_cb);
    let mut app = App {
        window: None,
        surface: None,
        fonts,
        state,
        hits: HitMap::default(),
        mods: ModifiersState::empty(),
        mouse: PhysicalPosition::new(0.0, 0.0),
        dirty: true,
        surface_size: (0, 0),
        last_frame: Instant::now(),
    };
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("{e}");
    }
}

fn apply_intro_key(state: &mut MainState, key: &Key) -> bool {
    if !state.intro.active() {
        return false;
    }
    match key {
        Key::Named(NamedKey::Enter | NamedKey::Space | NamedKey::Escape) => state.intro.advance(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intro_keys_finish_rise_then_enter_without_leaking_to_chat() {
        let tmp = std::env::temp_dir().join(format!("azaro-main-intro-key-{}", std::process::id()));
        let data = tmp.join("data");
        let ws = data.join("main").join("workspace");
        let mut s = MainState::with_paths(data, ws, None, None, true, Arc::new(|| {}));

        assert!(s.intro.active());
        assert!(!apply_intro_key(&mut s, &Key::Character("a".into())));
        assert!(s.input.is_empty());
        assert!(s.intro.active());

        // First Enter completes rise; second Enter opens desk
        assert!(apply_intro_key(&mut s, &Key::Named(NamedKey::Enter)));
        assert_eq!(s.intro.rise, 1.0);
        assert!(s.intro.active());
        assert!(apply_intro_key(&mut s, &Key::Named(NamedKey::Enter)));
        assert!(!s.intro.active());
        assert!(s.input.is_empty());
    }
}
