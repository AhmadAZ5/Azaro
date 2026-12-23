// What an AI adapter tells the screen. Each adapter runs on its own thread so the screen never freezes
use crate::limits::Limit;
use ratatui::crossterm::event::KeyEvent;
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

pub enum RoomEvent {
    Stage(String),
    /// one step inside a stage, so the job's card can show what is going on
    Doing(String),
    AskApproval { who: String, name: String, details: Vec<String>, reply: Sender<bool> },
    AskProduct { who: String, question: String, reply: Sender<Option<String>> },
    Finished { confirmed: bool, summary: String, stopped: bool },
}

pub enum Event {
    /// what a slash command found or did, shown as a note
    Told(String),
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
    /// the limits could not be read
    NoLimits(String),
    /// tokens the last call carried, how long the conversation has become
    Context(u64),
    /// tokens of this turn
    Usage(Value),
    /// the check command ended, None: not allowed to run
    Checked { passed: Option<bool>, output: String },
    Models(Result<Vec<(String, String)>, String>),
    /// (id, hint) of every model, for the suggestions
    Catalog(Vec<(String, String)>),
    /// The quick checks are in
    Doctor { report: String, problem: String },
    /// /setup finished
    Setup(Result<String, String>),
    /// Calendar feed sync result for /main
    CalSynced(Result<Vec<crate::desk::CalEvent>, String>),
    /// Free OmniRoute models fetched for fallback and routing
    FreeModels(Vec<String>),
    /// Background task filter classification finished
    Filtered {
        id: u64,
        chat: usize,
        prompt: String,
        targets: Vec<usize>,
        main_mode: bool,
        picked: crate::pick::Pick,
    },
    /// Background readiness check for OmniRoute + Gemini finished after `go`
    GoReady {
        chat: usize,
        prompt: String,
        targets: Vec<usize>,
        approved: Option<String>,
        free_models: Vec<String>,
        errors: Vec<String>,
    },
    Remote(crate::web::RemoteAction),
    Room { id: u64, event: RoomEvent },
    Done(Option<String>),
}

pub enum Msg {
    Key(KeyEvent),
    Paste(String),
    /// left button pressed, screen (column, row)
    Click(u16, u16),
    /// held and moved, or let go, there
    Drag(u16, u16),
    /// true is up
    Wheel(bool),
    Redraw,
    From(String, Event),
}

pub struct Job {
    pub prompt: String,
    /// Core rules sent on every turn so long conversations never drift from ZWAKE.md
    pub system: Option<String>,
    pub model: Option<String>,
    pub session: Option<String>,
    /// how hard to think, None is the program's own
    pub effort: Option<&'static str>,
    pub mcp: bool,
    /// only the reading tools exist for this turn, so there is nothing to talk it out of
    pub read_only: bool,
    pub cwd: Option<std::path::PathBuf>,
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

#[derive(Default)]
struct Running {
    stop: bool,
    pid: u32,
    peak_mb: u64,
}

/// How a running turn is stopped, and how much memory it took
#[derive(Clone, Default)]
pub struct Stopper(Arc<Mutex<Running>>);

impl Stopper {
    fn with<T>(&self, change: impl FnOnce(&mut Running) -> T) -> T {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let result = change(&mut state);
        if state.stop && state.pid != 0 {
            kill_tree(state.pid);
            state.pid = 0;
        }
        result
    }

    /// Stop may have been pressed before the program was up
    pub fn started(&self, pid: u32) {
        self.with(|s| s.pid = pid);
        let watched = self.clone();
        std::thread::spawn(move || {
            // ends with the program: done and stop both clear the id
            while watched.with(|s| s.pid) == pid {
                let used = crate::ram::tree(pid).unwrap_or(0);
                watched.with(|s| s.peak_mb = s.peak_mb.max(used));
                std::thread::sleep(std::time::Duration::from_millis(700));
            }
        });
    }

    /// The most memory the program and what it started held, 0 when never measured
    pub fn peak_mb(&self) -> u64 {
        self.with(|s| s.peak_mb)
    }

    /// The program has ended, its id may soon belong to something else
    pub fn done(&self) {
        self.with(|s| s.pid = 0);
    }

    pub fn stop(&self) {
        self.with(|s| s.stop = true);
    }
}

/// The whole tree: killing only the AI would leave the command it started running
fn kill_tree(pid: u32) {
    let mut command = if cfg!(windows) { new_hidden("taskkill") } else { new_hidden("kill") };
    if cfg!(windows) {
        command.args(["/T", "/F", "/PID", &pid.to_string()]);
    } else {
        command.args(["-KILL", "--", &format!("-{pid}")]);
    }
    let _ = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// A command that never opens a console window. Zwake Main is a windowed app with no console, so every
/// console program it starts (claude, agy, omniroute, curl, powershell) would otherwise pop up its own cmd window.
pub fn new_hidden(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    command
}

/// On Linux the program gets its own process group, so it and what it starts can be killed together.
/// On Windows it gets no window, so background work never flashes a cmd or PowerShell one
pub fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    command
}

#[cfg(test)]
mod spawn_tests {
    use std::fs;
    use std::path::Path;

    fn scan(dir: &Path, bare: &str, found: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                scan(&path, bare, found);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("src/link.rs") && !path.ends_with("src\\link.rs") {
                let text = fs::read_to_string(&path).unwrap_or_default();
                for (n, line) in text.lines().enumerate().filter(|(_, l)| l.contains(bare)) {
                    found.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
                }
            }
        }
    }

    /// A bare process spawn opens a cmd window on every call from the windowed app, so all go through new_hidden
    #[test]
    fn every_process_spawn_goes_through_the_hidden_helper() {
        let bare = ["Command", "::new("].concat();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = Vec::new();
        scan(&root.join("src"), &bare, &mut found);
        scan(&root.join("main/src"), &bare, &mut found);
        assert!(found.is_empty(), "use link::new_hidden instead:\n{}", found.join("\n"));
    }
}
