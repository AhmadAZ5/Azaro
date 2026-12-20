// Clipboard, chime alert, and opening folders/apps on Windows and Linux.

use std::path::Path;
use std::process::Stdio;

#[cfg(windows)]
const CF_UNICODETEXT: usize = 13;

#[cfg(windows)]
pub fn get_clipboard() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT as u32);
        let text = if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            let len = if p.is_null() { 0 } else { GlobalSize(h) / 2 };
            let slice = if len > 0 { std::slice::from_raw_parts(p, len) } else { &[] };
            let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let s = String::from_utf16_lossy(&slice[..end]);
            if !p.is_null() {
                GlobalUnlock(h);
            }
            Some(s)
        } else {
            None
        };
        CloseClipboard();
        text
    }
}

#[cfg(windows)]
pub fn set_clipboard(text: &str) {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !h.is_null() {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                GlobalUnlock(h);
                if SetClipboardData(CF_UNICODETEXT as u32, h).is_null() {
                    GlobalFree(h);
                }
            } else {
                GlobalFree(h);
            }
        }
        CloseClipboard();
    }
}

#[cfg(not(windows))]
pub fn get_clipboard() -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn set_clipboard(_text: &str) {}

pub fn chime() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC};
        let name: Vec<u16> = "Notification.Default".encode_utf16().chain(Some(0)).collect();
        PlaySoundW(name.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC);
    }
}

pub fn open_folder(path: &Path) {
    if !path.exists() {
        return;
    }
    #[cfg(windows)]
    let _ = azaro_zwake::link::new_hidden("explorer").arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    #[cfg(not(windows))]
    let _ = azaro_zwake::link::new_hidden("xdg-open").arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}
