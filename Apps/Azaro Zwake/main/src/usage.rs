// The Usage page: memory, CPU, disks and apps of the whole laptop, read only while that page is open
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Closing these takes Windows, or Zwake's own window, down with them
const PROTECTED: [&str; 17] = ["system", "registry", "secure system", "memory compression", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe", "svchost.exe", "dwm.exe", "fontdrvhost.exe", "explorer.exe", "sihost.exe", "msedgewebview2.exe"];

#[derive(Clone)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
}

/// What the last reading saw, CPU is the difference between two
#[derive(Default)]
pub struct Sampler {
    total: u64,
    idle: u64,
    used: HashMap<u32, u64>,
}

fn protected(name: &str) -> bool {
    let low = name.to_lowercase();
    let own = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    PROTECTED.contains(&low.as_str()) || own.as_deref() == Some(low.as_str()) || low.starts_with("azaro zwake")
}

/// Zwake's own processes: this one, Zwake Code and everything they started
fn ours(all: &[Process]) -> Vec<u32> {
    let mut found: Vec<u32> = all.iter().filter(|p| p.pid == std::process::id() || p.name.to_lowercase().starts_with("azaro zwake")).map(|p| p.pid).collect();
    let mut at = 0;
    while at < found.len() {
        for p in all {
            if p.parent == found[at] && !found.contains(&p.pid) {
                found.push(p.pid);
            }
        }
        at += 1;
    }
    found
}

impl Sampler {
    pub fn sample(&mut self) -> Value {
        let all = os::processes();
        let mine = ours(&all);
        let (total, idle) = os::cpu_times();
        let (dt, di) = (total.saturating_sub(self.total), idle.saturating_sub(self.idle));
        // the first reading has nothing to compare with
        let measured = self.total > 0 && dt > 0;
        let mut apps: BTreeMap<(bool, String), (u64, u64, u32)> = BTreeMap::new();
        let mut used = HashMap::new();
        for p in &all {
            let Some((mem, time)) = os::cost(p.pid) else { continue };
            let spent = self.used.get(&p.pid).map_or(0, |before| time.saturating_sub(*before));
            used.insert(p.pid, time);
            let app = apps.entry((mine.contains(&p.pid), p.name.clone())).or_default();
            (app.0, app.1, app.2) = (app.0 + mem, app.1 + spent, app.2 + 1);
        }
        (self.total, self.idle, self.used) = (total, idle, used);
        let percent = |time: u64| if measured { (time as f64 * 1000.0 / dt as f64).round() / 10.0 } else { 0.0 };
        let mine_mem: u64 = apps.iter().filter(|(k, _)| k.0).map(|(_, v)| v.0).sum();
        let mine_time: u64 = apps.iter().filter(|(k, _)| k.0).map(|(_, v)| v.1).sum();
        let (mem_total, mem_free) = os::memory();
        let mut list: Vec<(u64, Value)> = apps.into_iter().map(|((own, name), (mem, time, count))| (mem, json!([name, mem >> 20, percent(time), count, own, !own && !protected(&name)]))).collect();
        list.sort_by(|a, b| b.0.cmp(&a.0));
        json!({
            "memory": [mine_mem >> 20, mem_total >> 20, mem_free >> 20],
            "cpu": if measured { json!([percent(mine_time), percent(dt.saturating_sub(di))]) } else { Value::Null },
            "disks": os::disks().into_iter().map(|(name, total, free)| json!([name, total >> 30, free >> 30])).collect::<Vec<_>>(),
            "apps": list.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        })
    }
}

/// Names of the running apps he may close
pub fn running() -> Vec<String> {
    let all = os::processes();
    let mine = ours(&all);
    let mut names: Vec<String> = all.into_iter().filter(|p| !mine.contains(&p.pid) && !protected(&p.name)).map(|p| p.name).collect();
    names.sort();
    names.dedup();
    names
}

/// Closes every process of one app, what he sees is what he gets told
pub fn end(name: &str) -> String {
    if protected(name) {
        return format!("{name} is part of Windows or of Zwake, I will not close it");
    }
    let all = os::processes();
    let mine = ours(&all);
    let found: Vec<u32> = all.iter().filter(|p| p.name == name && !mine.contains(&p.pid)).map(|p| p.pid).collect();
    let closed = found.iter().filter(|&&pid| os::kill(pid)).count();
    match (closed, found.len()) {
        (_, 0) => format!("{name} is not running any more"),
        (0, _) => format!("Windows would not let me close {name}"),
        (a, b) if a == b => format!("Closed {name}"),
        (a, b) => format!("Closed {a} of {b} {name}, Windows kept the rest"),
    }
}

#[cfg(windows)]
mod os {
    use super::Process;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess};

    const ZERO: FILETIME = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };

    fn ticks(t: FILETIME) -> u64 {
        u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
    }

    pub fn processes() -> Vec<Process> {
        let mut found = Vec::new();
        // SAFETY: the entry carries its own size and the snapshot handle is closed once
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot as isize == -1 {
                return found;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more != 0 {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                found.push(Process { pid: entry.th32ProcessID, parent: entry.th32ParentProcessID, name: String::from_utf16_lossy(&entry.szExeFile[..len]) });
                more = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        found
    }

    /// (bytes of memory, CPU time so far), None for processes Windows keeps to itself
    pub fn cost(pid: u32) -> Option<(u64, u64)> {
        // SAFETY: plain out parameters of the right type, the handle is checked and closed once
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut memory: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            let got = K32GetProcessMemoryInfo(process, &mut memory, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
            let (mut start, mut exit, mut kernel, mut user) = (ZERO, ZERO, ZERO, ZERO);
            let timed = GetProcessTimes(process, &mut start, &mut exit, &mut kernel, &mut user);
            CloseHandle(process);
            (got != 0 && timed != 0).then(|| (memory.WorkingSetSize as u64, ticks(kernel) + ticks(user)))
        }
    }

    /// (all CPU time, idle time) over every core
    pub fn cpu_times() -> (u64, u64) {
        let (mut idle, mut kernel, mut user) = (ZERO, ZERO, ZERO);
        // SAFETY: three out parameters, kernel time already holds the idle time
        let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        if ok == 0 { (0, 0) } else { (ticks(kernel) + ticks(user), ticks(idle)) }
    }

    /// (all, free) bytes of memory
    pub fn memory() -> (u64, u64) {
        // SAFETY: the struct carries its own size
        unsafe {
            let mut status: MEMORYSTATUSEX = std::mem::zeroed();
            status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut status) == 0 { (0, 0) } else { (status.ullTotalPhys, status.ullAvailPhys) }
        }
    }

    pub fn disks() -> Vec<(String, u64, u64)> {
        // SAFETY: each root is a zero ended string, the three sizes are out parameters
        unsafe {
            let mask = GetLogicalDrives();
            (0..26u8)
                .filter(|i| mask & (1 << i) != 0)
                .filter_map(|i| {
                    let root = [u16::from(b'A' + i), u16::from(b':'), u16::from(b'\\'), 0];
                    // 3 is a fixed disk, sticks and network drives can stall the window
                    if GetDriveTypeW(root.as_ptr()) != 3 {
                        return None;
                    }
                    let (mut mine, mut total, mut free) = (0, 0, 0);
                    (GetDiskFreeSpaceExW(root.as_ptr(), &mut mine, &mut total, &mut free) != 0).then(|| (format!("{}:", char::from(b'A' + i)), total, free))
                })
                .collect()
        }
    }

    pub fn kill(pid: u32) -> bool {
        // SAFETY: the handle is checked and closed once
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if process.is_null() {
                return false;
            }
            let ok = TerminateProcess(process, 1);
            CloseHandle(process);
            ok != 0
        }
    }
}

#[cfg(not(windows))]
mod os {
    pub fn processes() -> Vec<super::Process> {
        Vec::new()
    }
    pub fn cost(_: u32) -> Option<(u64, u64)> {
        None
    }
    pub fn cpu_times() -> (u64, u64) {
        (0, 0)
    }
    pub fn memory() -> (u64, u64) {
        (0, 0)
    }
    pub fn disks() -> Vec<(String, u64, u64)> {
        Vec::new()
    }
    pub fn kill(_: u32) -> bool {
        false
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn reads_the_laptop_and_closes_only_what_was_named() {
        let mut sampler = Sampler::default();
        assert_eq!(sampler.sample()["cpu"], Value::Null);
        // a copy under its own name, so nothing else on the laptop can be hit
        let name = format!("zwake-end-test-{}.exe", std::process::id());
        let copy = std::env::temp_dir().join(&name);
        std::fs::copy(std::path::Path::new(&std::env::var("SystemRoot").unwrap()).join("System32/ping.exe"), &copy).unwrap();
        let mut child = azaro_zwake::link::new_hidden(&copy).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let seen = sampler.sample();
        assert!(seen["cpu"].is_array() && seen["memory"][1].as_u64() > Some(0) && !seen["disks"].as_array().unwrap().is_empty());
        let row = seen["apps"].as_array().unwrap().iter().find(|a| a[0] == name.as_str()).expect("listed").clone();
        assert_eq!((row[4].as_bool(), row[5].as_bool()), (Some(true), Some(false)), "what Zwake started is its own");
        assert!(end("csrss.exe").contains("will not") && end("explorer.exe").contains("will not"));
        assert!(end(&name).contains("not running"), "its own processes are never closed from the list");
        assert!(os::kill(child.id()));
        child.wait().unwrap();
        let _ = std::fs::remove_file(copy);
    }
}
