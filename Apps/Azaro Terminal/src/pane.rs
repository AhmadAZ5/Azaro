//! One terminal: its screen, its shell, and what the sidebar shows about it.

use std::borrow::Cow;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop as PtyLoop, Msg, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite};
use base64::Engine;
use polling::{Event as PollEvent, PollMode, Poller};
use winit::event_loop::EventLoopProxy;

use crate::osc;
use crate::status::Activity;

pub enum UserEvent {
    /// another launch wants a window
    Open(crate::single::Request),
    Term(usize, Event),
    Osc(usize, osc::Osc),
}

#[derive(Clone)]
pub struct Proxy {
    id: usize,
    el: EventLoopProxy<UserEvent>,
}

impl EventListener for Proxy {
    fn send_event(&self, e: Event) {
        let _ = self.el.send_event(UserEvent::Term(self.id, e));
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize { self.rows }
    fn screen_lines(&self) -> usize { self.rows }
    fn columns(&self) -> usize { self.cols }
}

/// The pty with a tap on its output, so OSC notifications reach us before the terminal drops them.
struct Tee {
    pty: tty::Pty,
    scan: osc::Scanner,
    proxy: Proxy,
}

impl Read for Tee {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.pty.reader().read(buf)?;
        let mut found = Vec::new();
        self.scan.feed(&buf[..n], &mut found);
        for o in found {
            let _ = self.proxy.el.send_event(UserEvent::Osc(self.proxy.id, o));
        }
        Ok(n)
    }
}

impl EventedReadWrite for Tee {
    type Reader = Tee;
    type Writer = <tty::Pty as EventedReadWrite>::Writer;

    unsafe fn register(&mut self, poll: &Arc<Poller>, e: PollEvent, mode: PollMode) -> io::Result<()> {
        unsafe { self.pty.register(poll, e, mode) }
    }
    fn reregister(&mut self, poll: &Arc<Poller>, e: PollEvent, mode: PollMode) -> io::Result<()> {
        self.pty.reregister(poll, e, mode)
    }
    fn deregister(&mut self, poll: &Arc<Poller>) -> io::Result<()> {
        self.pty.deregister(poll)
    }
    fn reader(&mut self) -> &mut Tee {
        self
    }
    fn writer(&mut self) -> &mut Self::Writer {
        self.pty.writer()
    }
}

impl EventedPty for Tee {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.pty.next_child_event()
    }
}

impl OnResize for Tee {
    fn on_resize(&mut self, ws: WindowSize) {
        self.pty.on_resize(ws)
    }
}

pub struct Pane {
    pub term: Arc<FairMutex<Term<Proxy>>>,
    pty: Notifier,
    pub size: Size,
    pub title: String,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub unread: bool,
    /// The shell's process id, the root of the tree whose RAM the header shows.
    pub pid: Option<u32>,
    pub mem: Option<u64>,
    pub activity: Activity,
}

/// PowerShell with a prompt hook that reports the folder (OSC 9;9) after every command.
/// It goes in as a start argument so nothing is written to the user's profile.
#[cfg(windows)]
fn default_shell() -> tty::Shell {
    let hook = "$__azaro = $function:prompt; function prompt { $p = $executionContext.SessionState.Path.CurrentLocation; \
        if ($p.Provider.Name -eq 'FileSystem') { [Console]::Write(\"$([char]27)]9;9;$($p.ProviderPath)$([char]7)\") }; & $__azaro }";
    let utf16: Vec<u8> = hook.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let b64 = base64::engine::general_purpose::STANDARD.encode(utf16);
    tty::Shell::new("powershell".into(), vec!["-NoLogo".into(), "-NoExit".into(), "-EncodedCommand".into(), b64])
}

#[cfg(not(windows))]
fn default_shell() -> tty::Shell {
    tty::Shell::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()), Vec::new())
}

impl Pane {
    pub fn spawn(id: usize, el: EventLoopProxy<UserEvent>, shell: Option<tty::Shell>, cwd: Option<&str>, size: Size, ws: WindowSize) -> Result<Pane, String> {
        let proxy = Proxy { id, el };
        let opts = tty::Options {
            shell: Some(shell.unwrap_or_else(default_shell)),
            working_directory: cwd.map(PathBuf::from),
            drain_on_exit: true,
            // so a folder with spaces stays one argument
            #[cfg(windows)]
            escape_args: true,
            ..Default::default()
        };
        let pty = tty::new(&opts, ws, id as u64).map_err(|e| format!("cannot start the shell: {e}"))?;
        // 5000 lines of scrollback: each line is a row of 24 byte cells, so this caps a wide pane near 15 MB
        let config = Config { scrolling_history: 5000, ..Default::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy.clone())));
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map(|p| p.get());
        #[cfg(not(windows))]
        let pid = Some(pty.child().id());
        let tee = Tee { pty, scan: osc::Scanner::default(), proxy: proxy.clone() };
        let lp = PtyLoop::new(term.clone(), proxy, tee, true, false).map_err(|e| e.to_string())?;
        let pty = Notifier(lp.channel());
        lp.spawn();
        let cwd = cwd.map(str::to_string);
        let branch = cwd.as_deref().and_then(git_branch);
        Ok(Pane { term, pty, size, title: String::new(), cwd, branch, unread: false, pid, mem: None, activity: Activity::default() })
    }

    pub fn send(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.pty.notify(bytes);
    }

    pub fn resize(&mut self, size: Size, ws: WindowSize) {
        if size != self.size {
            self.size = size;
            self.activity.resized(std::time::Instant::now());
            self.term.lock().resize(size);
            self.pty.on_resize(ws);
        }
    }

    pub fn set_cwd(&mut self, cwd: String) {
        self.branch = git_branch(&cwd);
        self.cwd = Some(cwd);
    }

    /// The program's own title. Windows gives a new console its exe path as title, which says nothing.
    pub fn real_title(&self) -> Option<&str> {
        Some(self.title.as_str()).filter(|t| !t.is_empty() && !t.to_ascii_lowercase().ends_with(".exe"))
    }

    /// The folder's last part, for the sidebar.
    pub fn folder(&self) -> Option<&str> {
        let c = self.cwd.as_deref()?.trim_end_matches(['\\', '/']);
        Some(c.rsplit(['\\', '/']).next().filter(|s| !s.is_empty()).unwrap_or(c))
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        let _ = self.pty.0.send(Msg::Shutdown);
    }
}

/// The checked out branch of the repo holding `dir`, read from .git/HEAD so no git process runs.
pub fn git_branch(dir: &str) -> Option<String> {
    let mut d = Some(Path::new(dir));
    while let Some(p) = d {
        let git = p.join(".git");
        let gitdir = if git.is_file() {
            // worktrees and submodules point at their real git folder
            let s = std::fs::read_to_string(&git).ok()?;
            let target = PathBuf::from(s.strip_prefix("gitdir:")?.trim());
            if target.is_absolute() { target } else { p.join(target) }
        } else {
            git
        };
        if let Ok(head) = std::fs::read_to_string(gitdir.join("HEAD")) {
            let head = head.trim();
            return Some(match head.strip_prefix("ref: refs/heads/") {
                Some(b) => b.to_string(),
                None => head.chars().take(7).collect(),
            });
        }
        d = p.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn branch_of_this_repo() {
        // this file lives in the Azaro repo, so some branch must be found from here
        let here = env!("CARGO_MANIFEST_DIR");
        assert!(super::git_branch(here).is_some_and(|b| !b.is_empty()));
        assert_eq!(super::git_branch("Z:\\no\\such\\folder"), None);
    }
}
