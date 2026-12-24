// The few things the window asks Windows for directly.
use std::path::Path;
use std::process::Stdio;

pub fn chime() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        // built into the exe, so the sound outlives the call that starts it
        static PING: &[u8] = include_bytes!("../ui/ping.wav");
        PlaySoundW(PING.as_ptr().cast(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

/// A file or a shortcut, with whatever Windows opens it with
pub fn open_path(path: &Path) {
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = azaro_zwake::link::new_hidden(program).arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

pub fn open_folder(path: &Path) {
    if path.is_dir() {
        let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
        let _ = azaro_zwake::link::new_hidden(program).arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A release build has no console, so a window that can't open must say why
pub fn say_error(text: &str) {
    eprintln!("{text}");
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
        MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide("Azaro Zwake").as_ptr(), MB_ICONERROR);
    }
}

/// Lets the window that is already open come to the front, Windows only allows it when the new one agrees
pub fn let_others_take_focus() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// The page shows the logo and the name, so the title bar keeps only its three buttons
#[cfg(windows)]
pub fn empty_title_bar(hwnd: isize) {
    use windows_sys::Win32::UI::Controls::{SetWindowThemeAttribute, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION, WTNCA_NODRAWICON};
    let hide = WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON;
    let options = WTA_OPTIONS { dwFlags: hide, dwMask: hide };
    unsafe { SetWindowThemeAttribute(hwnd as _, WTA_NONCLIENT, (&raw const options).cast(), size_of::<WTA_OPTIONS>() as u32) };
}

/// Paints the title bar in the page's background so the window reads as one surface. Windows 10 ignores it
#[cfg(windows)]
pub fn paint_title_bar(hwnd: isize, rgb: u32, light: bool) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let bgr = (rgb & 0xFF) << 16 | (rgb & 0xFF00) | rgb >> 16;
    let dark = u32::from(!light);
    for (what, value) in [(DWMWA_USE_IMMERSIVE_DARK_MODE, dark), (DWMWA_CAPTION_COLOR, bgr)] {
        unsafe { DwmSetWindowAttribute(hwnd as _, what as u32, (&raw const value).cast(), 4) };
    }
}
