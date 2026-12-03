//! OS integration: single-instance IPC, drives/pins, smart Azaro app routing, clipboard and RAM.

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchTarget {
    Folder(PathBuf),
    Select(PathBuf),
    Focus,
}

#[derive(Clone, Debug)]
pub struct Pin {
    pub label: String,
    pub path: PathBuf,
}

pub fn parse_args(args: &[String]) -> LaunchTarget {
    let mut select = false;
    let mut raw: Option<&str> = None;
    for a in args {
        if a == "--select" {
            select = true;
        } else if !a.starts_with('-') && raw.is_none() {
            raw = Some(a.as_str());
        }
    }
    let Some(s) = raw.filter(|x| !x.trim().is_empty()) else {
        return LaunchTarget::Focus;
    };
    let p = absolutize(Path::new(s.trim().trim_matches('"')));
    if select || p.is_file() {
        LaunchTarget::Select(p)
    } else {
        LaunchTarget::Folder(p)
    }
}

fn absolutize(p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().map(|d| d.join(p)).unwrap_or_else(|_| p.to_path_buf())
    }
}

pub fn default_start_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(up) = std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|p| p.is_dir()) {
            return up;
        }
        for d in drives() {
            if d.path.is_dir() {
                return d.path;
            }
        }
        PathBuf::from("C:\\")
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| PathBuf::from("/"))
    }
}

pub fn drives_and_pins() -> (Vec<Pin>, Vec<Pin>) {
    let drives = drives();
    let mut pins = Vec::new();
    #[cfg(windows)]
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        if home.is_dir() {
            pins.push(Pin { label: "Home".into(), path: home.clone() });
        }
        for name in ["Desktop", "Downloads", "Documents"] {
            let p = home.join(name);
            if p.is_dir() {
                pins.push(Pin { label: name.into(), path: p });
            }
        }
    }
    #[cfg(not(windows))]
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        if home.is_dir() {
            pins.push(Pin { label: "Home".into(), path: home.clone() });
        }
        for name in ["Desktop", "Downloads", "Documents"] {
            let p = home.join(name);
            if p.is_dir() {
                pins.push(Pin { label: name.into(), path: p });
            }
        }
    }
    (drives, pins)
}

fn drives() -> Vec<Pin> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
        let mask = GetLogicalDrives();
        let mut out = Vec::new();
        for i in 0..26u8 {
            if mask & (1 << i) != 0 {
                let letter = (b'A' + i) as char;
                let s = format!("{letter}:\\");
                out.push(Pin { label: format!("{letter}:"), path: PathBuf::from(s) });
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        vec![Pin { label: "/".into(), path: PathBuf::from("/") }]
    }
}

/// Finds a sibling Azaro executable next to our exe, in `Apps/<App>/dist/`, or on PATH.
fn find_azaro_exe(folder_name: &str, exe_name: &str, bin_name: &str) -> Option<PathBuf> {
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let same = dir.join(exe_name);
            if same.is_file() {
                return Some(same);
            }
            // Also check when running from Apps/Azaro Files/dist or D:\Dev\cargo-target\...
            for anc in dir.ancestors().take(4) {
                let sib = anc.join(folder_name).join("dist").join(exe_name);
                if sib.is_file() {
                    return Some(sib);
                }
                let apps = anc.join("Apps").join(folder_name).join("dist").join(exe_name);
                if apps.is_file() {
                    return Some(apps);
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(4) {
            let apps = anc.join("Apps").join(folder_name).join("dist").join(exe_name);
            if apps.is_file() {
                return Some(apps);
            }
        }
    }
    let candidate = if cfg!(windows) { exe_name } else { bin_name };
    if let Some(paths) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&paths) {
            let full = p.join(candidate);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

/// Opens a file with the matching Azaro app when installed, or falls back to the OS default.
pub fn open_file(path: &Path) -> Result<String, String> {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "pdf" | "html" | "htm" => {
            if let Some(exe) = find_azaro_exe("Azaro Reader", "Azaro Reader.exe", "azaro-reader") {
                if Command::new(&exe).arg(path).spawn().is_ok() {
                    return Ok("Opened in Azaro Reader".into());
                }
            }
        }
        "md" | "markdown" => {
            if let Some(exe) = find_azaro_exe("Azaro Code", "Azaro Code.exe", "azaro-code") {
                if Command::new(&exe).arg("--preview").arg(path).spawn().is_ok() {
                    return Ok("Opened in Azaro Code".into());
                }
            }
        }
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "cpp" | "h" | "hpp" | "java" | "cs" | "go" | "dart"
        | "json" | "toml" | "yaml" | "yml" | "css" | "sql" | "sh" | "ps1" | "bat" | "txt" | "ipynb" => {
            if let Some(exe) = find_azaro_exe("Azaro Code", "Azaro Code.exe", "azaro-code") {
                if Command::new(&exe).arg(path).spawn().is_ok() {
                    return Ok("Opened in Azaro Code".into());
                }
            }
        }
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => {
            if let Some(exe) = find_azaro_exe("Azaro Photos", "Azaro Photos.exe", "azaro-photos") {
                if Command::new(&exe).arg(path).spawn().is_ok() {
                    return Ok("Opened in Azaro Photos".into());
                }
            }
        }
        _ => {}
    }
    if open_os_default(path) {
        Ok(format!("Opened {}", path.file_name().and_then(|s| s.to_str()).unwrap_or("file")))
    } else {
        Err(format!("Failed to open {}", path.display()))
    }
}

pub fn open_in_terminal(dir: &Path) -> Result<(), String> {
    if let Some(exe) = find_azaro_exe("Azaro Terminal", "Azaro Terminal.exe", "azaro-terminal") {
        if Command::new(&exe).current_dir(dir).spawn().is_ok() {
            return Ok(());
        }
    }
    #[cfg(windows)]
    {
        if Command::new("powershell.exe").current_dir(dir).spawn().is_ok() {
            return Ok(());
        }
    }
    #[cfg(not(windows))]
    {
        for term in ["x-terminal-emulator", "gnome-terminal", "konsole", "xterm"] {
            if Command::new(term).current_dir(dir).spawn().is_ok() {
                return Ok(());
            }
        }
    }
    Err("No terminal found".into())
}

fn open_os_default(path: &Path) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let op = wide("open");
        let w = wide(&path.to_string_lossy());
        ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), w.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) as isize > 32
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open").arg(path).spawn().is_ok()
    }
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn format_ipc_msg(target: &LaunchTarget) -> String {
    match target {
        LaunchTarget::Select(p) => format!("SELECT\t{}\n", p.to_string_lossy()),
        LaunchTarget::Folder(p) => format!("OPEN\t{}\n", p.to_string_lossy()),
        LaunchTarget::Focus => "FOCUS\n".into(),
    }
}

pub fn parse_ipc_line(line: &str) -> LaunchTarget {
    let line = line.trim();
    if let Some(p) = line.strip_prefix("SELECT\t") {
        return LaunchTarget::Select(PathBuf::from(p));
    }
    if let Some(p) = line.strip_prefix("OPEN\t") {
        return LaunchTarget::Folder(PathBuf::from(p));
    }
    LaunchTarget::Focus
}

#[cfg(not(windows))]
fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join("azaro-files.sock")
}

/// If another Azaro Files instance is running, forwards `target` to it and returns true.
pub fn send_to_existing(target: &LaunchTarget) -> bool {
    let msg = format_ipc_msg(target);
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, GetLastError, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING, WriteFile};
        use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
        let name = wide(r"\\.\pipe\AzaroFilesOpen");
        let mut h = CreateFileW(name.as_ptr(), FILE_GENERIC_WRITE, FILE_SHARE_NONE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if h == INVALID_HANDLE_VALUE && GetLastError() == ERROR_PIPE_BUSY {
            WaitNamedPipeW(name.as_ptr(), 500);
            h = CreateFileW(name.as_ptr(), FILE_GENERIC_WRITE, FILE_SHARE_NONE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        }
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        let bytes = msg.as_bytes();
        let mut written = 0u32;
        let ok = WriteFile(h, bytes.as_ptr(), bytes.len() as u32, &mut written, std::ptr::null_mut()) != 0;
        CloseHandle(h);
        ok
    }
    #[cfg(not(windows))]
    {
        use std::io::Write;
        if let Ok(mut s) = std::os::unix::net::UnixStream::connect(socket_path()) {
            return s.write_all(msg.as_bytes()).is_ok();
        }
        false
    }
}

pub fn start_instance_listener(on_msg: impl Fn(LaunchTarget) + Send + 'static) {
    #[cfg(windows)]
    std::thread::spawn(move || unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_INBOUND, ReadFile};
        use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT};
        let name = wide(r"\\.\pipe\AzaroFilesOpen");
        loop {
            let h = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                8,
                4096,
                4096,
                0,
                std::ptr::null(),
            );
            if h == INVALID_HANDLE_VALUE {
                std::thread::sleep(std::time::Duration::from_millis(200));
                continue;
            }
            let connected = ConnectNamedPipe(h, std::ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED;
            if connected {
                let mut buf = [0u8; 4096];
                let mut total = Vec::new();
                loop {
                    let mut read = 0u32;
                    if ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut read, std::ptr::null_mut()) == 0 || read == 0 {
                        break;
                    }
                    total.extend_from_slice(&buf[..read as usize]);
                }
                for line in String::from_utf8_lossy(&total).lines() {
                    if !line.trim().is_empty() {
                        on_msg(parse_ipc_line(line));
                    }
                }
                DisconnectNamedPipe(h);
            }
            CloseHandle(h);
        }
    });
    #[cfg(not(windows))]
    std::thread::spawn(move || {
        use std::io::Read;
        let sock = socket_path();
        let _ = std::fs::remove_file(&sock);
        let Ok(listener) = std::os::unix::net::UnixListener::bind(&sock) else { return };
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut txt = String::new();
            if s.read_to_string(&mut txt).is_ok() {
                for line in txt.lines() {
                    if !line.trim().is_empty() {
                        on_msg(parse_ipc_line(line));
                    }
                }
            }
        }
    });
}

pub fn copy_text(text: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::GlobalFree;
        use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
        use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
        use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        let mut ok = false;
        if !h.is_null() {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                GlobalUnlock(h);
                ok = !SetClipboardData(CF_UNICODETEXT as u32, h).is_null();
                if !ok {
                    GlobalFree(h);
                }
            } else {
                GlobalFree(h);
            }
        }
        CloseClipboard();
        ok
    }
    #[cfg(not(windows))]
    {
        use std::io::Write;
        use std::process::Stdio;
        for (cmd, args) in [("wl-copy", &[][..]), ("xclip", &["-selection", "clipboard"][..])] {
            if let Ok(mut child) = Command::new(cmd).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                if child.wait().is_ok_and(|s| s.success()) {
                    return true;
                }
            }
        }
        false
    }
}

pub fn private_bytes() -> Option<u64> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) != 0 {
            return Some(c.PrivateUsage as u64);
        }
        None
    }
    #[cfg(not(windows))]
    {
        let s = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
        let kb: u64 = s.lines().find(|l| l.starts_with("Pss:"))?.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb * 1024)
    }
}

pub fn trim_memory() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn focus_hwnd(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_RESTORE, SetForegroundWindow, ShowWindow};
        if hwnd != 0 {
            ShowWindow(hwnd as _, SW_RESTORE);
            SetForegroundWindow(hwnd as _);
        }
    }
    #[cfg(not(windows))]
    let _ = hwnd;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_and_ipc_roundtrip() {
        let t = parse_args(&["--select".into(), "C:\\Windows\\notepad.exe".into()]);
        assert_eq!(t, LaunchTarget::Select(PathBuf::from("C:\\Windows\\notepad.exe")));
        let msg = format_ipc_msg(&t);
        assert_eq!(parse_ipc_line(&msg), t);
        assert_eq!(parse_ipc_line("FOCUS"), LaunchTarget::Focus);
    }
}
