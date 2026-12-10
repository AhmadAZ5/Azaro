//! Windows integration: single instance, pasting, autostart, the overlay window and Arabic text.
//! Other systems get stubs until the Linux port.

/// Alpha mask of a line of text, shaped by the system
pub struct TextMask {
    pub w: usize,
    pub h: usize,
    pub alpha: Vec<u8>,
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::TextMask;
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, RECT, WAIT_OBJECT_0};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
    use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_VALUE: &str = "Azaro Voice";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Returns false when another copy is running, after asking it to show its window.
    /// `on_show` runs each time a later copy asks.
    pub fn single_instance(on_show: impl Fn() + Send + 'static) -> bool {
        let name = wide(r"Local\AzaroVoiceShow");
        unsafe {
            let event = CreateEventW(null(), 0, 0, name.as_ptr());
            if event.is_null() {
                return true;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                SetEvent(event);
                return false;
            }
            let event = event as usize;
            std::thread::spawn(move || {
                while WaitForSingleObject(event as _, INFINITE) == WAIT_OBJECT_0 {
                    on_show();
                }
            });
        }
        true
    }

    fn key(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 },
            },
        }
    }

    /// Presses Ctrl+V in whatever has focus.
    /// Fails if the talk keys stay down, or if Windows blocks the input (an admin window).
    pub fn send_paste() -> Result<(), String> {
        // The user may still be holding part of the hotkey, which would turn Ctrl+V into something else
        let start = Instant::now();
        let held = || {
            [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
                .iter()
                .any(|&k| unsafe { GetAsyncKeyState(k as i32) } < 0)
        };
        while held() {
            if start.elapsed() > Duration::from_secs(3) {
                return Err("Keys still held, the text is on the clipboard".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let v = b'V' as u16;
        let inputs = [key(VK_CONTROL, false), key(v, false), key(v, true), key(VK_CONTROL, true)];
        let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err("Windows blocked the paste, the text is on the clipboard".into())
        }
    }

    /// Local time as (year, month, day, hour, minute, second)
    pub fn now() -> (i64, i64, i64, u16, u16, u16) {
        let t = unsafe {
            let mut t = std::mem::zeroed();
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
            t
        };
        (t.wYear.into(), t.wMonth.into(), t.wDay.into(), t.wHour, t.wMinute, t.wSecond)
    }

    pub fn autostart() -> bool {
        let (key, value) = (wide(RUN_KEY), wide(RUN_VALUE));
        let mut size = 0u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), &mut size) == 0 }
    }

    pub fn set_autostart(on: bool) -> Result<(), String> {
        let (key, value) = (wide(RUN_KEY), wide(RUN_VALUE));
        let code = if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let data = wide(&format!("\"{}\" --hidden", exe.display()));
            unsafe {
                RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32)
            }
        } else {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) }
        };
        if code == 0 { Ok(()) } else { Err(format!("Cannot change start with Windows (error {code})")) }
    }

    /// Keeps the recording bar from ever taking focus away from where the text should go
    pub fn make_overlay(hwnd: isize, w: i32, h: i32) {
        let hwnd = hwnd as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize);
            // The system owns the region after this call
            SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, w + 1, h + 1, h, h), 1);
        }
    }

    pub fn show_overlay(hwnd: isize, show: bool) {
        let hwnd = hwnd as HWND;
        unsafe {
            if show {
                SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            } else {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn focus_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd as HWND, SW_RESTORE);
            SetForegroundWindow(hwnd as HWND);
        }
    }

    /// Our own glyph loop cannot join Arabic letters or order them right to left, GDI can
    pub fn shape_text(text: &str, px: i32, bold: bool, max_w: i32) -> Option<TextMask> {
        let text: Vec<u16> = text.encode_utf16().collect();
        if max_w <= 0 || px <= 0 {
            return None;
        }
        let face = wide("Segoe UI");
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let font = CreateFontW(
                -px, 0, 0, 0, if bold { 700 } else { 400 }, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32, 0, face.as_ptr(),
            );
            let (w, h) = (max_w, px * 3 / 2);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let mut mask = None;
            if !bitmap.is_null() && !font.is_null() {
                let old_bitmap = SelectObject(dc, bitmap);
                let old_font = SelectObject(dc, font);
                SetTextColor(dc, 0x00FF_FFFF);
                SetBkMode(dc, TRANSPARENT as i32);
                let mut rect = RECT { left: 0, top: 0, right: w, bottom: h };
                DrawTextW(
                    dc, text.as_ptr(), text.len() as i32, &mut rect,
                    DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_RTLREADING | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                GdiFlush();
                let pixels = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize);
                mask = Some(TextMask { w: w as usize, h: h as usize, alpha: pixels.iter().map(|p| (p >> 8) as u8).collect() });
                SelectObject(dc, old_bitmap);
                SelectObject(dc, old_font);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !font.is_null() {
                DeleteObject(font);
            }
            DeleteDC(dc);
            mask
        }
    }
}

#[cfg(not(windows))]
mod stubs {
    use super::TextMask;
    const TODO: &str = "Not supported on this system yet";

    pub fn single_instance(_on_show: impl Fn() + Send + 'static) -> bool { true }
    pub fn send_paste() -> Result<(), String> { Err(TODO.into()) }
    pub fn now() -> (i64, i64, i64, u16, u16, u16) { (1970, 1, 1, 0, 0, 0) }
    pub fn autostart() -> bool { false }
    pub fn set_autostart(_on: bool) -> Result<(), String> { Err(TODO.into()) }
    pub fn make_overlay(_hwnd: isize, _w: i32, _h: i32) {}
    pub fn show_overlay(_hwnd: isize, _show: bool) {}
    pub fn focus_window(_hwnd: isize) {}
    pub fn shape_text(_text: &str, _px: i32, _bold: bool, _max_w: i32) -> Option<TextMask> { None }
}

#[cfg(not(windows))]
pub use stubs::*;
