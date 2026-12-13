//! How much memory and CPU the browser is using, read from the operating system.
//!
//! Memory is the browser's resident memory (on Windows the working set, close to Task
//! Manager's "Memory" column; on a Mac the physical footprint, as in Activity Monitor).
//! CPU is the share of the whole machine used since the last reading, as Task Manager
//! shows it: 100% means every core is busy.

use std::time::{Duration, Instant};

/// One reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usage {
    pub memory_bytes: u64,
    /// Share of all CPU cores, 0 to 100.
    pub cpu_percent: f32,
}

impl Usage {
    /// Short text for the window title, like "182 MB · CPU 3%".
    pub fn label(&self) -> String {
        format!(
            "{} MB · CPU {:.0}%",
            self.memory_bytes / (1024 * 1024),
            self.cpu_percent
        )
    }
}

/// Takes readings, remembering the last one so CPU use can be worked out between them.
pub struct Meter {
    last: Option<(Instant, Duration)>,
    cores: u32,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            last: None,
            cores: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
        }
    }
}

impl Meter {
    /// Read memory and CPU now. CPU is 0 on the first reading. None if the system would
    /// not say.
    pub fn read(&mut self) -> Option<Usage> {
        let now = Instant::now();
        let cpu_time = os::cpu_time()?;
        let memory_bytes = os::memory_bytes()?;
        let cpu_percent = match self.last.replace((now, cpu_time)) {
            Some((then, before)) => {
                let wall = now.duration_since(then).as_secs_f32() * self.cores as f32;
                let used = cpu_time.saturating_sub(before).as_secs_f32();
                if wall > 0.0 {
                    (used / wall * 100.0).min(100.0)
                } else {
                    0.0
                }
            }
            None => 0.0,
        };
        Some(Usage {
            memory_bytes,
            cpu_percent,
        })
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
mod os {
    use std::time::Duration;

    /// User plus system CPU time of the whole process, all threads.
    pub fn cpu_time() -> Option<Duration> {
        // SAFETY: getrusage only writes into the struct it is given.
        let usage = unsafe {
            let mut usage = std::mem::zeroed::<libc::rusage>();
            if libc::getrusage(libc::RUSAGE_SELF, &mut usage) != 0 {
                return None;
            }
            usage
        };
        let time = |t: libc::timeval| {
            Duration::from_secs(t.tv_sec as u64) + Duration::from_micros(t.tv_usec as u64)
        };
        Some(time(usage.ru_utime) + time(usage.ru_stime))
    }

    #[cfg(target_os = "linux")]
    pub fn memory_bytes() -> Option<u64> {
        // "VmRSS:   123456 kB"
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
        let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb * 1024)
    }

    #[cfg(target_os = "macos")]
    pub fn memory_bytes() -> Option<u64> {
        // SAFETY: proc_pid_rusage writes a rusage_info_v2 into the struct it is given.
        unsafe {
            let mut info = std::mem::zeroed::<libc::rusage_info_v2>();
            let result = libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V2,
                (&raw mut info).cast::<libc::rusage_info_t>(),
            );
            (result == 0).then_some(info.ri_phys_footprint)
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub fn memory_bytes() -> Option<u64> {
        None
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod os {
    use std::time::Duration;

    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    /// User plus kernel CPU time of the whole process, all threads.
    pub fn cpu_time() -> Option<Duration> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: GetProcessTimes only writes into the four structs it is given, and
        // GetCurrentProcess returns a handle that needs no closing.
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return None;
        }
        // FILETIME counts 100-nanosecond steps.
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        Some(Duration::from_nanos((ticks(kernel) + ticks(user)) * 100))
    }

    pub fn memory_bytes() -> Option<u64> {
        // SAFETY: GetProcessMemoryInfo writes at most `cb` bytes into the struct.
        unsafe {
            let mut counters = std::mem::zeroed::<PROCESS_MEMORY_COUNTERS>();
            counters.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let ok = GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb);
            (ok != 0).then_some(counters.WorkingSetSize as u64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_are_sensible() {
        let mut meter = Meter::default();
        let first = meter.read().expect("memory and CPU can be read");
        assert!(first.memory_bytes > 1024 * 1024);
        assert_eq!(first.cpu_percent, 0.0);
        // Keep a core busy for a moment so there is some CPU time to see.
        let start = Instant::now();
        let mut x = 0u64;
        while start.elapsed() < Duration::from_millis(100) {
            x = std::hint::black_box(x.wrapping_add(1));
        }
        let second = meter.read().unwrap();
        assert!(second.cpu_percent > 0.0 && second.cpu_percent <= 100.0);
        assert!(second.label().contains("MB · CPU"));
    }
}
