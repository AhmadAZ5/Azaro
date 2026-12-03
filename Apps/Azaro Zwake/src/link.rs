// What an AI adapter tells the screen. Each adapter runs on its own thread so the screen never freezes
use crate::limits::Limit;
use ratatui::crossterm::event::KeyEvent;
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

pub enum Event {
    Session { id: String, model: String },
    Say(String),
    /// A piece of a reply that is still arriving
    Chunk(String),
    Tool { label: String, file: Option<String> },
    /// `looks`: it only reads
    Ask { name: String, input: Value, looks: bool, reply: Sender<bool> },
    /// What the right hand said about a worker's request, None is no clear answer
    Judged(Option<(bool, String)>),
    Note(String),
    /// The saved model was refused
    DropModel,
    Limits(Vec<Limit>),
    Models(Result<Vec<(String, String)>, String>),
    /// The quick checks are in
    Doctor { report: String, problem: String },
    /// /setup finished
    Setup(Result<String, String>),
    Done(Option<String>),
}

pub enum Msg {
    Key(KeyEvent),
    Paste(String),
    /// left button, screen row
    Click(u16),
    /// true is up
    Wheel(bool),
    Redraw,
    From(String, Event),
}

pub struct Job {
    pub prompt: String,
    pub model: Option<String>,
    pub session: Option<String>,
    pub stop: Stopper,
}

#[derive(Clone)]
pub struct Link {
    pub who: String,
    pub tx: Sender<Msg>,
}

impl Link {
    pub fn send(&self, event: Event) {
        let _ = self.tx.send(Msg::From(self.who.clone(), event));
    }

    /// Waits for Eng.Awni. A closed screen counts as no
    pub fn approve(&self, name: &str, input: &Value, looks: bool) -> bool {
        let (reply, answer) = channel();
        self.send(Event::Ask { name: name.into(), input: input.clone(), looks, reply });
        answer.recv().unwrap_or(false)
    }
}

const LOG: &str = ".zwake/zwake.log";

/// The project's error log, for /doctor. Zwake's working folder is the project
fn log_file() -> Option<std::fs::File> {
    let big = std::fs::metadata(LOG).is_ok_and(|m| m.len() > 1_000_000);
    std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(LOG).ok()
}

pub fn log(text: &str) {
    if let Some(mut file) = log_file() {
        let _ = writeln!(file, "{text}");
    }
}

/// Where a program's error output goes: printed to the terminal it would tear the screen
pub fn error_output() -> Stdio {
    log_file().map_or_else(Stdio::null, Stdio::from)
}

/// How a running turn is stopped: (asked to stop, process id of the program)
#[derive(Clone, Default)]
pub struct Stopper(Arc<Mutex<(bool, u32)>>);

impl Stopper {
    fn with(&self, change: impl FnOnce(&mut (bool, u32))) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut state);
        if state.0 && state.1 != 0 {
            kill_tree(state.1);
            state.1 = 0;
        }
    }

    /// Stop may have been pressed before the program was up
    pub fn started(&self, pid: u32) {
        self.with(|s| s.1 = pid);
    }

    /// The program has ended, its id may soon belong to something else
    pub fn done(&self) {
        self.with(|s| s.1 = 0);
    }

    pub fn stop(&self) {
        self.with(|s| s.0 = true);
    }
}

/// The whole tree: killing only the AI would leave the command it started running
fn kill_tree(pid: u32) {
    let mut command = if cfg!(windows) { Command::new("taskkill") } else { Command::new("kill") };
    if cfg!(windows) {
        command.args(["/T", "/F", "/PID", &pid.to_string()]);
    } else {
        command.args(["-KILL", "--", &format!("-{pid}")]);
    }
    let _ = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// On Linux the program gets its own process group, so it and what it starts can be killed together
pub fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    command
}
