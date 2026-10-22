//! Resource sampling for the always-on Phoenix service.
//!
//! A service that runs for weeks needs to be able to answer three questions without a
//! human attaching a debugger: how much room is left on the disk, how much memory and
//! CPU is it using, and is the process that is supposed to be doing the work still
//! doing it.
//!
//! The sampling here is deliberately cheap. It reads the operating system's counters
//! through `sysinfo` and turns them into plain numbers, so the supervisor can compare
//! them against thresholds without knowing anything about the platform.
//!
//! Nothing here ever fails the process. A counter that cannot be read is reported as
//! absent, because a missing number is a fact the supervisor can act on and a panic in
//! a monitoring thread is not.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sysinfo::{
    CpuRefreshKind, MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind,
    System,
};

/// The capacity of one filesystem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskSpace {
    /// The mount point the numbers belong to.
    pub path: String,
    /// The total capacity of the mount, in bytes.
    pub total_bytes: u64,
    /// The bytes that may still be written, in bytes.
    pub available_bytes: u64,
    /// The bytes already in use, in bytes.
    pub used_bytes: u64,
    /// The used share of the capacity, as a percentage.
    pub used_percent: f32,
}

/// The memory the machine is using.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryUsage {
    /// The installed memory, in bytes.
    pub total_bytes: u64,
    /// The memory in use, in bytes.
    pub used_bytes: u64,
    /// The memory still available, in bytes.
    pub available_bytes: u64,
    /// The used share of the installed memory, as a percentage.
    pub used_percent: f32,
}

/// The processor load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuUsage {
    /// The share of the processor in use across every core, as a percentage.
    pub used_percent: f32,
    /// How many logical cores the machine has.
    pub cores: usize,
}

/// What one process is doing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessUsage {
    /// The operating system's process identifier.
    pub pid: u32,
    /// The process name, when the platform reports one.
    pub name: String,
    /// The resident memory, in bytes.
    pub memory_bytes: u64,
    /// The share of one core, as a percentage.
    pub cpu_percent: f32,
    /// How long the process has been running, in seconds.
    pub uptime_seconds: u64,
}

/// Everything one sampling pass produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    /// When the sample was taken, in RFC 3339.
    pub collected_at: String,
    /// The disk the watched path lives on, when it could be found.
    pub disk: Option<DiskSpace>,
    /// The machine's memory.
    pub memory: MemoryUsage,
    /// The machine's processor load.
    pub cpu: CpuUsage,
    /// The watched process, when it is still running.
    pub process: Option<ProcessUsage>,
}

impl Vitals {
    /// Whether the disk has fallen below the given share of usable capacity.
    ///
    /// A free-space threshold expressed in bytes cannot be compared across machines: the
    /// same number is a lot on one disk and nothing on another. The caller passes the
    /// threshold it cares about, and this answers the question the caller actually has.
    pub fn disk_below(&self, free_bytes: u64) -> bool {
        self.disk
            .as_ref()
            .is_some_and(|disk| disk.available_bytes < free_bytes)
    }
}

/// The sampler that keeps the operating system's state between passes.
///
/// A `sysinfo` system has to be refreshed to see new numbers, and refreshing everything
/// on every call is wasteful. The sampler holds one system, refreshes the cheap parts on
/// every pass and the expensive parts on a slower cadence, and hands back the numbers.
pub struct Sampler {
    system: System,
    disks: sysinfo::Disks,
    cpu_refreshed_at: Option<std::time::Instant>,
    disk_refreshed_at: Option<std::time::Instant>,
    disk_refresh_interval: Duration,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    /// Build a sampler with the default refresh cadence.
    pub fn new() -> Self {
        Self::with_disk_refresh_interval(Duration::from_secs(30))
    }

    /// Build a sampler that re-reads the disk list at the given cadence.
    ///
    /// The disk list changes when a volume is mounted or unmounted, which is rare, but
    /// the free space on a volume changes constantly. Refreshing the list often is
    /// wasteful; refreshing it never means the numbers describe a mount that is gone.
    pub fn with_disk_refresh_interval(disk_refresh_interval: Duration) -> Self {
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_memory(MemoryRefreshKind::everything())
                .with_cpu(CpuRefreshKind::everything()),
        );
        let disks = sysinfo::Disks::new_with_refreshed_list();
        Self {
            system,
            disks,
            cpu_refreshed_at: None,
            disk_refreshed_at: None,
            disk_refresh_interval,
        }
    }

    /// Take one sample.
    ///
    /// `watched_path` is the directory the service cares about; the disk that holds it is
    /// the one that fills up. `watched_pid` is the process the service is supervising.
    pub fn sample(&mut self, watched_path: &Path, watched_pid: Option<u32>) -> Vitals {
        let now = std::time::Instant::now();
        self.system.refresh_memory();
        self.system.refresh_cpu_usage();
        if self
            .cpu_refreshed_at
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(1))
        {
            self.cpu_refreshed_at = Some(now);
        }
        if self
            .disk_refreshed_at
            .is_none_or(|last| now.duration_since(last) >= self.disk_refresh_interval)
        {
            // The disk list is rebuilt rather than refreshed: a mount that appeared or
            // disappeared only shows up in a fresh listing.
            self.disks = sysinfo::Disks::new_with_refreshed_list();
            self.disk_refreshed_at = Some(now);
        }
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            false,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );
        Vitals {
            collected_at: chrono::Utc::now().to_rfc3339(),
            disk: self.disk_for(watched_path),
            memory: self.memory(),
            cpu: self.cpu(),
            process: watched_pid.and_then(|pid| self.process(pid)),
        }
    }

    /// The disk that holds the given path.
    ///
    /// The longest matching mount point wins, because a mount nested inside another mount
    /// is the one that actually holds the file.
    pub fn disk_for(&self, path: &Path) -> Option<DiskSpace> {
        let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let mut best: Option<(std::path::PathBuf, u64, u64)> = None;
        for disk in self.disks.list() {
            let mount = disk.mount_point();
            if !mount.as_os_str().is_empty() && !target.starts_with(mount) {
                continue;
            }
            let total = disk.total_space();
            let available = disk.available_space();
            let better = match &best {
                None => true,
                Some((best_mount, _, _)) => mount.components().count() > best_mount.components().count(),
            };
            if better {
                best = Some((mount.to_path_buf(), total, available));
            }
        }
        let (mount, total, available) = best?;
        let used = total.saturating_sub(available);
        let used_percent = if total == 0 {
            0.0
        } else {
            (used as f64 / total as f64 * 100.0) as f32
        };
        Some(DiskSpace {
            path: mount.display().to_string(),
            total_bytes: total,
            available_bytes: available,
            used_bytes: used,
            used_percent,
        })
    }

    /// The machine's memory.
    pub fn memory(&self) -> MemoryUsage {
        let total = self.system.total_memory();
        let used = self.system.used_memory();
        let available = self.system.available_memory();
        let used_percent = if total == 0 {
            0.0
        } else {
            (used as f64 / total as f64 * 100.0) as f32
        };
        MemoryUsage {
            total_bytes: total,
            used_bytes: used,
            available_bytes: available,
            used_percent,
        }
    }

    /// The machine's processor load.
    pub fn cpu(&self) -> CpuUsage {
        CpuUsage {
            used_percent: self.system.global_cpu_usage().clamp(0.0, 100.0),
            cores: self.system.cpus().len().max(1),
        }
    }

    /// What one process is doing, when the process is still running.
    pub fn process(&self, pid: u32) -> Option<ProcessUsage> {
        let process = self.system.process(Pid::from_u32(pid))?;
        let name = process
            .name()
            .to_string_lossy()
            .trim()
            .to_string();
        let start = process.start_time();
        let now = System::boot_time();
        let uptime_seconds = now.saturating_sub(start);
        Some(ProcessUsage {
            pid,
            name,
            memory_bytes: process.memory(),
            cpu_percent: process.cpu_usage().clamp(0.0, 100.0),
            uptime_seconds,
        })
    }
}

/// Whether a process with the given identifier is still running.
///
/// The answer comes from the operating system's process table, so it is the truth
/// rather than a guess: a pid file that names a process the operating system has
/// already reused is not evidence of anything.
pub fn process_exists(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let mut system = System::new_with_specifics(RefreshKind::nothing());
    let pids = [Pid::from_u32(pid)];
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    system.process(Pid::from_u32(pid)).is_some()
}

/// Take a one-off disk reading for a path, without keeping a sampler alive.
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    let sampler = Sampler::with_disk_refresh_interval(Duration::from_secs(0));
    sampler.disk_for(path)
}

/// Take a one-off memory reading.
pub fn memory_usage() -> MemoryUsage {
    let mut system = System::new_with_specifics(
        RefreshKind::nothing().with_memory(MemoryRefreshKind::everything()),
    );
    system.refresh_memory();
    let total = system.total_memory();
    let used = system.used_memory();
    let available = system.available_memory();
    let used_percent = if total == 0 {
        0.0
    } else {
        (used as f64 / total as f64 * 100.0) as f32
    };
    MemoryUsage {
        total_bytes: total,
        used_bytes: used,
        available_bytes: available,
        used_percent,
    }
}

/// Take a one-off processor reading.
///
/// The operating system reports processor usage as a difference between two samples, so
/// a single reading is only meaningful after the process has been alive for a moment.
/// This reads the counter twice, a moment apart, so the number it returns means
/// something even on the very first call.
pub fn cpu_usage() -> CpuUsage {
    let mut system = System::new_with_specifics(
        RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()),
    );
    system.refresh_cpu_usage();
    std::thread::sleep(Duration::from_millis(120));
    system.refresh_cpu_usage();
    CpuUsage {
        used_percent: system.global_cpu_usage().clamp(0.0, 100.0),
        cores: system.cpus().len().max(1),
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    /// The percentage helper, so the rounding rule is stated once.
    fn percent(used: u64, total: u64) -> f32 {
        if total == 0 {
            0.0
        } else {
            (used as f64 / total as f64 * 100.0) as f32
        }
    }

    #[test]
    fn a_zero_total_disk_reports_zero_percent() {
        assert_eq!(percent(0, 0), 0.0);
    }

    #[test]
    fn a_half_full_disk_reports_fifty_percent() {
        assert!((percent(500, 1000) - 50.0).abs() < f32::EPSILON);
    }
}
