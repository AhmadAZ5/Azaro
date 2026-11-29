//! Everything that differs between Windows and Linux: file dialogs, RAM reading,
//! memory trimming, the settings folder and the UI fonts.

use std::path::PathBuf;

/// Folder for session.txt: next to the exe when that folder is writable (portable, keeps
/// everything on the drive the reader lives on), else %APPDATA%\AzaroReader or ~/.config/azaro-reader.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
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
        let filter: Vec<u16> = "PDF files\0*.pdf\0All files\0*.*\0\0".encode_utf16().collect();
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
        c.arg("--file-selection").arg("--file-filter=PDF files | *.pdf *.PDF");
        if save {
            c.arg("--save").arg("--confirm-overwrite").arg(format!("--filename={suggested}"));
        }
        let out = c.output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !s.is_empty()).then_some(s)
    }
}
