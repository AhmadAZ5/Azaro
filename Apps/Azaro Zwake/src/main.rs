// Azaro Zwake: your AI team in the terminal you are in, nothing risky without a yes
// zwake                     opens HQ here
// zwake main                opens the main office desk
// zwake --folder <path>     the right click entry uses this
use azaro_zwake::{app::App, desk, hq, link, store, team};
use link::Msg;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::crossterm::terminal::SetTitle;
use std::io::{BufRead, IsTerminal, Result};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

fn trusted(folder: &std::path::Path, data: &std::path::Path) -> bool {
    let Some(question) = store::trust_question(folder, data) else {
        return true;
    };
    println!("{question}");
    let mut answer = String::new();
    let _ = std::io::stdin().lock().read_line(&mut answer);
    matches!(answer.trim(), "y" | "yes")
}

const RISE: Duration = Duration::from_secs(4);

/// The title screen, waits for enter like a game. false means Ctrl+C
fn intro(terminal: &mut DefaultTerminal) -> Result<bool> {
    let started = Instant::now();
    let mut skipped = false;
    loop {
        let time = started.elapsed().as_secs_f32();
        let rise = if skipped { 1.0 } else { (time / RISE.as_secs_f32()).min(1.0) };
        terminal.draw(|f| hq::splash(f, rise, time))?;
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(false),
                KeyCode::Enter if rise >= 1.0 => return Ok(true),
                // enter during the rise only finishes it, so the screen is never skipped by accident
                KeyCode::Enter => skipped = true,
                _ => {}
            },
            _ => {}
        }
    }
}

/// Windows delivers a paste as plain key presses, so a pasted Enter or Tab is told apart by its speed:
/// no hand presses the next key within 15 ms, or this one within 5 ms of the last
fn read_keys(tx: Sender<Msg>) {
    let mut last = Instant::now();
    let mut waiting = None;
    loop {
        let Some(event) = waiting.take().map_or_else(|| event::read().ok(), Some) else { return };
        let message = match event {
            // Windows reports releases too, counting them would type everything twice
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                let quick = last.elapsed() < Duration::from_millis(5);
                let mut message = Msg::Key(key);
                if matches!(key.code, KeyCode::Enter | KeyCode::Tab) {
                    while waiting.is_none() && event::poll(Duration::from_millis(15)).unwrap_or(false) {
                        let Ok(next) = event::read() else { return };
                        if !matches!(&next, Event::Key(k) if k.kind != KeyEventKind::Press) && !matches!(next, Event::Mouse(_)) {
                            waiting = Some(next);
                        }
                    }
                    if quick || matches!(waiting, Some(Event::Key(_))) {
                        message = Msg::Paste(if key.code == KeyCode::Tab { "    ".into() } else { "\n".into() });
                    }
                }
                last = Instant::now();
                message
            }
            // Linux terminals hand over the whole paste at once
            Event::Paste(text) => Msg::Paste(text),
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => Msg::Click(mouse.column, mouse.row),
                // Azaro Terminal sends only the press and the let go, others every move too
                MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left) => Msg::Drag(mouse.column, mouse.row),
                MouseEventKind::ScrollUp => Msg::Wheel(true),
                MouseEventKind::ScrollDown => Msg::Wheel(false),
                _ => continue,
            },
            Event::Resize(..) => Msg::Redraw,
            _ => continue,
        };
        if tx.send(message).is_err() {
            return;
        }
    }
}

/// Clicks and the wheel come to Zwake, Shift + drag stays with the terminal
fn mouse(on: bool) {
    let mut out = std::io::stdout();
    let _ = if on { ratatui::crossterm::execute!(out, event::EnableMouseCapture) } else { ratatui::crossterm::execute!(out, event::DisableMouseCapture) };
}

fn set_title(title: &str) {
    let _ = ratatui::crossterm::execute!(std::io::stdout(), SetTitle(title));
}

fn run(terminal: &mut DefaultTerminal, app: &mut App, tx: Sender<Msg>, messages: &Receiver<Msg>) -> Result<()> {
    let mut last_title = app.window_title();
    set_title(&last_title);
    if !app.main_mode && std::env::var_os("NO_COLOR").is_none() && !intro(terminal)? {
        return Ok(());
    }
    mouse(true);
    thread::spawn(move || read_keys(tx));
    team::Kind::ALL.into_iter().for_each(|k| app.refresh_limits(k));

    let mut tick = 0;
    terminal.clear()?;
    while !app.quit {
        app.tick();
        let title = app.window_title();
        if title != last_title {
            set_title(&title);
            last_title = title;
        }
        terminal.draw(|f| hq::draw(f, app, tick))?;
        // fast while working, 1s while the desk timer runs, once a minute when idle
        let wait = Duration::from_millis(if app.working() { 120 } else if app.main_mode && app.timer.running { 1000 } else { 60_000 });
        match messages.recv_timeout(wait) {
            Ok(message) => {
                let mut next = Some(message);
                while let Some(message) = next {
                    match message {
                        Msg::Key(key) => app.key(key),
                        Msg::Paste(text) => app.paste(&text),
                        Msg::Click(column, row) => app.click(column, row),
                        Msg::Drag(column, row) => app.drag(column, row),
                        Msg::Wheel(up) => app.wheel(up),
                        Msg::From(who, event) => {
                            let asked = matches!(event, link::Event::Ask { .. } | link::Event::Room { event: link::RoomEvent::AskApproval { .. }, .. });
                            app.event(&who, event);
                            // a request must be drawn before any waiting key can answer it
                            if asked {
                                break;
                            }
                        }
                        Msg::Redraw => {}
                    }
                    next = messages.try_recv().ok();
                }
            }
            Err(RecvTimeoutError::Timeout) => tick += 1,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}

/// True when Windows made this console just for us, which is what a double click or the Start Menu does
#[cfg(windows)]
fn opened_by_double_click() -> bool {
    use std::ffi::c_void;
    unsafe extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn GetConsoleWindow() -> *mut c_void;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn IsWindowVisible(hwnd: *mut c_void) -> i32;
    }
    let mut ids = [0u32; 2];
    // SAFETY: plain Win32 calls, the buffer outlives them
    unsafe {
        let alone = GetConsoleProcessList(ids.as_mut_ptr(), 2) == 1;
        let window = GetConsoleWindow();
        // Azaro Terminal's pseudo console has no visible window, so Zwake running inside it is left alone
        alone && !window.is_null() && IsWindowVisible(window) != 0
    }
}

/// Opens this same Zwake in Azaro Terminal. The HOSTED variable means it can never relaunch twice
#[cfg(windows)]
fn relaunch_in_azaro_terminal(args: &[String]) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let Some(terminal) = desk::find_app_exe(&exe, "Azaro Terminal") else { return false };
    let Ok(folder) = std::env::current_dir() else { return false };
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let Ok((mut cmd, _)) = desk::launch_terminal_command(Some(&terminal), &folder, Some(&exe), &extra) else { return false };
    cmd.env("AZARO_ZWAKE_HOSTED", "1").spawn().is_ok()
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let remote = args.iter().any(|a| a == "--remote");
    // a double click makes Windows open a cmd window for us, so move into Azaro Terminal and let it close
    #[cfg(windows)]
    {
        let opens_the_app = matches!(args.first().map(String::as_str), Some("main" | "--main"));
        if std::env::var_os("AZARO_ZWAKE_HOSTED").is_none() && !opens_the_app && opened_by_double_click() && relaunch_in_azaro_terminal(&args) {
            return;
        }
    }
    args.retain(|a| a != "--remote");
    // one job with a Foreman and no screen, Zwake Main reads its status file
    if args.first().is_some_and(|a| a == "foreman") {
        let done = store::data_folder().map_err(|e| e.to_string()).and_then(|data| azaro_zwake::job::command(&args[1..], &data));
        match done {
            Ok(line) => println!("{line}"),
            Err(why) => {
                eprintln!("{why}");
                std::process::exit(1);
            }
        }
        return;
    }
    let mut main_mode = false;
    match args.as_slice() {
        [] => {}
        // kept so older shortcuts still open
        [here] if here == "--here" => {}
        [cmd] if cmd == "main" || cmd == "--main" => {
            if let Ok(msg) = desk::launch_main_app() {
                println!("{msg}");
                return;
            }
            main_mode = true;
        }
        [cmd, flag] if (cmd == "main" || cmd == "--main") && flag == "--tui" => main_mode = true,
        [flag] if flag == "--main-tui" => main_mode = true,
        [flag, path] if flag == "--folder" => {
            if let Err(e) = std::env::set_current_dir(path) {
                eprintln!("cannot open {path}: {e}");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("use: zwake [main | --folder <path>] [--remote]");
            std::process::exit(2);
        }
    }
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        eprintln!("zwake needs a terminal to draw in");
        std::process::exit(1);
    }
    let Ok(mut folder) = std::env::current_dir() else {
        eprintln!("this folder can't be read");
        std::process::exit(1);
    };
    let Ok(data) = store::data_folder() else {
        eprintln!("cannot find data folder");
        std::process::exit(1);
    };
    if main_mode {
        folder = desk::main_workspace(&data);
        if let Err(e) = std::env::set_current_dir(&folder) {
            eprintln!("cannot open main desk {}: {e}", folder.display());
            std::process::exit(1);
        }
    }
    let opened = if trusted(&folder, &data) { store::Store::open(&folder, &data).map(Some) } else { Ok(None) };
    let store = match opened {
        Ok(Some(store)) => store,
        Ok(None) => return,
        Err(e) => {
            eprintln!("cannot set up .zwake here: {e}");
            std::process::exit(1);
        }
    };

    let (tx, messages) = channel();
    let mut app = App::new(folder, store, tx.clone());
    if main_mode {
        app.enter_main();
    }
    app.remote_at_start(remote);
    let mut terminal = ratatui::init();
    // not on Windows: there the markers would arrive as typed junk
    #[cfg(unix)]
    let _ = ratatui::crossterm::execute!(std::io::stdout(), event::EnableBracketedPaste);
    let result = run(&mut terminal, &mut app, tx, &messages);
    mouse(false);
    #[cfg(unix)]
    let _ = ratatui::crossterm::execute!(std::io::stdout(), event::DisableBracketedPaste);
    ratatui::restore();
    app.leave();
    if let Err(e) = result {
        eprintln!("zwake stopped: {e}");
        std::process::exit(1);
    }
}
