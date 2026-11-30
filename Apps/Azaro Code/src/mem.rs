//! The editor's own private RAM, the number Task Manager shows as "Memory".

#[cfg(windows)]
pub fn private_mb() -> f64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb);
        c.PrivateUsage as f64 / 1048576.0
    }
}

// shortcut: no RAM on Linux yet, read /proc/self/status when the Linux build is tested
#[cfg(not(windows))]
pub fn private_mb() -> f64 {
    0.0
}
