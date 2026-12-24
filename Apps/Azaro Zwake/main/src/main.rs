// Azaro Zwake Main: a small window that shows a local page, and the Rust side it talks to.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod board;
mod actions;
mod brain;
mod night;
mod commands;
mod limits;
mod link_phone;
mod stats;
mod usage;
mod page;
mod phone;
mod proof;
mod platform;
mod speak;
mod state;
mod update;

use page::{Cmd, Pusher};
use state::MainState;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder};
use wry::http::{Request, Response};
use wry::{DragDropEvent, NewWindowResponse, WebContext, WebView, WebViewBuilder};

const TITLE: &str = "Azaro Zwake";
/// Streamed words are collected this long before the page gets them
const PUSH_EVERY: Duration = Duration::from_millis(33);
const PING_EVERY: Duration = Duration::from_secs(5);
/// A quit gives taskkill time to end the programs before this process goes away
const QUIT_GRACE: Duration = Duration::from_millis(1500);

enum Ui {
    Wake,
    Tick,
    Show,
    Page(String),
    Dragging(bool),
    Dropped(Vec<PathBuf>),
    Phone(azaro_zwake::web::RemoteAction),
}

#[derive(Default)]
struct Args {
    data: Option<PathBuf>,
    /// No model is ever started, for tests and screenshots
    offline: bool,
    self_check: Option<PathBuf>,
}

fn args() -> Args {
    let mut out = Args::default();
    let mut rest = std::env::args_os().skip(1);
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--data") => out.data = rest.next().map(PathBuf::from),
            Some("--offline") => out.offline = true,
            // after --self-check: the same test with real agents
            Some("--live") => out.offline = false,
            Some("--self-check") => {
                out.self_check = rest.next().map(PathBuf::from);
                out.offline = true;
            }
            _ => {}
        }
    }
    out
}

/// Sessions read the file's time. Windows keeps the old time when an empty file is written empty again, so it gets content
fn beat(ping: &std::path::Path) {
    let _ = fs::write(ping, state::unix_now().to_string());
}

/// Touches main.ping from its own thread: sessions count a silent Zwake Main as dead, and a window nobody moves draws nothing
fn start_heartbeat(ping: PathBuf, show: PathBuf, proxy: EventLoopProxy<Ui>) {
    std::thread::spawn(move || {
        let mut pinged: Option<Instant> = None;
        for half_second in 0u64.. {
            if pinged.is_none_or(|at| at.elapsed() >= PING_EVERY) {
                beat(&ping);
                pinged = Some(Instant::now());
            }
            if fs::remove_file(&show).is_ok() && proxy.send_event(Ui::Show).is_err() {
                return;
            }
            if half_second % 2 == 0 && proxy.send_event(Ui::Tick).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// True when another Zwake Main already has this data folder and was asked to come to the front
fn handed_over(lock: &fs::File, show: &std::path::Path) -> bool {
    if lock.try_lock().is_ok() {
        return false;
    }
    platform::let_others_take_focus();
    let _ = fs::write(show, "");
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if !show.exists() {
            return true;
        }
    }
    platform::say_error("Azaro Zwake is already open but does not answer. Close it in Task Manager, then open it again.");
    true
}

fn build_window(el: &tao::event_loop::EventLoop<Ui>) -> Result<Window, String> {
    let builder = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(1180.0, 760.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0))
        // shown when the page is drawn, so there is no white flash
        .with_visible(false);
    #[cfg(windows)]
    let builder = {
        use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows};
        // icon 1 is Zwake's glyph, put in the exe by build.rs
        let icon = tao::window::Icon::from_resource(1, None).ok();
        builder.with_window_icon(icon.clone()).with_taskbar_icon(icon)
    };
    builder.build(el).map_err(|e| e.to_string())
}

fn build_page(window: &Window, context: &mut WebContext, proxy: &EventLoopProxy<Ui>, background: u32) -> Result<WebView, String> {
    let (ipc, drag) = (proxy.clone(), proxy.clone());
    let builder = WebViewBuilder::new_with_web_context(context)
        .with_custom_protocol("zwake".into(), |_, request: Request<Vec<u8>>| {
            let (status, kind, body) = page::asset(request.uri().path()).map_or((404, "text/plain", &b""[..]), |(kind, body)| (200, kind, body));
            Response::builder().status(status).header("Content-Type", kind).header("Content-Security-Policy", page::POLICY).body(body.into()).unwrap_or_default()
        })
        .with_url("zwake://localhost/")
        .with_navigation_handler(|url| page::is_own_page(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_ipc_handler(move |request| {
            if page::is_own_page(&request.uri().to_string()) {
                let _ = ipc.send_event(Ui::Page(request.into_body()));
            }
        })
        .with_drag_drop_handler(move |event| {
            let _ = match event {
                DragDropEvent::Enter { .. } => drag.send_event(Ui::Dragging(true)),
                DragDropEvent::Leave => drag.send_event(Ui::Dragging(false)),
                DragDropEvent::Drop { paths, .. } => drag.send_event(Ui::Dropped(paths)),
                _ => Ok(()),
            };
            true
        })
        .with_background_color(((background >> 16) as u8, (background >> 8) as u8, background as u8, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_hotkeys_zoom(true);
    #[cfg(windows)]
    let builder = wry::WebViewBuilderExtWindows::with_browser_accelerator_keys(builder, false);
    #[cfg(not(target_os = "linux"))]
    return builder.build(window).map_err(|e| e.to_string());
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().ok_or("no window box")?).map_err(|e| e.to_string())
    }
}

/// When this exe was last written, a later time means an update was installed over it
fn built(exe: &std::path::Path) -> Option<std::time::SystemTime> {
    fs::metadata(exe).and_then(|m| m.modified()).ok()
}

/// Starts the newly installed exe in this one's place
fn restart(exe: &std::path::Path, lock: &std::io::Result<fs::File>) -> bool {
    // the new one must find the lock free, or it hands over to this dying one
    if let Ok(lock) = lock {
        let _ = lock.unlock();
    }
    azaro_zwake::link::new_hidden(exe).args(std::env::args_os().skip(1)).spawn().is_ok()
}

fn main() {
    let exe = std::env::current_exe().unwrap_or_default();
    let started_as = built(&exe);
    let args = args();
    let data = args.data.clone().or_else(|| state::resolve_data_folder().ok()).unwrap_or_else(|| PathBuf::from("azaro-zwake-data"));
    let main_dir = data.join("main");
    if let Err(e) = fs::create_dir_all(&main_dir) {
        return platform::say_error(&format!("Zwake can't write in {}: {e}", main_dir.display()));
    }
    let show = main_dir.join("show.request");
    // held until this process ends, Windows and Linux both let go of it by themselves after a crash
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(main_dir.join("window.lock"));
    if lock.as_ref().is_ok_and(|lock| handed_over(lock, &show)) {
        return;
    }

    let el = EventLoopBuilder::<Ui>::with_user_event().build();
    let proxy = el.create_proxy();
    let waker = proxy.clone();
    let mut state = MainState::open(data.clone(), args.offline, Arc::new(move || drop(waker.send_event(Ui::Wake))));
    // WebView2 would put this beside the exe, or on C. It belongs with the rest of the app's data
    let mut context = WebContext::new(Some(main_dir.join("webview")));
    let opened = build_window(&el).and_then(|window| {
        let webview = build_page(&window, &mut context, &proxy, state.theme().palette().bg)?;
        Ok((window, webview))
    });
    let (window, webview) = match opened {
        Ok(both) => both,
        Err(e) => return platform::say_error(&format!("Zwake could not open its window: {e}\n\nIt needs Microsoft WebView2, which comes with Windows 11.")),
    };
    #[cfg(windows)]
    platform::empty_title_bar(tao::platform::windows::WindowExtWindows::hwnd(&window));
    let back = proxy.clone();
    let forward = move |action| back.send_event(Ui::Phone(action)).is_ok();
    let mut phone = (!args.offline).then(|| phone::start(&data, &state.workspace, forward.clone())).flatten();
    phone::note(&mut state, phone.as_ref());
    start_heartbeat(data.join("main.ping"), show, proxy);

    let mut pusher = Pusher::default();
    let mut painted = String::new();
    let mut page_ready = false;
    let mut hidden = false;
    let mut quitting: Option<Instant> = None;
    let mut updating: Option<Instant> = None;
    let mut dirty = false;
    let mut last_push = Instant::now();
    let mut seen_gates = 0;
    let opened_at = Instant::now();

    el.run(move |event, _, flow| {
        let _keep = (&lock, &context);
        match event {
            Event::UserEvent(Ui::Wake) => {}
            Event::UserEvent(Ui::Tick) => {
                state.tick();
                state.phone.look();
                if let Some(phone) = &phone {
                    state.phone.seen = phone.seen();
                    phone.update(phone::snapshot(&state));
                }
                state.update_ready = state.update_ready || built(&exe).is_some_and(|now| Some(now) != started_as);
                dirty = true;
                // a page that can't start must still leave a window you can see and close
                if !page_ready && !hidden && opened_at.elapsed() > Duration::from_secs(4) {
                    window.set_visible(true);
                }
            }
            Event::UserEvent(Ui::Show) => {
                // opening it again is the moment to load an update, but never at the cost of running work
                if built(&exe).is_some_and(|now| Some(now) != started_as) {
                    if state.busy() {
                        state.status_line = "An update is ready. It loads once this work ends and you open Zwake again".into();
                    } else {
                        if restart(&exe, &lock) {
                            *flow = ControlFlow::Exit;
                            return;
                        }
                    }
                }
                hidden = false;
                quitting = None;
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
                dirty = true;
            }
            Event::UserEvent(Ui::Dragging(on)) => {
                let _ = webview.evaluate_script(&format!("zwake.dragging({on})"));
            }
            Event::UserEvent(Ui::Dropped(paths)) => {
                let _ = webview.evaluate_script("zwake.dragging(false)");
                if state.phone.aim {
                    link_phone::PhoneState::send_files(paths);
                } else {
                    state.drop_paths(paths);
                }
                dirty = true;
            }
            Event::UserEvent(Ui::Phone(action)) => {
                dirty = true;
                if let azaro_zwake::web::RemoteAction::Cmd { raw, reply } = action {
                    let done = phone::apply(&mut state, &raw);
                    if let Some(phone) = &phone {
                        phone.update(phone::snapshot(&state));
                    }
                    let _ = reply.send(done);
                }
            }
            Event::UserEvent(Ui::Page(raw)) => {
                dirty = true;
                match Cmd::parse(&raw) {
                    Some(Cmd::Ready) => {
                        pusher.forget();
                        page_ready = true;
                        window.set_visible(true);
                        let _ = webview.focus();
                        if args.self_check.is_some() {
                            let _ = webview.evaluate_script(include_str!("../ui/selfcheck.js"));
                        }
                    }
                    Some(Cmd::CheckUpdate) => {
                        // no server to ask: an update is a newer exe put where this one was started from
                        state.update_ready = state.update_ready || built(&exe).is_some_and(|now| Some(now) != started_as);
                        let _ = webview.evaluate_script(&format!("zwake.checked({})", state.update_ready));
                    }
                    Some(Cmd::Update) if updating.is_none() => {
                        if !state.busy() {
                            updating = Some(Instant::now());
                        } else {
                            match state.drop_off_and_stop() {
                                Ok(()) => updating = Some(Instant::now()),
                                Err(why) => state.status_line = why,
                            }
                        }
                    }
                    Some(Cmd::Quit) => {
                        state.stop_everything();
                        hidden = true;
                        window.set_visible(false);
                        quitting = Some(Instant::now());
                    }
                    Some(Cmd::Check(result)) => {
                        if let Some(out) = &args.self_check {
                            check_step(&mut state, &result, out);
                        }
                    }
                    Some(cmd) => {
                        let sent = if let Cmd::Send { cid, .. } = &cmd { Some(*cid) } else { None };
                        page::apply(&mut state, cmd);
                        if let Some(cid) = sent {
                            // the page showed the message before we knew it, now ours takes its place
                            let changes = pusher.changes(&state).unwrap_or_else(|| "{}".into());
                            let _ = webview.evaluate_script(&format!("zwake.took({cid},{changes})"));
                        }
                    }
                    None => {}
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // work goes on without the window. Opening the app again brings it back
                hidden = true;
                window.set_visible(false);
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {}
            _ => return,
        }
        if let Some(on) = state.phone.want.take()
            && !args.offline
        {
            // remembered, and shared with /remote in Zwake Code
            let saved = if on { fs::write(data.join("remote.txt"), "lan") } else { fs::remove_file(data.join("remote.txt")) };
            phone = None;
            if on {
                phone = phone::start(&data, &state.workspace, forward.clone());
                if phone.is_none() || saved.is_err() {
                    state.status_line = "The phone link could not start".into();
                }
            }
            phone::note(&mut state, phone.as_ref());
            dirty = true;
        }
        dirty |= state.drain_messages();
        // the stopped programs get a moment to die, and one that will not is not waited for
        if updating.is_some_and(|at| at.elapsed() >= QUIT_GRACE && (!state.busy() || at.elapsed() >= QUIT_GRACE * 10)) {
            updating = None;
            if restart(&exe, &lock) {
                *flow = ControlFlow::Exit;
                return;
            }
            state.status_line = "The new version would not start".into();
        }
        if state.gates.len() > seen_gates {
            platform::chime();
        }
        if state.gates.len() > seen_gates && hidden && quitting.is_none() {
            hidden = false;
            window.set_visible(true);
            window.set_focus();
        }
        seen_gates = state.gates.len();
        if hidden && !state.busy() && (quitting.is_some() || !state.night_pending()) && quitting.is_none_or(|at| at.elapsed() >= QUIT_GRACE) {
            *flow = ControlFlow::Exit;
            return;
        }
        *flow = ControlFlow::Wait;
        if !dirty || !page_ready || hidden {
            return;
        }
        if last_push.elapsed() < PUSH_EVERY {
            *flow = ControlFlow::WaitUntil(last_push + PUSH_EVERY);
            return;
        }
        dirty = false;
        last_push = Instant::now();
        #[cfg(windows)]
        if painted != state.theme().name {
            use tao::platform::windows::WindowExtWindows;
            painted = state.theme().name.into();
            let p = state.theme().palette();
            platform::paint_title_bar(window.hwnd(), p.bg, p.bg >> 16 > 0x80);
        }
        if let Some(changes) = pusher.changes(&state) {
            let _ = webview.evaluate_script(&format!("zwake.receive({changes})"));
        }
        if !state.status_line.is_empty() {
            let text = serde_json::Value::from(std::mem::take(&mut state.status_line));
            let _ = webview.evaluate_script(&format!("zwake.notice({text})"));
        }
    });
}

/// The self check drives the real page and asks Rust for the parts a model would do. The last step writes what both sides saw
fn check_step(state: &mut MainState, result: &serde_json::Value, out: &std::path::Path) {
    match result["step"].as_str() {
        Some("reply") => {
            let turn = state.desk_turn.as_ref().map_or(0, |t| t.id);
            let reply = result["text"].as_str().unwrap_or("").to_string();
            let _ = state.tx.send(state::AppMsg::DeskTurnDone { turn, reply: Ok(reply) });
        }
        Some("done") => {
            let rust = serde_json::json!({
                "chat": state.chat.iter().map(|m| m.text.clone()).collect::<Vec<_>>(),
                "jobs": state.room_jobs.len(), "finished": state.finished.iter().map(|j| j.state).collect::<Vec<_>>(),
                "tasks": state.desk.tasks.iter().map(|t| t.text.clone()).collect::<Vec<_>>(), "theme": state.theme().name,
            });
            let _ = fs::write(out, serde_json::to_string_pretty(&serde_json::json!({"page": result, "rust": rust})).unwrap_or_default());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_beat_moves_the_time_sessions_look_at() {
        let ping = std::env::current_exe().unwrap().with_file_name(format!("main-{}.ping", std::process::id()));
        // what an older Zwake Main left behind
        fs::write(&ping, "").unwrap();
        for _ in 0..2 {
            let before = fs::metadata(&ping).unwrap().modified().unwrap();
            std::thread::sleep(Duration::from_millis(50));
            beat(&ping);
            assert!(fs::metadata(&ping).unwrap().modified().unwrap() > before);
        }
        let _ = fs::remove_file(ping);
    }
}
