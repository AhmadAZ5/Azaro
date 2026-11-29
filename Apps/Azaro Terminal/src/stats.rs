//! Whole PC CPU, GPU and RAM, and how much of it this app and its agents use.

#[derive(Clone, Copy, Default)]
pub struct Stats {
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub ram_total: u64,
    pub ram_used: u64,
    /// The terminal process alone.
    pub own_bytes: u64,
    /// The shells and agents running in its panes, with everything they started.
    pub agents_bytes: u64,
    pub own_cpu: Option<f32>,
}

/// Busy share of a time span. CPU needs two readings: the first one only sets the baseline.
fn percent(busy: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (busy as f64 / total as f64 * 100.0).clamp(0.0, 100.0) as f32)
}

/// GPU use the way Task Manager shows it: the 3D engine load summed per adapter, then the busiest adapter.
fn busiest_gpu(items: &[(String, f64)]) -> Option<f32> {
    let mut per: Vec<(&str, f64)> = Vec::new();
    for (name, v) in items {
        let luid = name.split("luid_").nth(1).and_then(|s| s.split("_phys").next()).unwrap_or("");
        match per.iter_mut().find(|(l, _)| *l == luid) {
            Some((_, sum)) => *sum += v,
            None => per.push((luid, *v)),
        }
    }
    per.iter().map(|(_, v)| v.clamp(0.0, 100.0) as f32).reduce(f32::max)
}

#[derive(Default)]
pub struct Reader {
    /// (busy, total) CPU time of the whole PC, and this process's CPU time, at the last reading.
    last: Option<(u64, u64, u64)>,
    #[cfg(windows)]
    gpu: Option<win::Gpu>,
}

impl Reader {
    pub fn read(&mut self, own_bytes: u64, agents_bytes: u64) -> Stats {
        let mut s = Stats { own_bytes, agents_bytes, ..Default::default() };
        #[cfg(windows)]
        {
            if let Some((busy, total, mine)) = win::cpu_times() {
                if let Some((b0, t0, m0)) = self.last {
                    s.cpu = percent(busy.saturating_sub(b0), total.saturating_sub(t0));
                    s.own_cpu = percent(mine.saturating_sub(m0), total.saturating_sub(t0));
                }
                self.last = Some((busy, total, mine));
            }
            (s.ram_total, s.ram_used) = win::ram().unwrap_or((0, 0));
            if self.gpu.is_none() {
                self.gpu = win::Gpu::open();
            }
            s.gpu = self.gpu.as_ref().and_then(|g| busiest_gpu(&g.read()));
        }
        s
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Performance::*;
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};

    fn ticks(f: FILETIME) -> u64 {
        (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
    }

    /// Busy and total CPU time of the PC (all cores), and this process's CPU time.
    pub fn cpu_times() -> Option<(u64, u64, u64)> {
        unsafe {
            let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0 {
                return None;
            }
            // kernel time already includes idle time
            let total = ticks(kernel) + ticks(user);
            let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            let mine = if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) != 0 { ticks(k) + ticks(u) } else { 0 };
            Some((total - ticks(idle), total, mine))
        }
    }

    pub fn ram() -> Option<(u64, u64)> {
        unsafe {
            let mut m: MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            (GlobalMemoryStatusEx(&mut m) != 0).then(|| (m.ullTotalPhys, m.ullTotalPhys - m.ullAvailPhys))
        }
    }

    /// Windows' own GPU engine counters, so no vendor tool or process has to run.
    pub struct Gpu {
        query: PDH_HQUERY,
        counter: PDH_HCOUNTER,
    }

    impl Gpu {
        pub fn open() -> Option<Gpu> {
            unsafe {
                let mut query = std::ptr::null_mut();
                if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                    return None;
                }
                let path: Vec<u16> = "\\GPU Engine(*engtype_3D)\\Utilization Percentage".encode_utf16().chain(Some(0)).collect();
                // made before adding the counter so a failure below still closes the query
                let mut g = Gpu { query, counter: std::ptr::null_mut() };
                if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut g.counter) != 0 {
                    return None;
                }
                PdhCollectQueryData(query);
                Some(g)
            }
        }

        /// (instance name, percent) for every 3D engine, since the last read.
        pub fn read(&self) -> Vec<(String, f64)> {
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return Vec::new();
                }
                let (mut size, mut count) = (0u32, 0u32);
                if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, std::ptr::null_mut()) != PDH_MORE_DATA {
                    return Vec::new();
                }
                // the names live in the same buffer after the items, so it is sized in bytes and kept 8 byte aligned
                let mut buf = vec![0u64; (size as usize).div_ceil(8)];
                let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, items) != 0 {
                    return Vec::new();
                }
                (0..count as usize)
                    .map(|i| &*items.add(i))
                    .filter(|it| it.FmtValue.CStatus == 0 && !it.szName.is_null())
                    .map(|it| {
                        let len = (0..).take_while(|&j| *it.szName.add(j) != 0).count();
                        (String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, len)), it.FmtValue.Anonymous.doubleValue)
                    })
                    .collect()
            }
        }
    }

    impl Drop for Gpu {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maths() {
        assert_eq!(percent(25, 100), Some(25.0));
        assert_eq!(percent(5, 0), None);
        assert_eq!(percent(150, 100), Some(100.0));
        let n = |s: &str, v: f64| (format!("pid_1_luid_0x00000000_{s}_phys_0_eng_0_engtype_3D"), v);
        // two processes on the NVIDIA adapter add up, the Intel one is less busy
        assert_eq!(busiest_gpu(&[n("0x0001CACA", 20.0), n("0x0001CACA", 15.0), n("0x0000BEEF", 30.0)]), Some(35.0));
        assert_eq!(busiest_gpu(&[]), None);
    }

    #[cfg(windows)]
    #[test]
    fn reads_this_pc() {
        let mut r = Reader::default();
        r.read(0, 0);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let s = r.read(1, 2);
        assert!(s.ram_total > 0 && s.ram_used > 0 && s.ram_used <= s.ram_total);
        assert!(s.cpu.is_some_and(|c| (0.0..=100.0).contains(&c)));
        assert_eq!((s.own_bytes, s.agents_bytes), (1, 2));
    }
}
