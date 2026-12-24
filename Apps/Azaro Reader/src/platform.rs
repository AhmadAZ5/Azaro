//! Everything that differs between Windows and Linux: file dialogs, RAM reading,
//! memory trimming, the settings folder and the UI fonts.

use std::path::PathBuf;

/// Folder for session.txt: on Windows next to the exe when that folder is writable (portable, keeps
/// everything on the drive the reader lives on), else %APPDATA%\AzaroReader. On Linux always
/// ~/.config/azaro-reader, since the binary sits in a shared folder like ~/.local/bin.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::current_exe().ok().filter(|_| cfg!(windows)).and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        let probe = dir.join("azaro-reader-data");
        if std::fs::create_dir_all(&probe).is_ok() && std::fs::write(probe.join(".probe"), b"").is_ok() {
            return Some(probe);
        }
    }
    let dir = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?).join("AzaroReader")
    } else {
        match std::env::var_os("XDG_CONFIG_HOME") {
            Some(x) => PathBuf::from(x),
            None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
        }
        .join("azaro-reader")
    };
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// The UI text font and, when the system has one, the icon font.
pub fn ui_fonts() -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let text = [
        win.clone() + "segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
        "/usr/share/fonts/dejavu/DejaVuSans.ttf".into(),
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf".into(),
    ];
    // Segoe Fluent Icons on Windows 11, Segoe MDL2 Assets on Windows 10; same code points
    let icons = [win.clone() + "SegoeIcons.ttf", win + "segmdl2.ttf"];
    let read = |l: &[String]| l.iter().find_map(|p| std::fs::read(p).ok());
    (read(&text), read(&icons))
}

/// System fonts for HTML layout: (regular, bold, italic, mono).
pub fn doc_fonts() -> (Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>) {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let read = |l: &[String]| l.iter().find_map(|p| std::fs::read(p).ok());
    let reg = read(&[
        win.clone() + "segoeui.ttf",
        win.clone() + "arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
        "/usr/share/fonts/dejavu/DejaVuSans.ttf".into(),
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf".into(),
    ]);
    let bold = read(&[
        win.clone() + "segoeuib.ttf",
        win.clone() + "arialbd.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into(),
        "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf".into(),
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf".into(),
    ]);
    let ital = read(&[
        win.clone() + "segoeuii.ttf",
        win.clone() + "ariali.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf".into(),
        "/usr/share/fonts/dejavu/DejaVuSans-Oblique.ttf".into(),
        "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf".into(),
    ]);
    let mono = read(&[
        win.clone() + "consola.ttf",
        win + "cour.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".into(),
        "/usr/share/fonts/dejavu/DejaVuSansMono.ttf".into(),
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf".into(),
    ]);
    (reg, bold, ital, mono)
}

/// A font with the check marks, arrows and other signs the text fonts do not have.
pub fn symbol_font() -> Option<Vec<u8>> {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    [win + "\\Fonts\\seguisym.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(), "/usr/share/fonts/dejavu/DejaVuSans.ttf".into()].iter().find_map(|p| std::fs::read(p).ok())
}

/// The one memory rule for PDF and HTML alike: the whole process stays under this.
pub const MEM_LIMIT: u64 = 50 * 1024 * 1024;

/// Err with a message for the user when `used` bytes break `limit` (MEM_LIMIT outside tests).
/// Unknown usage passes, so a system that cannot report memory still opens files.
pub fn check_memory(used: Option<u64>, limit: u64) -> Result<(), String> {
    match used {
        Some(b) if b > limit => Err(format!(
            "this file needs more than {} MB of memory, so it was not opened to keep the reader light",
            limit / 1024 / 1024
        )),
        _ => Ok(()),
    }
}

/// Private memory of this process in bytes (private bytes on Windows, PSS on Linux).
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

/// Hand unused pages back to the system after the caches are emptied.
pub fn trim_memory() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Requests 1 ms Windows timer resolution while smooth-scrolling so WaitUntil hits display refresh.
pub fn high_res_timer(on: bool) {
    #[cfg(windows)]
    unsafe {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeBeginPeriod(uPeriod: u32) -> u32;
            fn timeEndPeriod(uPeriod: u32) -> u32;
        }
        if on {
            timeBeginPeriod(1);
        } else {
            timeEndPeriod(1);
        }
    }
    #[cfg(not(windows))]
    let _ = on;
}

/// "Save changes to <name>?": Some(true) save, Some(false) discard, None cancel.
pub fn ask_save(owner: isize, name: &str) -> Option<bool> {
    let msg = format!("Save your edits to {name}?");
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IDNO, IDYES, MB_ICONWARNING, MB_YESNOCANCEL, MessageBoxW};
        let (m, t) = (wide(&msg), wide("Azaro Reader"));
        match MessageBoxW(owner as _, m.as_ptr(), t.as_ptr(), MB_YESNOCANCEL | MB_ICONWARNING) {
            IDYES => Some(true),
            IDNO => Some(false),
            _ => None,
        }
    }
    #[cfg(not(windows))]
    {
        // without zenity there is no way to ask, so keep the edits by saving
        let _ = owner;
        match std::process::Command::new("zenity").arg("--question").arg(format!("--text={msg}")).arg("--ok-label=Save").arg("--cancel-label=Discard").status() {
            Ok(s) => Some(s.success()),
            Err(_) => Some(true),
        }
    }
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Native file dialog. `save` asks for a new file name instead of an existing file.
/// `owner` is the HWND of our window (0 when unknown), so the dialog stays on top of it.
pub fn file_dialog(owner: isize, save: bool, suggested: &str) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let filter: Vec<u16> = if save {
            "PDF files\0*.pdf\0All files\0*.*\0\0"
        } else {
            "Documents (*.pdf, *.html)\0*.pdf;*.html;*.htm\0PDF files\0*.pdf\0HTML files\0*.html;*.htm\0All files\0*.*\0\0"
        }
        .encode_utf16()
        .collect();
        let mut buf = vec![0u16; 4096];
        let sug: Vec<u16> = suggested.encode_utf16().take(4000).collect();
        buf[..sug.len()].copy_from_slice(&sug);
        let ext = wide("pdf");
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = owner as _;
        o.lpstrFilter = filter.as_ptr();
        o.lpstrFile = buf.as_mut_ptr();
        o.nMaxFile = buf.len() as u32;
        o.lpstrDefExt = ext.as_ptr();
        o.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST };
        let ok = if save { GetSaveFileNameW(&mut o) } else { GetOpenFileNameW(&mut o) };
        if ok == 0 {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    }
    #[cfg(not(windows))]
    {
        // zenity is common on Linux desktops; without it Ctrl+O does nothing and drag and drop still works
        let _ = owner;
        let mut c = std::process::Command::new("zenity");
        if save {
            c.arg("--file-selection")
                .arg("--file-filter=PDF files | *.pdf *.PDF")
                .arg("--save")
                .arg("--confirm-overwrite")
                .arg(format!("--filename={suggested}"));
        } else {
            c.arg("--file-selection").arg("--file-filter=Documents | *.pdf *.PDF *.html *.HTML *.htm *.HTM");
        }
        let out = c.output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !s.is_empty()).then_some(s)
    }
}

/// Opens a web URL (`http://`, `https://`, `mailto:`) or local file in the default browser / handler.
pub fn open_external(target: &str) -> bool {
    let t = target.trim();
    let lower = t.to_ascii_lowercase();
    let safe_scheme = lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:");
    let local_file = std::path::Path::new(t).exists();
    if !safe_scheme && !local_file {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let op = wide("open");
        let w = wide(t);
        ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), w.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) as isize > 32
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open").arg(t).spawn().is_ok()
    }
}

fn instance_msg(arg: Option<&str>) -> String {
    match arg {
        Some(p) if !p.trim().is_empty() => {
            let path = std::path::Path::new(p);
            if path.is_absolute() {
                p.to_string()
            } else {
                std::env::current_dir().map(|d| d.join(path).to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string())
            }
        }
        _ => "FOCUS".to_string(),
    }
}

#[cfg(not(windows))]
fn socket_path() -> std::path::PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join("azaro-reader.sock")
}

/// If another Azaro Reader instance is running, forwards `arg` (or focus) to it and returns true.
pub fn send_to_existing(arg: Option<&str>) -> bool {
    let msg = instance_msg(arg) + "\n";
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, GetLastError, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING, WriteFile};
        use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
        let name = wide(r"\\.\pipe\AzaroReaderOpen");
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

/// Listens on a background thread for file paths / focus requests from secondary launches.
pub fn start_instance_listener(on_msg: impl Fn(String) + Send + 'static) {
    #[cfg(windows)]
    std::thread::spawn(move || unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_INBOUND, ReadFile};
        use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT};
        let name = wide(r"\\.\pipe\AzaroReaderOpen");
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
                    let line = line.trim();
                    if !line.is_empty() {
                        on_msg(line.to_string());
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
                    let line = line.trim();
                    if !line.is_empty() {
                        on_msg(line.to_string());
                    }
                }
            }
        }
    });
}

/// Copies `text` to the system clipboard.
pub fn copy_text(text: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::GlobalFree;
        use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
        use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
        const CF_UNICODETEXT: u32 = 13;
        // Normalize lone LF to CRLF for Windows apps.
        let mut norm = String::with_capacity(text.len());
        let mut prev_cr = false;
        for ch in text.chars() {
            if ch == '\n' && !prev_cr {
                norm.push('\r');
            }
            norm.push(ch);
            prev_cr = ch == '\r';
        }
        let utf16: Vec<u16> = norm.encode_utf16().chain(Some(0)).collect();
        let bytes = utf16.len() * 2;
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            return false;
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            return false;
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        GlobalUnlock(hmem);
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            GlobalFree(hmem);
            return false;
        }
        EmptyClipboard();
        let ok = !SetClipboardData(CF_UNICODETEXT, hmem).is_null();
        if !ok {
            GlobalFree(hmem);
        }
        CloseClipboard();
        ok
    }
    #[cfg(not(windows))]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        for (cmd, args) in [("wl-copy", &[][..]), ("xclip", &["-selection", "clipboard"][..]), ("xsel", &["--clipboard", "--input"][..])] {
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

/// Reads plain text from the system clipboard.
pub fn paste_text() -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
        const CF_UNICODETEXT: u32 = 13;
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let out = if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)).replace('\r', "");
                GlobalUnlock(handle);
                Some(s)
            } else {
                None
            }
        } else {
            None
        };
        CloseClipboard();
        out
    }
    #[cfg(not(windows))]
    {
        use std::process::Command;
        for (cmd, args) in [("wl-paste", &["-n"][..]), ("xclip", &["-o", "-selection", "clipboard"][..]), ("xsel", &["--clipboard", "--output"][..])] {
            if let Ok(out) = Command::new(cmd).args(args).output() {
                if out.status.success() {
                    return Some(String::from_utf8_lossy(&out.stdout).replace('\r', ""));
                }
            }
        }
        None
    }
}
