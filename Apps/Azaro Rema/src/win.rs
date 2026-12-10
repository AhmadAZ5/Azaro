// Windows layered transparency, multi-monitor DPI work-area anchoring, idle check, and Zwake CLI bridge.

#[cfg(windows)]
pub use platform::*;

#[cfg(not(windows))]
pub use platform::*;

#[cfg(not(windows))]
mod platform {
    use std::path::Path;
    pub fn single_instance(_on_wake: impl Fn() + Send + 'static) -> bool { true }
    pub fn configure_layered(_hwnd: isize) {}
    pub fn hide(_hwnd: isize) {}
    pub fn set_typing_focus(_hwnd: isize, _typing: bool) {}
    pub fn work_area_for_cursor() -> (i32, i32, i32, i32) { (0, 0, 1920, 1080) }
    pub fn present_layered(_hwnd: isize, _x: i32, _y: i32, _w: u32, _h: u32, _rgba: &[u8], _show: bool) {}
    pub fn idle_seconds() -> f64 { 0.0 }
    pub fn ask_zwake(_exe: &Path, _prompt: &str) -> Result<(String, String), String> { Err("Windows only".into()) }
}

#[cfg(windows)]
mod platform {
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, POINT, RECT, SIZE, WAIT_OBJECT_0};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub fn single_instance(on_wake: impl Fn() + Send + 'static) -> bool {
        let name = wide(r"Local\AzaroRemaShow");
        unsafe {
            let ev = CreateEventW(null(), 0, 0, name.as_ptr());
            if ev.is_null() {
                return true;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                SetEvent(ev);
                return false;
            }
            let raw = ev as usize;
            std::thread::spawn(move || {
                while WaitForSingleObject(raw as _, INFINITE) == WAIT_OBJECT_0 {
                    on_wake();
                }
            });
        }
        true
    }

    pub fn configure_layered(hwnd: isize) {
        let h = hwnd as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let next = (ex | (WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE) as isize) & !(WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(h, GWL_EXSTYLE, next);
        }
    }

    pub fn hide(hwnd: isize) {
        unsafe { ShowWindow(hwnd as HWND, SW_HIDE) };
    }

    pub fn set_typing_focus(hwnd: isize, typing: bool) {
        let h = hwnd as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            if typing {
                SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE as isize));
                ShowWindow(h, SW_SHOW);
                SetForegroundWindow(h);
            } else {
                SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE as isize));
            }
        }
    }

    pub fn work_area_for_cursor() -> (i32, i32, i32, i32) {
        unsafe {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..std::mem::zeroed() };
            if GetMonitorInfoW(mon, &mut info) != 0 {
                let r = info.rcWork;
                return (r.left, r.top, r.right, r.bottom);
            }
            let mut r = RECT::default();
            if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast(), 0) != 0 {
                return (r.left, r.top, r.right, r.bottom);
            }
        }
        (0, 0, 1920, 1040)
    }

    /// Presents a premultiplied RGBA buffer via UpdateLayeredWindow so alpha == 0 pixels are click-through.
    pub fn present_layered(hwnd: isize, x: i32, y: i32, w: u32, h: u32, premul_rgba: &[u8], show: bool) {
        if w == 0 || h == 0 || premul_rgba.len() < (w * h * 4) as usize {
            return;
        }
        let hwnd = hwnd as HWND;
        unsafe {
            let screen_dc = GetDC(null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..std::mem::zeroed()
                },
                bmiColors: [std::mem::zeroed()],
            };
            let mut bits: *mut core::ffi::c_void = null_mut();
            let bmp = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if !bmp.is_null() && !bits.is_null() {
                let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
                for (d, s) in dst.chunks_exact_mut(4).zip(premul_rgba.chunks_exact(4)) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = s[3];
                }
                let old = SelectObject(mem_dc, bmp);
                let dst_pt = POINT { x, y };
                let src_pt = POINT { x: 0, y: 0 };
                let size = SIZE { cx: w as i32, cy: h as i32 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(hwnd, screen_dc, &dst_pt, &size, mem_dc, &src_pt, 0, &blend, ULW_ALPHA);
                SelectObject(mem_dc, old);
                DeleteObject(bmp);
            }
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);
            if show {
                SetWindowPos(hwnd, HWND_TOPMOST, x, y, w as i32, h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
        }
    }

    pub fn idle_seconds() -> f64 {
        unsafe {
            let mut lii = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            if GetLastInputInfo(&mut lii) == 0 {
                return 0.0;
            }
            GetTickCount().wrapping_sub(lii.dwTime) as f64 / 1000.0
        }
    }

    pub fn ask_zwake(zwake_exe: &Path, prompt: &str) -> Result<(String, String), String> {
        let mut child = Command::new(zwake_exe)
            .arg("--rema-ask")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot launch Zwake: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(prompt.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| format!("Zwake error: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines().rev() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim())
                && let Some(ok) = v["ok"].as_bool()
            {
                let reply = v["reply"].as_str().unwrap_or("").to_string();
                let provider = v["provider"].as_str().unwrap_or("zwake").to_string();
                return if ok { Ok((reply, provider)) } else { Err(reply) };
            }
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { "No answer from Zwake".into() } else { err })
    }
}
