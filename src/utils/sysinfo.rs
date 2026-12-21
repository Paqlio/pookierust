#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct ProcessStats {
    pub memory_used: u64,
    pub memory_total: u64,
    pub cpu_percent: f32,
    pub threads: u64,
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    use super::ProcessStats;

    fn memory() -> (u64, u64) {
        let rss = fs::read_to_string("/proc/self/statm")
            .ok()
            .and_then(|text| text.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()))
            .unwrap_or(0)
            .saturating_mul(4096);
        let total = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|line| line.starts_with("MemTotal:"))
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|v| v.parse::<u64>().ok())
            })
            .unwrap_or(0)
            .saturating_mul(1024);
        (rss, total)
    }

    fn cpu_ticks() -> Option<u64> {
        let text = fs::read_to_string("/proc/self/stat").ok()?;
        let close = text.rfind(')')?;
        let fields: Vec<&str> = text[close + 1..].split_whitespace().collect();
        let utime = fields.get(11)?.parse::<u64>().ok()?;
        let stime = fields.get(12)?.parse::<u64>().ok()?;
        Some(utime.saturating_add(stime))
    }

    fn threads() -> u64 {
        fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|line| line.starts_with("Threads:"))
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|v| v.parse::<u64>().ok())
            })
            .unwrap_or(0)
    }

    fn cpu_percent(ticks: u64) -> f32 {
        static SAMPLE: OnceLock<Mutex<Option<(u64, Instant)>>> = OnceLock::new();
        let state = SAMPLE.get_or_init(|| Mutex::new(None));
        let Ok(mut guard) = state.lock() else {
            return 0.0;
        };
        let now = Instant::now();
        let previous = *guard;
        *guard = Some((ticks, now));
        let Some((old_ticks, old_at)) = previous else {
            return 0.0;
        };
        let elapsed = now.duration_since(old_at).as_secs_f32();
        if elapsed <= 0.0 {
            return 0.0;
        }
        let delta_ticks = ticks.saturating_sub(old_ticks) as f32;
        (delta_ticks / 100.0) / elapsed * 100.0
    }

    pub fn stats() -> ProcessStats {
        let (memory_used, memory_total) = memory();
        let ticks = cpu_ticks();
        let cpu_percent = ticks.map(cpu_percent).unwrap_or(0.0);
        ProcessStats {
            memory_used,
            memory_total,
            cpu_percent,
            threads: threads(),
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    use super::ProcessStats;

    fn filetime_value(value: FILETIME) -> u64 {
        ((value.dwHighDateTime as u64) << 32) | value.dwLowDateTime as u64
    }

    fn memory() -> (u64, u64) {
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            PageFaultCount: 0,
            PeakWorkingSetSize: 0,
            WorkingSetSize: 0,
            QuotaPeakPagedPoolUsage: 0,
            QuotaPagedPoolUsage: 0,
            QuotaPeakNonPagedPoolUsage: 0,
            QuotaNonPagedPoolUsage: 0,
            PagefileUsage: 0,
            PeakPagefileUsage: 0,
        };
        let cb = counters.cb;
        let used = unsafe {
            if GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, cb) != 0 {
                counters.WorkingSetSize as u64
            } else {
                0
            }
        };
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            dwMemoryLoad: 0,
            ullTotalPhys: 0,
            ullAvailPhys: 0,
            ullTotalPageFile: 0,
            ullAvailPageFile: 0,
            ullTotalVirtual: 0,
            ullAvailVirtual: 0,
            ullAvailExtendedVirtual: 0,
        };
        let total = unsafe {
            if GlobalMemoryStatusEx(&mut status) != 0 {
                status.ullTotalPhys
            } else {
                0
            }
        };
        (used, total)
    }

    fn cpu_time() -> Option<u64> {
        let handle = unsafe { GetCurrentProcess() };
        let zero = || FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut creation = zero();
        let mut exit = zero();
        let mut kernel = zero();
        let mut user = zero();
        let ok = unsafe {
            GetProcessTimes(
                handle,
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return None;
        }
        Some(filetime_value(kernel).saturating_add(filetime_value(user)))
    }

    fn cpu_percent(ticks: u64) -> f32 {
        static SAMPLE: OnceLock<Mutex<Option<(u64, Instant)>>> = OnceLock::new();
        let state = SAMPLE.get_or_init(|| Mutex::new(None));
        let Ok(mut guard) = state.lock() else {
            return 0.0;
        };
        let now = Instant::now();
        let previous = *guard;
        *guard = Some((ticks, now));
        let Some((old_ticks, old_at)) = previous else {
            return 0.0;
        };
        let elapsed = now.duration_since(old_at).as_secs_f32();
        if elapsed <= 0.0 {
            return 0.0;
        }
        let delta = ticks.saturating_sub(old_ticks) as f32 / 10_000_000.0;
        delta / elapsed * 100.0
    }

    pub fn stats() -> ProcessStats {
        let (memory_used, memory_total) = memory();
        let cpu_percent = cpu_time().map(cpu_percent).unwrap_or(0.0);
        ProcessStats {
            memory_used,
            memory_total,
            cpu_percent,
            threads: 0,
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::ProcessStats;

    pub fn stats() -> ProcessStats {
        ProcessStats::default()
    }
}

pub fn stats() -> ProcessStats {
    imp::stats()
}
