// Rema's home in the hidden icons: left click shows or hides her, right click gives the menu.

pub enum TrayAction {
    Toggle,
    Quit,
}

#[cfg(not(windows))]
pub fn start(_on: impl Fn(TrayAction) + Send + 'static) {}
#[cfg(not(windows))]
pub fn remove() {}

#[cfg(windows)]
pub use platform::{remove, start};

#[cfg(windows)]
mod platform {
    use super::TrayAction;
    use std::cell::RefCell;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CALLBACK: u32 = WM_APP + 1;
    const ID_TOGGLE: usize = 1;
    const ID_QUIT: usize = 2;

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    type Handler = Box<dyn Fn(TrayAction)>;
    thread_local!(static ON: RefCell<Option<Handler>> = const { RefCell::new(None) });

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn data(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = hwnd;
        d.uID = 1;
        d
    }

    /// Her face comes from art/local.ico, which stays on this PC (private art); the exe icon is the fallback
    fn load_icon() -> HICON {
        let local = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.join("art").join("local.ico")));
        unsafe {
            if let Some(path) = local.filter(|p| p.is_file()) {
                let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
                let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
                let icon = LoadImageW(null_mut(), path.as_ptr(), IMAGE_ICON, w, h, LR_LOADFROMFILE);
                if !icon.is_null() {
                    return icon;
                }
            }
            LoadIconW(GetModuleHandleW(null()), 1 as *const u16)
        }
    }

    fn add(hwnd: HWND) {
        let mut d = data(hwnd);
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        d.uCallbackMessage = CALLBACK;
        d.hIcon = load_icon();
        for (dst, src) in d.szTip.iter_mut().zip(wide("Azaro Rema")) {
            *dst = src;
        }
        unsafe { Shell_NotifyIconW(NIM_ADD, &d) };
    }

    fn fire(action: TrayAction) {
        ON.with(|on| {
            if let Some(f) = on.borrow().as_ref() {
                f(action)
            }
        });
    }

    unsafe fn menu(hwnd: HWND) {
        unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, ID_TOGGLE, wide("Show / hide Rema").as_ptr());
            AppendMenuW(menu, MF_STRING, ID_QUIT, wide("Quit").as_ptr());
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            // without foreground the menu stays open when you click elsewhere
            SetForegroundWindow(hwnd);
            let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
            DestroyMenu(menu);
            match picked as usize {
                ID_TOGGLE => fire(TrayAction::Toggle),
                ID_QUIT => fire(TrayAction::Quit),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == CALLBACK {
            match lp as u32 {
                WM_LBUTTONUP => fire(TrayAction::Toggle),
                WM_RBUTTONUP => unsafe { menu(hwnd) },
                _ => {}
            }
            return 0;
        }
        // Explorer restarted and forgot every icon
        if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) {
            add(hwnd);
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    pub fn start(on: impl Fn(TrayAction) + Send + 'static) {
        std::thread::spawn(move || unsafe {
            ON.with(|slot| *slot.borrow_mut() = Some(Box::new(on)));
            TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);
            let class = wide("AzaroRemaTray");
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(proc);
            wc.hInstance = GetModuleHandleW(null());
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), wc.hInstance, null());
            if hwnd.is_null() {
                return;
            }
            WINDOW.store(hwnd as isize, Ordering::Relaxed);
            add(hwnd);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
    }

    pub fn remove() {
        let hwnd = WINDOW.load(Ordering::Relaxed) as HWND;
        if !hwnd.is_null() {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &data(hwnd)) };
        }
    }
}
