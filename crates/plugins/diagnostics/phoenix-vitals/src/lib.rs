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

use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sysinfo::{
    CpuRefreshKind, MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind,
    System,
};

mod plugin;
pub use plugin::VitalsPlugin;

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

/// One mounted filesystem as the host monitor reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemDisk {
    /// The mount point.
    pub mount: String,
    /// The device or volume name the OS reports for the mount.
    pub device: String,
    /// The filesystem type ("NTFS", "ext4"), when the OS reports one.
    pub filesystem: String,
    /// The total capacity of the mount, in bytes.
    pub total_bytes: u64,
    /// The bytes already in use, in bytes.
    pub used_bytes: u64,
    /// The bytes that may still be written, in bytes.
    pub free_bytes: u64,
    /// The used share of the capacity, as a percentage.
    pub used_percent: f32,
    /// Whether the mount refuses writes, when the OS reports it.
    pub read_only: Option<bool>,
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

/// The swap (paging file) the machine is using.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwapUsage {
    /// The total swap capacity, in bytes. Zero when the host has no swap.
    pub total_bytes: u64,
    /// The swap in use, in bytes.
    pub used_bytes: u64,
    /// The swap still available, in bytes.
    pub available_bytes: u64,
    /// The used share of the swap, as a percentage. Zero when there is no swap.
    pub used_percent: f32,
}

/// One logical processor's load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuCoreUsage {
    /// The core index.
    pub core: usize,
    /// The share of this core in use, as a percentage.
    pub percent: f32,
    /// This core's current frequency in MHz, when reported.
    pub frequency_mhz: Option<u64>,
}

/// The processor load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuUsage {
    /// The share of the processor in use across every core, as a percentage.
    pub used_percent: f32,
    /// How many logical cores the machine has.
    pub cores: usize,
    /// The physical core count, when reported by the OS.
    pub physical_cores: Option<usize>,
    /// Current CPU frequency in MHz, when available.
    pub frequency_mhz: Option<u64>,
    /// The lowest per-core frequency observed in this sample, when reported.
    pub min_frequency_mhz: Option<u64>,
    /// The highest per-core frequency observed in this sample, when reported.
    pub max_frequency_mhz: Option<u64>,
    /// CPU load average over 1, 5, and 15 minutes, when supported.
    pub load: SystemLoadAverage,
    /// Per-core usage for this sample.
    pub per_core: Vec<CpuCoreUsage>,
}

/// CPU load average over time windows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemLoadAverage {
    /// 1-minute load average.
    pub one: f32,
    /// 5-minute load average.
    pub five: f32,
    /// 15-minute load average.
    pub fifteen: f32,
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
    /// This process's share of total installed memory, as a percentage.
    pub memory_percent: f32,
    /// The share of one core, as a percentage.
    pub cpu_percent: f32,
    /// How long the process has been running, in seconds.
    pub uptime_seconds: u64,
    /// The OS-reported process state ("Run", "Sleep", "Idle", ...), when reported.
    pub status: String,
}

/// A single GPU on the system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemGpu {
    /// Index of this GPU (for multi-GPU systems).
    pub index: usize,
    /// Device name as reported by the GPU driver.
    pub name: String,
    /// Vendor identifier (e.g., "NVIDIA", "AMD", "Intel").
    pub vendor: String,
    /// GPU utilization percentage, when reported.
    pub utilization_percent: Option<f32>,
    /// Used GPU memory in MiB, when reported.
    pub memory_used_mb: Option<u64>,
    /// Total GPU memory in MiB, when reported.
    pub memory_total_mb: Option<u64>,
    /// GPU memory usage percentage, when reported.
    pub memory_percent: Option<f32>,
    /// GPU temperature in Celsius, when reported.
    pub temperature_c: Option<f32>,
    /// Source of the telemetry (e.g., "nvidia-smi", "cim", "perfmon").
    pub source: String,
}

/// Per-network-interface state and counters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemNetworkInterface {
    /// Interface name (e.g., "Ethernet", "Wi-Fi").
    pub name: String,
    /// Whether the interface has an address configured (the closest sysinfo
    /// reports to "up"; a link-speed query is not part of the sysinfo API).
    pub is_up: bool,
    /// Link speed in Mbps, when reported. Not reported by sysinfo.
    pub speed_mbps: Option<u64>,
    /// IPv4 addresses configured on the interface.
    pub ipv4: Vec<String>,
    /// IPv6 addresses configured on the interface.
    pub ipv6: Vec<String>,
    /// Total bytes sent through this interface.
    pub bytes_sent: u64,
    /// Total bytes received by this interface.
    pub bytes_recv: u64,
    /// Total packets sent through this interface.
    pub packets_sent: u64,
    /// Total packets received by this interface.
    pub packets_recv: u64,
}

/// Network state snapshot for the whole system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemNetwork {
    /// Total bytes sent across all interfaces since boot.
    pub bytes_sent: u64,
    /// Total bytes received across all interfaces since boot.
    pub bytes_recv: u64,
    /// Current upload rate in Mbps.
    pub upload_mbps: f32,
    /// Current download rate in Mbps.
    pub download_mbps: f32,
    /// Per-interface details.
    pub interfaces: Vec<SystemNetworkInterface>,
}

/// Internet connectivity probe result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemInternet {
    /// Whether the internet is reachable (TCP probe succeeded).
    pub reachable: bool,
    /// Round-trip time in ms for a TCP connect probe, when available.
    pub rtt_ms: Option<f32>,
    /// The host that was probed (e.g., "1.1.1.1").
    pub host: String,
}

/// Host information snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemHostInfo {
    /// The machine's hostname.
    pub hostname: String,
    /// The operating system name.
    pub os: String,
    /// The operating system version.
    pub os_version: String,
    /// Uptime in seconds since the system booted.
    pub uptime_seconds: u64,
}

/// System alert raised by the host monitor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemAlert {
    /// A unique key for this alert type.
    pub key: String,
    /// Severity level: "warning" or "critical".
    pub severity: String,
    /// Category of the alert (e.g., "system", "disk", "network").
    pub category: String,
    /// Human-readable alert message.
    pub message: String,
    /// An optional numeric value associated with the alert.
    pub value: Option<u64>,
    /// An optional threshold that triggered the alert.
    pub threshold: Option<u64>,
    /// The timestamp when the alert was raised, in Unix epoch milliseconds.
    pub timestamp: Option<u64>,
}

/// One point of the measured history series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryPoint {
    /// When the sample was taken, in Unix epoch seconds.
    pub timestamp: u64,
    /// RAM used share, as a percentage.
    pub ram_percent: f32,
    /// Swap used share, as a percentage. Zero when the host has no swap.
    pub swap_percent: f32,
    /// CPU used share, as a percentage.
    pub cpu_percent: f32,
    /// The watched path's disk used share, as a percentage.
    pub disk_percent: f32,
    /// Upload rate in Mbps at this sample.
    pub upload_mbps: f32,
    /// Download rate in Mbps at this sample.
    pub download_mbps: f32,
    /// The first GPU's utilization, when a GPU was reported.
    pub gpu_percent: Option<f32>,
    /// Whether the internet probe succeeded at this sample.
    pub internet_reachable: Option<bool>,
    /// The internet probe's round-trip time in ms at this sample.
    pub internet_rtt_ms: Option<f32>,
}

/// Everything one sampling pass produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    /// When the sample was taken, in RFC 3339.
    pub collected_at: String,
    /// When the sample was taken, in Unix epoch seconds.
    pub epoch_seconds: u64,
    /// The disk the watched path lives on, when it could be found.
    pub disk: Option<DiskSpace>,
    /// Every filesystem the host reported, in the same shape as `disk`.
    pub disks: Vec<SystemDisk>,
    /// The machine's memory.
    pub memory: MemoryUsage,
    /// The machine's paging file.
    pub swap: SwapUsage,
    /// The machine's processor load.
    pub cpu: CpuUsage,
    /// The watched process, when it is still running.
    pub process: Option<ProcessUsage>,
    /// GPU devices installed in the system, when a telemetry source answered.
    pub gpus: Vec<SystemGpu>,
    /// Network state snapshot.
    pub network: SystemNetwork,
    /// Internet connectivity probe result.
    pub internet: SystemInternet,
    /// Host information snapshot.
    pub system: SystemHostInfo,
    /// Whether detailed host telemetry (per-process, per-disk, per-core) is
    /// available. This backend reads the OS counters directly through sysinfo,
    /// so detailed readings do not depend on a Python psutil installation.
    pub psutil_available: bool,
    /// System alerts derived from this sample's thresholds.
    pub alerts: Vec<SystemAlert>,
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

    /// Project this sample into one point of the history series.
    pub fn history_point(&self) -> HistoryPoint {
        HistoryPoint {
            timestamp: self.epoch_seconds,
            ram_percent: self.memory.used_percent,
            swap_percent: self.swap.used_percent,
            cpu_percent: self.cpu.used_percent,
            disk_percent: self.disk.as_ref().map(|d| d.used_percent).unwrap_or(0.0),
            upload_mbps: self.network.upload_mbps,
            download_mbps: self.network.download_mbps,
            gpu_percent: self.gpus.first().and_then(|gpu| gpu.utilization_percent),
            internet_reachable: Some(self.internet.reachable),
            internet_rtt_ms: self.internet.rtt_ms,
        }
    }
}

/// The TCP endpoint the internet probe connects to.
const INTERNET_PROBE_HOST: &str = "1.1.1.1";
/// The TCP port the internet probe connects to (443 answers on any reachable host).
const INTERNET_PROBE_PORT: u16 = 443;
/// How long the internet probe waits for a TCP connection.
const INTERNET_PROBE_TIMEOUT: Duration = Duration::from_millis(800);
/// How often the internet probe is re-run at most.
const INTERNET_REFRESH_INTERVAL: Duration = Duration::from_secs(10);
/// How often GPU telemetry (nvidia-smi) is re-read at most.
const GPU_REFRESH_INTERVAL: Duration = Duration::from_secs(5);
/// The smallest gap between two full sampling passes. Requests arriving inside
/// the gap receive the previous pass's numbers rather than paying for a second
/// enumeration of the process table.
const SAMPLE_MIN_INTERVAL: Duration = Duration::from_secs(1);
/// How many history points the ring buffer keeps. At the minimum sampling
/// interval this is enough for roughly twenty minutes of trend.
const HISTORY_CAPACITY: usize = 720;

/// The sampler that keeps the operating system's state between passes.
///
/// A `sysinfo` system has to be refreshed to see new numbers, and refreshing everything
/// on every call is wasteful. The sampler holds one system, refreshes the cheap parts on
/// every pass and the expensive parts on a slower cadence, and hands back the numbers.
pub struct Sampler {
    system: System,
    disks: sysinfo::Disks,
    networks: sysinfo::Networks,
    cpu_refreshed_at: Option<Instant>,
    disk_refreshed_at: Option<Instant>,
    disk_refresh_interval: Duration,
    gpus: Vec<SystemGpu>,
    gpu_refreshed_at: Option<Instant>,
    internet: SystemInternet,
    internet_refreshed_at: Option<Instant>,
    /// The byte counters and instant of the previous pass, for rate arithmetic.
    previous_network_totals: Option<(Instant, u64, u64)>,
    last_sample_at: Option<Instant>,
    last_vitals: Option<Vitals>,
    history: VecDeque<HistoryPoint>,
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
        let networks = sysinfo::Networks::new_with_refreshed_list();
        Self {
            system,
            disks,
            networks,
            cpu_refreshed_at: None,
            disk_refreshed_at: None,
            disk_refresh_interval,
            gpus: Vec::new(),
            gpu_refreshed_at: None,
            internet: SystemInternet {
                reachable: false,
                rtt_ms: None,
                host: INTERNET_PROBE_HOST.to_string(),
            },
            internet_refreshed_at: None,
            previous_network_totals: None,
            last_sample_at: None,
            last_vitals: None,
            history: VecDeque::with_capacity(HISTORY_CAPACITY),
        }
    }

    /// Take one sample, reusing a pass younger than [`SAMPLE_MIN_INTERVAL`].
    ///
    /// Several operator surfaces ask for vitals at once when a view opens. The numbers
    /// are identical within a second, and a second enumeration of the process table is
    /// not, so a fresh-enough sample is handed back rather than recomputed.
    ///
    /// `watched_path` is the directory the service cares about; the disk that holds it is
    /// the one that fills up. `watched_pid` is the process the service is supervising.
    pub fn sample(&mut self, watched_path: &Path, watched_pid: Option<u32>) -> Vitals {
        if let (Some(at), Some(vitals)) = (self.last_sample_at, self.last_vitals.as_ref()) {
            if at.elapsed() < SAMPLE_MIN_INTERVAL {
                return vitals.clone();
            }
        }
        let vitals = self.sample_fresh(watched_path, watched_pid);
        self.last_sample_at = Some(Instant::now());
        self.last_vitals = Some(vitals.clone());
        self.history.push_back(vitals.history_point());
        while self.history.len() > HISTORY_CAPACITY {
            self.history.pop_front();
        }
        vitals
    }

    /// The measured history points, oldest first, limited to the last `minutes`.
    ///
    /// The window filters what was actually sampled; it never fabricates points to fill
    /// a requested range. A service that just started has a short series, and that is
    /// what this reports.
    pub fn history(&self, minutes: u64) -> Vec<HistoryPoint> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let cutoff = now.saturating_sub(minutes.saturating_mul(60));
        self.history
            .iter()
            .filter(|point| point.timestamp >= cutoff)
            .cloned()
            .collect()
    }

    /// The top `limit` processes by CPU share, or by memory when `by_memory`.
    ///
    /// This reads the process table the last sampling pass refreshed; call [`Sampler::sample`]
    /// first so the table is current.
    pub fn top_processes(&self, limit: usize, by_memory: bool) -> Vec<ProcessUsage> {
        let total_memory = self.system.total_memory();
        let mut processes: Vec<ProcessUsage> = self
            .system
            .processes()
            .values()
            .map(|process| {
                let start = process.start_time();
                let uptime_seconds = sysinfo::System::boot_time().saturating_sub(start);
                ProcessUsage {
                    pid: process.pid().as_u32(),
                    name: process.name().to_string_lossy().trim().to_string(),
                    memory_bytes: process.memory(),
                    memory_percent: if total_memory == 0 {
                        0.0
                    } else {
                        (process.memory() as f64 / total_memory as f64 * 100.0) as f32
                    },
                    cpu_percent: process.cpu_usage().clamp(0.0, 100.0),
                    uptime_seconds,
                    status: format!("{:?}", process.status()),
                }
            })
            .collect();
        if by_memory {
            processes.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
        } else {
            processes.sort_by(|a, b| {
                b.cpu_percent
                    .partial_cmp(&a.cpu_percent)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        processes.truncate(limit);
        processes
    }

    /// One full sampling pass, ignoring the reuse window.
    fn sample_fresh(&mut self, watched_path: &Path, watched_pid: Option<u32>) -> Vitals {
        let now = Instant::now();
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
        } else {
            // The mounts did not change, but the free space on them did.
            self.disks.refresh(false);
        }
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            false,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );
        self.networks.refresh(false);
        self.refresh_gpus(now);
        self.refresh_internet(now);
        let network = self.network_snapshot(now);
        let cpus = self.system.cpus();
        let sys_load = sysinfo::System::load_average();
        let frequencies: Vec<u64> = cpus.iter().map(|cpu| cpu.frequency()).collect();
        let per_core: Vec<CpuCoreUsage> = cpus
            .iter()
            .enumerate()
            .map(|(index, cpu)| CpuCoreUsage {
                core: index,
                percent: cpu.cpu_usage().clamp(0.0, 100.0),
                frequency_mhz: Some(cpu.frequency()),
            })
            .collect();
        let memory = self.memory();
        let swap = self.swap();
        let disk = self.disk_for(watched_path);
        let disk_percent = disk.as_ref().map(|d| d.used_percent).unwrap_or(0.0);
        let gpus = self.gpus.clone();
        let internet = self.internet.clone();
        let epoch_seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let uptime_seconds = System::uptime();
        let vitals = Vitals {
            collected_at: chrono::Utc::now().to_rfc3339(),
            epoch_seconds,
            disks: self.system_disks(),
            disk,
            memory,
            swap,
            cpu: CpuUsage {
                used_percent: self.system.global_cpu_usage().clamp(0.0, 100.0),
                cores: cpus.len().max(1),
                physical_cores: self.system.physical_core_count(),
                frequency_mhz: frequencies.first().copied(),
                min_frequency_mhz: frequencies.iter().copied().min(),
                max_frequency_mhz: frequencies.iter().copied().max(),
                load: SystemLoadAverage {
                    one: sys_load.one as f32,
                    five: sys_load.five as f32,
                    fifteen: sys_load.fifteen as f32,
                },
                per_core,
            },
            process: watched_pid.and_then(|pid| self.process(pid)),
            gpus,
            network,
            internet,
            system: SystemHostInfo {
                hostname: sysinfo::System::host_name().unwrap_or_default(),
                os: sysinfo::System::name().unwrap_or_default(),
                os_version: sysinfo::System::os_version().unwrap_or_default(),
                uptime_seconds,
            },
            // Detailed per-process, per-disk and per-core readings come straight from
            // the OS counters above, so they are available regardless of psutil.
            psutil_available: true,
            alerts: Vec::new(),
        };
        let mut vitals = vitals;
        vitals.alerts = thresholds(&vitals, disk_percent);
        vitals
    }

    /// Every mounted filesystem, in the host monitor's shape.
    fn system_disks(&self) -> Vec<SystemDisk> {
        self.disks
            .list()
            .iter()
            .map(|disk| {
                let total = disk.total_space();
                let free = disk.available_space();
                let used = total.saturating_sub(free);
                SystemDisk {
                    mount: disk.mount_point().display().to_string(),
                    device: disk.name().to_string_lossy().trim().to_string(),
                    filesystem: disk.file_system().to_string_lossy().trim().to_string(),
                    total_bytes: total,
                    used_bytes: used,
                    free_bytes: free,
                    used_percent: if total == 0 {
                        0.0
                    } else {
                        (used as f64 / total as f64 * 100.0) as f32
                    },
                    read_only: Some(disk.is_read_only()),
                }
            })
            .collect()
    }

    /// Read GPU telemetry through nvidia-smi, at most once per refresh interval.
    ///
    /// A host without an NVIDIA driver (or without the utility on PATH) has no GPU
    /// telemetry source, and reports an empty list rather than invented devices.
    fn refresh_gpus(&mut self, now: Instant) {
        if self
            .gpu_refreshed_at
            .is_some_and(|last| now.duration_since(last) < GPU_REFRESH_INTERVAL)
        {
            return;
        }
        self.gpu_refreshed_at = Some(now);
        self.gpus = query_nvidia_gpus();
    }

    /// Probe internet reachability with a timed TCP connect, at most once per interval.
    fn refresh_internet(&mut self, now: Instant) {
        if self
            .internet_refreshed_at
            .is_some_and(|last| now.duration_since(last) < INTERNET_REFRESH_INTERVAL)
        {
            return;
        }
        self.internet_refreshed_at = Some(now);
        let address = format!("{INTERNET_PROBE_HOST}:{INTERNET_PROBE_PORT}");
        let target = address
            .parse()
            .unwrap_or_else(|_| std::net::SocketAddr::from(([1, 1, 1, 1], INTERNET_PROBE_PORT)));
        let started = Instant::now();
        let probe = std::net::TcpStream::connect_timeout(&target, INTERNET_PROBE_TIMEOUT);
        self.internet = match probe {
            // The connect time is the round trip: TCP handshake completes in one RTT.
            Ok(_) => SystemInternet {
                reachable: true,
                rtt_ms: Some(started.elapsed().as_secs_f32() * 1000.0),
                host: INTERNET_PROBE_HOST.to_string(),
            },
            Err(_) => SystemInternet {
                reachable: false,
                rtt_ms: None,
                host: INTERNET_PROBE_HOST.to_string(),
            },
        };
    }

    /// Snapshot interface counters and derive current rates from the previous pass.
    fn network_snapshot(&mut self, now: Instant) -> SystemNetwork {
        let interfaces: Vec<SystemNetworkInterface> = self
            .networks
            .list()
            .iter()
            .map(|(name, data)| {
                let addresses: Vec<String> = data
                    .ip_networks()
                    .iter()
                    .map(|network| network.addr.to_string())
                    .collect();
                let (ipv4, ipv6): (Vec<String>, Vec<String>) = addresses
                    .into_iter()
                    .partition(|address| !address.contains(':'));
                SystemNetworkInterface {
                    name: name.clone(),
                    // sysinfo exposes no link-state query; an interface holding at
                    // least one configured address is the closest measured signal.
                    is_up: !ipv4.is_empty() || !ipv6.is_empty(),
                    speed_mbps: None,
                    ipv4,
                    ipv6,
                    bytes_sent: data.total_transmitted(),
                    bytes_recv: data.total_received(),
                    packets_sent: data.total_packets_transmitted(),
                    packets_recv: data.total_packets_received(),
                }
            })
            .collect();
        let bytes_sent: u64 = interfaces
            .iter()
            .map(|interface| interface.bytes_sent)
            .sum();
        let bytes_recv: u64 = interfaces
            .iter()
            .map(|interface| interface.bytes_recv)
            .sum();
        let (upload_mbps, download_mbps) = match self.previous_network_totals {
            Some((previous_at, previous_sent, previous_recv)) => {
                let elapsed = now.duration_since(previous_at).as_secs_f64();
                if elapsed <= 0.0 {
                    (0.0, 0.0)
                } else {
                    (
                        ((bytes_sent.saturating_sub(previous_sent)) as f64 * 8.0
                            / elapsed
                            / 1_000_000.0) as f32,
                        ((bytes_recv.saturating_sub(previous_recv)) as f64 * 8.0
                            / elapsed
                            / 1_000_000.0) as f32,
                    )
                }
            }
            // The first pass has no previous counters to difference against, so it
            // reports no rate rather than a fabricated one.
            None => (0.0, 0.0),
        };
        self.previous_network_totals = Some((now, bytes_sent, bytes_recv));
        SystemNetwork {
            bytes_sent,
            bytes_recv,
            upload_mbps,
            download_mbps,
            interfaces,
        }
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

    /// The machine's paging file.
    fn swap(&self) -> SwapUsage {
        let total = self.system.total_swap();
        let free = self.system.free_swap();
        let used = total.saturating_sub(free);
        let used_percent = if total == 0 {
            0.0
        } else {
            (used as f64 / total as f64 * 100.0) as f32
        };
        SwapUsage {
            total_bytes: total,
            used_bytes: used,
            available_bytes: free,
            used_percent,
        }
    }

    /// The machine's processor load.
    pub fn cpu(&self) -> CpuUsage {
        let cpus = self.system.cpus();
        let sys_load = sysinfo::System::load_average();
        let physical_cores = self.system.physical_core_count();
        let frequencies: Vec<u64> = cpus.iter().map(|cpu| cpu.frequency()).collect();
        CpuUsage {
            used_percent: self.system.global_cpu_usage().clamp(0.0, 100.0),
            cores: cpus.len().max(1),
            physical_cores,
            frequency_mhz: frequencies.first().copied(),
            min_frequency_mhz: frequencies.iter().copied().min(),
            max_frequency_mhz: frequencies.iter().copied().max(),
            load: SystemLoadAverage {
                one: sys_load.one as f32,
                five: sys_load.five as f32,
                fifteen: sys_load.fifteen as f32,
            },
            per_core: cpus
                .iter()
                .enumerate()
                .map(|(index, cpu)| CpuCoreUsage {
                    core: index,
                    percent: cpu.cpu_usage().clamp(0.0, 100.0),
                    frequency_mhz: Some(cpu.frequency()),
                })
                .collect(),
        }
    }

    /// The disk that holds the given path.
    ///
    /// The longest matching mount point wins, because a mount nested inside another mount
    /// is the one that actually holds the file.
    pub fn disk_for(&self, path: &Path) -> Option<DiskSpace> {
        // On Windows, `canonicalize` returns the verbatim `\\?\C:\...` form,
        // which never prefix-matches the `C:\` mount point sysinfo reports —
        // so without stripping it the watched path's disk is never found.
        let target = std::fs::canonicalize(path)
            .map(strip_verbatim_prefix)
            .unwrap_or_else(|_| path.to_path_buf());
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
                Some((best_mount, _, _)) => {
                    mount.components().count() > best_mount.components().count()
                }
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

    /// What one process is doing, when the process is still running.
    pub fn process(&self, pid: u32) -> Option<ProcessUsage> {
        let process = self.system.process(Pid::from_u32(pid))?;
        let name = process.name().to_string_lossy().trim().to_string();
        let start = process.start_time();
        let now = sysinfo::System::boot_time();
        let uptime_seconds = now.saturating_sub(start);
        let total_memory = self.system.total_memory();
        Some(ProcessUsage {
            pid,
            name,
            memory_bytes: process.memory(),
            memory_percent: if total_memory == 0 {
                0.0
            } else {
                (process.memory() as f64 / total_memory as f64 * 100.0) as f32
            },
            cpu_percent: process.cpu_usage().clamp(0.0, 100.0),
            uptime_seconds,
            status: format!("{:?}", process.status()),
        })
    }
}

/// The alerts one sample's thresholds raise.
///
/// Every alert names the measured value and the threshold it crossed, so an operator
/// can see what the monitor saw. Thresholds are expressed in percent so they mean the
/// same thing on every machine.
fn thresholds(vitals: &Vitals, disk_percent: f32) -> Vec<SystemAlert> {
    let timestamp = vitals
        .epoch_seconds
        .checked_mul(1000)
        .map(|millis| millis as u64);
    let mut alerts = Vec::new();
    let ram = vitals.memory.used_percent;
    if ram >= 95.0 {
        alerts.push(SystemAlert {
            key: "ram.critical".to_string(),
            severity: "critical".to_string(),
            category: "memory".to_string(),
            message: format!("RAM is {ram:.0}% used"),
            value: Some(ram as u64),
            threshold: Some(95),
            timestamp,
        });
    } else if ram >= 90.0 {
        alerts.push(SystemAlert {
            key: "ram.high".to_string(),
            severity: "warning".to_string(),
            category: "memory".to_string(),
            message: format!("RAM is {ram:.0}% used"),
            value: Some(ram as u64),
            threshold: Some(90),
            timestamp,
        });
    }
    if disk_percent >= 95.0 {
        alerts.push(SystemAlert {
            key: "disk.critical".to_string(),
            severity: "critical".to_string(),
            category: "disk".to_string(),
            message: format!("The watched disk is {disk_percent:.0}% full"),
            value: Some(disk_percent as u64),
            threshold: Some(95),
            timestamp,
        });
    } else if disk_percent >= 90.0 {
        alerts.push(SystemAlert {
            key: "disk.high".to_string(),
            severity: "warning".to_string(),
            category: "disk".to_string(),
            message: format!("The watched disk is {disk_percent:.0}% full"),
            value: Some(disk_percent as u64),
            threshold: Some(90),
            timestamp,
        });
    }
    let swap = vitals.swap.used_percent;
    if vitals.swap.total_bytes > 0 && swap >= 80.0 {
        alerts.push(SystemAlert {
            key: "swap.high".to_string(),
            severity: "warning".to_string(),
            category: "memory".to_string(),
            message: format!("Swap is {swap:.0}% used"),
            value: Some(swap as u64),
            threshold: Some(80),
            timestamp,
        });
    }
    if !vitals.internet.reachable {
        alerts.push(SystemAlert {
            key: "internet.unreachable".to_string(),
            severity: "warning".to_string(),
            category: "network".to_string(),
            message: format!(
                "The internet probe to {} did not connect",
                vitals.internet.host
            ),
            value: None,
            threshold: None,
            timestamp,
        });
    }
    alerts
}

/// Read GPU telemetry through the `nvidia-smi` utility.
///
/// An empty vector means the host has no NVIDIA telemetry source; it never means
/// "the GPUs are idle". Values the utility reports as unavailable stay `None`.
fn query_nvidia_gpus() -> Vec<SystemGpu> {
    let Ok(output) = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=index,name,utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(',').map(str::trim).collect();
            if fields.len() < 6 {
                return None;
            }
            let parse = |value: &str| -> Option<f32> {
                let value = value.trim_start_matches('[').trim_end_matches(']');
                if value.eq_ignore_ascii_case("n/a") {
                    return None;
                }
                value.parse().ok()
            };
            let parse_int =
                |value: &str| -> Option<u64> { parse(value).map(|value: f32| value as u64) };
            let used = parse_int(fields[3]);
            let total = parse_int(fields[4]);
            Some(SystemGpu {
                index: fields[0].parse().unwrap_or(0),
                name: fields[1].to_string(),
                vendor: "NVIDIA".to_string(),
                utilization_percent: parse(fields[2]),
                memory_used_mb: used,
                memory_total_mb: total,
                memory_percent: match (used, total) {
                    (Some(used), Some(total)) if total > 0 => {
                        Some(used as f32 / total as f32 * 100.0)
                    }
                    _ => None,
                },
                temperature_c: parse(fields[5]),
                source: "nvidia-smi".to_string(),
            })
        })
        .collect()
}

/// Whether a process with the given identifier is still running.
///
/// The answer comes from the operating system, so it is the truth rather than a
/// guess: a pid file that names a process the operating system has already reused is
/// not evidence of anything.
pub fn process_exists(pid: u32) -> bool {
    #[cfg(windows)]
    {
        windows::process_is_alive(pid)
    }
    #[cfg(not(windows))]
    {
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
}

/// The name the operating system reports for a live process.
///
/// The answer describes the process that owns the number now, not one that used to
/// own it. Callers use it as a cheap identity check before trusting a pid they
/// recorded earlier: the operating system reuses numbers, and a recorded pid that
/// now names a different program is not the process it claims to be.
pub fn process_name(pid: u32) -> Option<String> {
    #[cfg(windows)]
    {
        windows::process_name(pid)
    }
    #[cfg(not(windows))]
    {
        if pid == 0 {
            return None;
        }
        let mut system = System::new_with_specifics(RefreshKind::nothing());
        let pids = [Pid::from_u32(pid)];
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing(),
        );
        let process = system.process(Pid::from_u32(pid))?;
        let name = process.name().to_string_lossy().trim().to_string();
        (!name.is_empty()).then_some(name)
    }
}

/// The Windows process probes.
///
/// The process table `sysinfo` reads is not a dependable answer on every Windows
/// machine: the enumeration it performs can come back with a partial list, and a pid
/// that is missing from it is not a pid that has gone. The supervisor asks the
/// kernel about one process at a time instead, which is both cheaper and exact.
#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// `winerror.h`: the exit code a running process reports.
    const STILL_ACTIVE: u32 = 259;
    /// `winerror.h`: the process exists but is not ours to query.
    const ERROR_ACCESS_DENIED: u32 = 5;
    /// `winerror.h`: the identifier does not name a process.
    const ERROR_INVALID_PARAMETER: u32 = 87;

    /// The outcome of asking the kernel about a pid.
    pub(super) enum Probe {
        /// Nothing is running under this number.
        Gone,
        /// A process is running under this number.
        Alive,
        /// A process is running under this number and cannot be queried.
        Unreadable,
    }

    /// Ask the kernel whether a pid is running.
    pub(super) fn probe(pid: u32) -> Probe {
        if pid == 0 {
            return Probe::Gone;
        }
        // SAFETY: the call only asks for a query handle on a process id; it neither
        // operates on the process nor touches memory the caller owns.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            // The kernel refused the handle. An invalid parameter means there is no
            // such process; anything else means there is one we are not allowed to
            // look at, which is not the same as a process that has gone.
            return match unsafe { GetLastError() } {
                ERROR_INVALID_PARAMETER => Probe::Gone,
                ERROR_ACCESS_DENIED => Probe::Unreadable,
                _ => Probe::Gone,
            };
        }
        let mut exit_code: u32 = 0;
        // SAFETY: the handle was just opened, and the pointer is to a local value.
        let ok = unsafe { GetExitCodeProcess(handle, &mut exit_code) };
        // SAFETY: the handle is closed exactly once, here.
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            return Probe::Unreadable;
        }
        if exit_code == STILL_ACTIVE {
            Probe::Alive
        } else {
            Probe::Gone
        }
    }

    /// Whether a process with the given identifier is still running.
    pub(super) fn process_is_alive(pid: u32) -> bool {
        !matches!(probe(pid), Probe::Gone)
    }

    /// The executable a live pid runs.
    pub(super) fn process_name(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        // SAFETY: the call only asks for a query handle on a process id.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        // The buffer is a fixed array: the length never exceeds a u32.
        let mut size = buffer.len() as u32;
        // SAFETY: the buffer is a live array of the length `size` names.
        let written =
            unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) };
        // SAFETY: the handle is closed exactly once, here.
        unsafe { CloseHandle(handle) };
        if written == 0 {
            return None;
        }
        let end = buffer[..(size as usize).min(buffer.len())]
            .iter()
            .position(|wide| *wide == 0)
            .unwrap_or((size as usize).min(buffer.len()));
        let path = String::from_utf16_lossy(&buffer[..end]);
        let name = path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(path.as_str())
            .trim()
            .to_string();
        (!name.is_empty()).then_some(name)
    }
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
    let mut system =
        System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()));
    system.refresh_cpu_usage();
    std::thread::sleep(Duration::from_millis(120));
    system.refresh_cpu_usage();
    let cpus = system.cpus();
    let sys_load = sysinfo::System::load_average();
    let frequencies: Vec<u64> = cpus.iter().map(|cpu| cpu.frequency()).collect();
    CpuUsage {
        used_percent: system.global_cpu_usage().clamp(0.0, 100.0),
        cores: cpus.len().max(1),
        physical_cores: system.physical_core_count(),
        frequency_mhz: frequencies.first().copied(),
        min_frequency_mhz: frequencies.iter().copied().min(),
        max_frequency_mhz: frequencies.iter().copied().max(),
        load: SystemLoadAverage {
            one: sys_load.one as f32,
            five: sys_load.five as f32,
            fifteen: sys_load.fifteen as f32,
        },
        per_core: cpus
            .iter()
            .enumerate()
            .map(|(index, cpu)| CpuCoreUsage {
                core: index,
                percent: cpu.cpu_usage().clamp(0.0, 100.0),
                frequency_mhz: Some(cpu.frequency()),
            })
            .collect(),
    }
}

/// Strip the `\\?\` verbatim prefix Windows puts on canonicalized paths.
///
/// `std::fs::canonicalize` on Windows returns the extended-length form
/// (`\\?\C:\dir`), which never prefix-matches the plain mount point (`C:\`)
/// that sysinfo reports — so a watched path would never find its disk.
fn strip_verbatim_prefix(path: std::path::PathBuf) -> std::path::PathBuf {
    let text = path.display().to_string();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        std::path::PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(rest)
    } else {
        path
    }
}

#[cfg(test)]
mod unit {
    use std::path::PathBuf;

    /// The percentage helper, so the rounding rule is stated once.
    fn percent(used: u64, total: u64) -> f32 {
        if total == 0 {
            0.0
        } else {
            (used as f64 / total as f64 * 100.0) as f32
        }
    }

    #[test]
    fn a_windows_verbatim_path_is_stripped_to_its_plain_form() {
        assert_eq!(
            super::strip_verbatim_prefix(PathBuf::from(r"\\?\C:\dir")),
            PathBuf::from(r"C:\dir")
        );
    }

    #[test]
    fn a_unc_verbatim_path_keeps_its_server_form() {
        assert_eq!(
            super::strip_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\server\share")
        );
    }

    #[test]
    fn a_plain_path_is_left_alone() {
        assert_eq!(
            super::strip_verbatim_prefix(PathBuf::from(r"C:\dir")),
            PathBuf::from(r"C:\dir")
        );
    }

    #[test]
    fn a_zero_total_disk_reports_zero_percent() {
        assert_eq!(percent(0, 0), 0.0);
    }

    #[test]
    fn a_half_full_disk_reports_fifty_percent() {
        assert!((percent(500, 1000) - 50.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_own_process_has_a_name() {
        let name =
            super::process_name(std::process::id()).expect("the own process must have a name");
        assert!(!name.trim().is_empty());
        assert!(super::process_exists(std::process::id()));
    }

    #[test]
    fn pid_zero_never_has_a_name() {
        assert_eq!(super::process_name(0), None);
        assert!(!super::process_exists(0));
    }
}
