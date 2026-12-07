// Memory in use by a process and everything it started, for /metrics

/// Private memory in MB, None when the system will not say
pub fn tree(root: u32) -> Option<u64> {
    let all = processes();
    let mut found = vec![root];
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        // a reused id could point back into the tree, each process counts once
        for &(pid, from) in &all {
            if from == parent && !found.contains(&pid) {
                found.push(pid);
            }
        }
        at += 1;
    }
    let bytes: u64 = found.iter().filter_map(|&pid| one(pid)).sum();
    (bytes > 0).then_some(bytes.div_ceil(1 << 20))
}

pub fn own() -> Option<u64> {
    one(std::process::id()).map(|bytes| bytes.div_ceil(1 << 20))
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[repr(C)]
    pub struct Entry {
        pub size: u32,
        pub usage: u32,
        pub pid: u32,
        pub heap: usize,
        pub module: u32,
        pub threads: u32,
        pub parent: u32,
        pub priority: i32,
        pub flags: u32,
        pub exe: [u16; 260],
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Counters {
        pub size: u32,
        pub faults: u32,
        pub peak_set: usize,
        pub set: usize,
        pub peak_paged: usize,
        pub paged: usize,
        pub peak_nonpaged: usize,
        pub nonpaged: usize,
        pub pagefile: usize,
        pub peak_pagefile: usize,
        pub private: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
        pub fn Process32FirstW(snapshot: *mut c_void, entry: *mut Entry) -> i32;
        pub fn Process32NextW(snapshot: *mut c_void, entry: *mut Entry) -> i32;
        pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        pub fn CloseHandle(handle: *mut c_void) -> i32;
        pub fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut Counters, size: u32) -> i32;
    }
}

/// (process, parent) of everything running
#[cfg(windows)]
fn processes() -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    // SAFETY: Entry has the layout of PROCESSENTRY32W and carries its own size, the handle is closed once
    unsafe {
        let snapshot = win::CreateToolhelp32Snapshot(2, 0);
        if snapshot as isize == -1 {
            return found;
        }
        let mut entry: win::Entry = std::mem::zeroed();
        entry.size = size_of::<win::Entry>() as u32;
        let mut more = win::Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            found.push((entry.pid, entry.parent));
            more = win::Process32NextW(snapshot, &mut entry);
        }
        win::CloseHandle(snapshot);
    }
    found
}

#[cfg(windows)]
fn one(pid: u32) -> Option<u64> {
    // SAFETY: Counters has the layout of PROCESS_MEMORY_COUNTERS_EX, the handle is checked and closed once
    unsafe {
        // PROCESS_QUERY_LIMITED_INFORMATION
        let process = win::OpenProcess(0x1000, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut counters = win::Counters::default();
        let ok = win::K32GetProcessMemoryInfo(process, &mut counters, size_of::<win::Counters>() as u32);
        win::CloseHandle(process);
        (ok != 0).then_some(counters.private as u64)
    }
}

#[cfg(not(windows))]
fn processes() -> Vec<(u32, u32)> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            // the name sits in brackets and may hold spaces, the parent is the second field after it
            let parent = stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()?;
            Some((pid, parent))
        })
        .collect()
}

#[cfg(not(windows))]
fn one(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let kb: u64 = status.lines().find_map(|l| l.strip_prefix("RssAnon:"))?.split_whitespace().next()?.parse().ok()?;
    Some(kb * 1024)
}

#[cfg(test)]
mod tests {
    #[test]
    fn measures_this_process_and_what_it_started() {
        assert!(super::own().is_some_and(|mb| mb > 0));
        assert!(super::tree(std::process::id()).is_some_and(|mb| mb > 0));
    }
}
