//! One process for every window: a second launch hands its folder and program to the first and exits.
//! A named pipe, not a port: by default only your own user can write to it, and nothing on a network can.

use std::io::Write;
use std::os::windows::io::{AsRawHandle, FromRawHandle};

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// What a launch asks for: the folder it started in, then the program and its arguments, if any.
#[derive(Debug, PartialEq)]
pub struct Request {
    pub cwd: String,
    pub args: Vec<String>,
}

impl Request {
    fn encode(&self) -> Vec<u8> {
        std::iter::once(&self.cwd).chain(&self.args).fold(String::new(), |mut out, s| {
            out.push_str(s);
            out.push('\0');
            out
        }).into_bytes()
    }

    fn decode(bytes: &[u8]) -> Option<Request> {
        // the closing NUL proves the whole message arrived
        let text = std::str::from_utf8(bytes).ok()?.strip_suffix('\0')?;
        let mut parts = text.split('\0').map(str::to_string);
        Some(Request { cwd: parts.next()?, args: parts.collect() })
    }
}

/// One pipe per user and per exe path, so a build under test never talks to the installed one.
pub fn pipe_name() -> String {
    let id = format!("{}{}", std::env::var("USERNAME").unwrap_or_default(), std::env::current_exe().unwrap_or_default().display());
    let hash = id.to_lowercase().bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!(r"\\.\pipe\azaro-terminal-{hash:016x}")
}

/// True when a running Azaro Terminal took the request.
pub fn hand_over(name: &str, request: &Request) -> bool {
    let Ok(mut pipe) = std::fs::OpenOptions::new().write(true).open(name) else { return false };
    let mut pid = 0;
    // without this Windows opens the new window behind whatever you launched it from
    unsafe {
        if GetNamedPipeServerProcessId(pipe.as_raw_handle() as _, &mut pid) != 0 {
            AllowSetForegroundWindow(pid);
        }
    }
    pipe.write_all(&request.encode()).is_ok()
}

/// Takes requests on a thread for as long as the program runs. Does nothing when another process has the name.
pub fn serve(name: &str, mut on: impl FnMut(Request) + Send + 'static) {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let create = move |first: u32| {
        let h = unsafe { CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_INBOUND | first, PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 0, 64 * 1024, 0, std::ptr::null()) };
        (h != INVALID_HANDLE_VALUE).then(|| unsafe { std::fs::File::from_raw_handle(h as _) })
    };
    let Some(mut pipe) = create(FILE_FLAG_FIRST_PIPE_INSTANCE) else { return };
    std::thread::spawn(move || {
        loop {
            // the result is ignored: a launch that already wrote and left reports an error, with its bytes still waiting
            unsafe { ConnectNamedPipe(pipe.as_raw_handle() as _, std::ptr::null_mut()) };
            // the next instance exists before this one is read, so a launch never finds the name gone
            let Some(next) = create(0) else { return };
            let current = std::mem::replace(&mut pipe, next);
            let mut bytes = Vec::new();
            // an error at the end is normal for a pipe whose writer closed, decode checks the message is whole
            let _ = std::io::Read::read_to_end(&mut std::io::Read::take(current, 64 * 1024), &mut bytes);
            if let Some(request) = Request::decode(&bytes)
            {
                on(request);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_reaches_the_server() {
        let name = format!(r"\\.\pipe\azaro-terminal-test-{}", std::process::id());
        let (tx, rx) = std::sync::mpsc::channel();
        let sent = Request { cwd: r"D:\a b".into(), args: vec!["cmd".into(), "/k".into(), "echo مرحبا".into()] };
        assert!(!hand_over(&name, &sent), "nobody is listening yet");
        serve(&name, move |r| tx.send(r).unwrap());
        for _ in 0..2 {
            assert!(hand_over(&name, &sent));
            assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), sent);
        }
        assert_eq!(Request::decode(b"cut off"), None);
    }
}
