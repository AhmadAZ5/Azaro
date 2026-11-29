//! RAM of each pane's program and everything it started (a Claude session plus its MCP servers).

use std::collections::HashMap;

/// Private bytes of `root` and all its descendants, for every root, from one process snapshot.
#[cfg(windows)]
pub fn tree_bytes(roots: &[u32]) -> HashMap<u32, u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};

    let mut parent_of = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return HashMap::new();
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            parent_of.push((e.th32ProcessID, e.th32ParentProcessID));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    roots.iter().map(|&r| (r, descendants(&parent_of, r).into_iter().map(process_bytes).sum())).collect()
}

/// Private bytes of one process, 0 when it is gone or not ours to read.
#[cfg(windows)]
pub fn process_bytes(pid: u32) -> u64 {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return 0;
        }
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = K32GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb);
        CloseHandle(h);
        if ok != 0 { c.PrivateUsage as u64 } else { 0 }
    }
}

#[cfg(not(windows))]
pub fn process_bytes(_pid: u32) -> u64 {
    0
}

// shortcut: Linux and macOS show no RAM yet, read /proc there when the Linux build is tested
#[cfg(not(windows))]
pub fn tree_bytes(_roots: &[u32]) -> HashMap<u32, u64> {
    HashMap::new()
}

/// `root` and every process below it. Windows reuses ids, so a child that outlived its parent
/// can look like the child of a newer process with the same id: we accept that small error.
fn descendants(parent_of: &[(u32, u32)], root: u32) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        let kids: Vec<u32> = parent_of.iter().filter(|&&(c, pp)| pp == p && c != p && !out.contains(&c)).map(|&(c, _)| c).collect();
        out.extend(kids);
        i += 1;
    }
    out
}

/// "812 MB" or "1.4 GB".
pub fn human(bytes: u64) -> String {
    let mb = bytes as f64 / 1048576.0;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree() {
        // 10 -> 11 -> 12, 10 -> 13, 20 alone, and a pid 0 that is its own parent
        let t = [(10, 1), (11, 10), (12, 11), (13, 10), (20, 1), (0, 0)];
        let mut d = descendants(&t, 10);
        d.sort();
        assert_eq!(d, [10, 11, 12, 13]);
        assert_eq!(descendants(&t, 20), [20]);
        assert_eq!(descendants(&t, 0), [0]);
        assert_eq!(human(812 * 1048576), "812 MB");
        assert_eq!(human(1468 * 1048576), "1.4 GB");
    }

    #[cfg(windows)]
    #[test]
    fn this_process() {
        let me = std::process::id();
        assert!(tree_bytes(&[me])[&me] > 0);
    }
}
