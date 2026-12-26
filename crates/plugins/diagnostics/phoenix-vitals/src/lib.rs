#![forbid(unsafe_code)]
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

/// The single documented boundary for approximate metric samples.
///
/// Byte counts, percentages and rates cross here instead of being cast at each
/// call site. Exact conversions are used where they exist (`f64::from` widens
/// a `f32` exactly); the remaining casts live only in this module.
mod samples {
    /// A byte, packet or rate count as a wide sample.
    #[expect(
        clippy::cast_precision_loss,
        clippy::as_conversions,
        reason = "metric samples are approximate by definition; one documented boundary instead of per-site casts"
    )]
    pub(super) fn wide(value: u64) -> f64 {
        value as f64
    }

    /// A computed percentage as the `f32` the wire types carry.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::as_conversions,
        reason = "metric samples are approximate by definition; one documented boundary instead of per-site casts"
    )]
    pub(super) fn narrow(value: f64) -> f32 {
        value as f32
    }

    /// A percentage as the integer an alert carries.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::as_conversions,
        reason = "metric samples are approximate by definition; one documented boundary instead of per-site casts"
    )]
    pub(super) fn count(value: f32) -> u64 {
        f64::from(value) as u64
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskSpace {
    pub path: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub used_percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemDisk {
    pub mount: String,
    pub device: String,
    pub filesystem: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub used_percent: f32,
    pub read_only: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryUsage {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub used_percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwapUsage {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub used_percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuCoreUsage {
    pub core: usize,
    pub percent: f32,
    pub frequency_mhz: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuUsage {
    pub used_percent: f32,
    pub cores: usize,
    pub physical_cores: Option<usize>,
    pub frequency_mhz: Option<u64>,
    pub min_frequency_mhz: Option<u64>,
    pub max_frequency_mhz: Option<u64>,
    pub load: SystemLoadAverage,
    pub per_core: Vec<CpuCoreUsage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemLoadAverage {
    pub one: f32,
    pub five: f32,
    pub fifteen: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessUsage {
    pub pid: u32,
    pub name: String,
    pub memory_bytes: u64,
    pub memory_percent: f32,
    pub cpu_percent: f32,
    pub uptime_seconds: u64,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemGpu {
    pub index: usize,
    pub name: String,
    pub vendor: String,
    pub utilization_percent: Option<f32>,
    pub memory_used_mb: Option<u64>,
    pub memory_total_mb: Option<u64>,
    pub memory_percent: Option<f32>,
    pub temperature_c: Option<f32>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemNetworkInterface {
    pub name: String,
    pub is_up: bool,
    pub speed_mbps: Option<u64>,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub bytes_sent: u64,
    pub bytes_recv: u64,
    pub packets_sent: u64,
    pub packets_recv: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemNetwork {
    pub bytes_sent: u64,
    pub bytes_recv: u64,
    pub upload_mbps: f32,
    pub download_mbps: f32,
    pub interfaces: Vec<SystemNetworkInterface>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemInternet {
    pub reachable: bool,
    pub rtt_ms: Option<f32>,
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemHostInfo {
    pub hostname: String,
    pub os: String,
    pub os_version: String,
    pub uptime_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemAlert {
    pub key: String,
    pub severity: String,
    pub category: String,
    pub message: String,
    pub value: Option<u64>,
    pub threshold: Option<u64>,
    pub timestamp: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryPoint {
    pub timestamp: u64,
    pub ram_percent: f32,
    pub swap_percent: f32,
    pub cpu_percent: f32,
    pub disk_percent: f32,
    pub upload_mbps: f32,
    pub download_mbps: f32,
    pub gpu_percent: Option<f32>,
    pub internet_reachable: Option<bool>,
    pub internet_rtt_ms: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    pub collected_at: String,
    pub epoch_seconds: u64,
    pub disk: Option<DiskSpace>,
    pub disks: Vec<SystemDisk>,
    pub memory: MemoryUsage,
    pub swap: SwapUsage,
    pub cpu: CpuUsage,
    pub process: Option<ProcessUsage>,
    pub gpus: Vec<SystemGpu>,
    pub network: SystemNetwork,
    pub internet: SystemInternet,
    pub system: SystemHostInfo,
    pub psutil_available: bool,
    pub alerts: Vec<SystemAlert>,
}

impl Vitals {
    #[must_use]
    pub fn disk_below(&self, free_bytes: u64) -> bool {
        self.disk
            .as_ref()
            .is_some_and(|disk| disk.available_bytes < free_bytes)
    }

    #[must_use]
    pub fn history_point(&self) -> HistoryPoint {
        HistoryPoint {
            timestamp: self.epoch_seconds,
            ram_percent: self.memory.used_percent,
            swap_percent: self.swap.used_percent,
            cpu_percent: self.cpu.used_percent,
            disk_percent: self.disk.as_ref().map_or(0.0, |d| d.used_percent),
            upload_mbps: self.network.upload_mbps,
            download_mbps: self.network.download_mbps,
            gpu_percent: self.gpus.first().and_then(|gpu| gpu.utilization_percent),
            internet_reachable: Some(self.internet.reachable),
            internet_rtt_ms: self.internet.rtt_ms,
        }
    }
}

const INTERNET_PROBE_HOST: &str = "1.1.1.1";
const INTERNET_PROBE_PORT: u16 = 443;
const INTERNET_PROBE_TIMEOUT: Duration = Duration::from_millis(800);
const INTERNET_REFRESH_INTERVAL: Duration = Duration::from_secs(10);
const GPU_REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const SAMPLE_MIN_INTERVAL: Duration = Duration::from_secs(1);
const HISTORY_CAPACITY: usize = 720;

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
    previous_network_totals: Option<(Instant, u64, u64)>,
    last_sample_at: Option<Instant>,
    last_vitals: Option<Vitals>,
    history: VecDeque<HistoryPoint>,
}

impl std::fmt::Debug for Sampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sampler")
            .field("disk_refresh_interval", &self.disk_refresh_interval)
            .field("history_len", &self.history.len())
            .finish_non_exhaustive()
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    #[must_use]
    pub fn new() -> Self {
        Self::with_disk_refresh_interval(Duration::from_secs(30))
    }

    #[must_use]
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

    #[must_use]
    pub fn history(&self, minutes: u64) -> Vec<HistoryPoint> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let cutoff = now.saturating_sub(minutes.saturating_mul(60));
        self.history
            .iter()
            .filter(|point| point.timestamp >= cutoff)
            .cloned()
            .collect()
    }

    #[must_use]
    pub fn top_processes(&self, limit: usize, by_memory: bool) -> Vec<ProcessUsage> {
        let total_memory = self.system.total_memory();
        let mut processes: Vec<ProcessUsage> = self
            .system
            .processes()
            .values()
            .map(|process| {
                let start = process.start_time();
                let uptime_seconds = System::boot_time().saturating_sub(start);
                ProcessUsage {
                    pid: process.pid().as_u32(),
                    name: process.name().to_string_lossy().trim().to_string(),
                    memory_bytes: process.memory(),
                    memory_percent: if total_memory == 0 {
                        0.0
                    } else {
                        samples::narrow(
                            samples::wide(process.memory()) / samples::wide(total_memory) * 100.0,
                        )
                    },
                    cpu_percent: process.cpu_usage().clamp(0.0, 100.0),
                    uptime_seconds,
                    status: format!("{:?}", process.status()),
                }
            })
            .collect();
        if by_memory {
            processes.sort_by_key(|process| std::cmp::Reverse(process.memory_bytes));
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
            self.disks = sysinfo::Disks::new_with_refreshed_list();
            self.disk_refreshed_at = Some(now);
        } else {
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
        let sys_load = System::load_average();
        let frequencies: Vec<u64> = cpus.iter().map(sysinfo::Cpu::frequency).collect();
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
        let disk_percent = disk.as_ref().map_or(0.0, |d| d.used_percent);
        let gpus = self.gpus.clone();
        let internet = self.internet.clone();
        let epoch_seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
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
                    one: samples::narrow(sys_load.one),
                    five: samples::narrow(sys_load.five),
                    fifteen: samples::narrow(sys_load.fifteen),
                },
                per_core,
            },
            process: watched_pid.and_then(|pid| self.process(pid)),
            gpus,
            network,
            internet,
            system: SystemHostInfo {
                hostname: System::host_name().unwrap_or_default(),
                os: System::name().unwrap_or_default(),
                os_version: System::os_version().unwrap_or_default(),
                uptime_seconds,
            },
            psutil_available: true,
            alerts: Vec::new(),
        };
        let mut vitals = vitals;
        vitals.alerts = thresholds(&vitals, disk_percent);
        vitals
    }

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
                        samples::narrow(samples::wide(used) / samples::wide(total) * 100.0)
                    },
                    read_only: Some(disk.is_read_only()),
                }
            })
            .collect()
    }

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
                        samples::narrow(
                            samples::wide(bytes_sent.saturating_sub(previous_sent)) * 8.0
                                / elapsed
                                / 1_000_000.0,
                        ),
                        samples::narrow(
                            samples::wide(bytes_recv.saturating_sub(previous_recv)) * 8.0
                                / elapsed
                                / 1_000_000.0,
                        ),
                    )
                }
            }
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

    #[must_use]
    pub fn memory(&self) -> MemoryUsage {
        let total = self.system.total_memory();
        let used = self.system.used_memory();
        let available = self.system.available_memory();
        let used_percent = if total == 0 {
            0.0
        } else {
            samples::narrow(samples::wide(used) / samples::wide(total) * 100.0)
        };
        MemoryUsage {
            total_bytes: total,
            used_bytes: used,
            available_bytes: available,
            used_percent,
        }
    }

    fn swap(&self) -> SwapUsage {
        let total = self.system.total_swap();
        let free = self.system.free_swap();
        let used = total.saturating_sub(free);
        let used_percent = if total == 0 {
            0.0
        } else {
            samples::narrow(samples::wide(used) / samples::wide(total) * 100.0)
        };
        SwapUsage {
            total_bytes: total,
            used_bytes: used,
            available_bytes: free,
            used_percent,
        }
    }

    #[must_use]
    pub fn cpu(&self) -> CpuUsage {
        let cpus = self.system.cpus();
        let sys_load = System::load_average();
        let physical_cores = self.system.physical_core_count();
        let frequencies: Vec<u64> = cpus.iter().map(sysinfo::Cpu::frequency).collect();
        CpuUsage {
            used_percent: self.system.global_cpu_usage().clamp(0.0, 100.0),
            cores: cpus.len().max(1),
            physical_cores,
            frequency_mhz: frequencies.first().copied(),
            min_frequency_mhz: frequencies.iter().copied().min(),
            max_frequency_mhz: frequencies.iter().copied().max(),
            load: SystemLoadAverage {
                one: samples::narrow(sys_load.one),
                five: samples::narrow(sys_load.five),
                fifteen: samples::narrow(sys_load.fifteen),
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

    pub fn disk_for(&self, path: &Path) -> Option<DiskSpace> {
        let target =
            std::fs::canonicalize(path).map_or_else(|_| path.to_path_buf(), strip_verbatim_prefix);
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
            samples::narrow(samples::wide(used) / samples::wide(total) * 100.0)
        };
        Some(DiskSpace {
            path: mount.display().to_string(),
            total_bytes: total,
            available_bytes: available,
            used_bytes: used,
            used_percent,
        })
    }

    #[must_use]
    pub fn process(&self, pid: u32) -> Option<ProcessUsage> {
        let process = self.system.process(Pid::from_u32(pid))?;
        let name = process.name().to_string_lossy().trim().to_string();
        let start = process.start_time();
        let now = System::boot_time();
        let uptime_seconds = now.saturating_sub(start);
        let total_memory = self.system.total_memory();
        Some(ProcessUsage {
            pid,
            name,
            memory_bytes: process.memory(),
            memory_percent: if total_memory == 0 {
                0.0
            } else {
                samples::narrow(
                    samples::wide(process.memory()) / samples::wide(total_memory) * 100.0,
                )
            },
            cpu_percent: process.cpu_usage().clamp(0.0, 100.0),
            uptime_seconds,
            status: format!("{:?}", process.status()),
        })
    }
}

fn thresholds(vitals: &Vitals, disk_percent: f32) -> Vec<SystemAlert> {
    let timestamp = vitals.epoch_seconds.checked_mul(1000);
    let mut alerts = Vec::new();
    let ram = vitals.memory.used_percent;
    if ram >= 95.0 {
        alerts.push(SystemAlert {
            key: "ram.critical".to_string(),
            severity: "critical".to_string(),
            category: "memory".to_string(),
            message: format!("RAM is {ram:.0}% used"),
            value: Some(samples::count(ram)),
            threshold: Some(95),
            timestamp,
        });
    } else if ram >= 90.0 {
        alerts.push(SystemAlert {
            key: "ram.high".to_string(),
            severity: "warning".to_string(),
            category: "memory".to_string(),
            message: format!("RAM is {ram:.0}% used"),
            value: Some(samples::count(ram)),
            threshold: Some(90),
            timestamp,
        });
    } else {
        // RAM is below the alert thresholds.
    }
    if disk_percent >= 95.0 {
        alerts.push(SystemAlert {
            key: "disk.critical".to_string(),
            severity: "critical".to_string(),
            category: "disk".to_string(),
            message: format!("The watched disk is {disk_percent:.0}% full"),
            value: Some(samples::count(disk_percent)),
            threshold: Some(95),
            timestamp,
        });
    } else if disk_percent >= 90.0 {
        alerts.push(SystemAlert {
            key: "disk.high".to_string(),
            severity: "warning".to_string(),
            category: "disk".to_string(),
            message: format!("The watched disk is {disk_percent:.0}% full"),
            value: Some(samples::count(disk_percent)),
            threshold: Some(90),
            timestamp,
        });
    } else {
        // The watched disk is below the alert thresholds.
    }
    let swap = vitals.swap.used_percent;
    if vitals.swap.total_bytes > 0 && swap >= 80.0 {
        alerts.push(SystemAlert {
            key: "swap.high".to_string(),
            severity: "warning".to_string(),
            category: "memory".to_string(),
            message: format!("Swap is {swap:.0}% used"),
            value: Some(samples::count(swap)),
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
            let (
                Some(index_text),
                Some(name_text),
                Some(utilization_text),
                Some(used_text),
                Some(total_text),
                Some(temperature_text),
            ) = (
                fields.first(),
                fields.get(1),
                fields.get(2),
                fields.get(3),
                fields.get(4),
                fields.get(5),
            )
            else {
                return None;
            };
            let parse = |value: &str| -> Option<f32> {
                let value = value.trim_start_matches('[').trim_end_matches(']');
                if value.eq_ignore_ascii_case("n/a") {
                    return None;
                }
                value.parse().ok()
            };
            let parse_int = |value: &str| -> Option<u64> { parse(value).map(samples::count) };
            let used = parse_int(used_text);
            let total = parse_int(total_text);
            Some(SystemGpu {
                index: index_text.parse().unwrap_or(0),
                name: (*name_text).to_string(),
                vendor: "NVIDIA".to_string(),
                utilization_percent: parse(utilization_text),
                memory_used_mb: used,
                memory_total_mb: total,
                memory_percent: match (used, total) {
                    (Some(used), Some(total)) if total > 0 => Some(samples::narrow(
                        samples::wide(used) / samples::wide(total) * 100.0,
                    )),
                    _ => None,
                },
                temperature_c: parse(temperature_text),
                source: "nvidia-smi".to_string(),
            })
        })
        .collect()
}

#[must_use]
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

#[must_use]
pub fn process_name(pid: u32) -> Option<String> {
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

#[must_use]
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    let sampler = Sampler::with_disk_refresh_interval(Duration::from_secs(0));
    sampler.disk_for(path)
}

#[must_use]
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
        samples::narrow(samples::wide(used) / samples::wide(total) * 100.0)
    };
    MemoryUsage {
        total_bytes: total,
        used_bytes: used,
        available_bytes: available,
        used_percent,
    }
}

#[must_use]
pub fn cpu_usage() -> CpuUsage {
    let mut system =
        System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()));
    system.refresh_cpu_usage();
    std::thread::sleep(Duration::from_millis(120));
    system.refresh_cpu_usage();
    let cpus = system.cpus();
    let sys_load = System::load_average();
    let frequencies: Vec<u64> = cpus.iter().map(sysinfo::Cpu::frequency).collect();
    CpuUsage {
        used_percent: system.global_cpu_usage().clamp(0.0, 100.0),
        cores: cpus.len().max(1),
        physical_cores: system.physical_core_count(),
        frequency_mhz: frequencies.first().copied(),
        min_frequency_mhz: frequencies.iter().copied().min(),
        max_frequency_mhz: frequencies.iter().copied().max(),
        load: SystemLoadAverage {
            one: samples::narrow(sys_load.one),
            five: samples::narrow(sys_load.five),
            fifteen: samples::narrow(sys_load.fifteen),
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

    use crate::samples;

    fn percent(used: u64, total: u64) -> f32 {
        if total == 0 {
            0.0
        } else {
            samples::narrow(samples::wide(used) / samples::wide(total) * 100.0)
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
        assert_ne!(name.trim().len(), 0);
        assert!(super::process_exists(std::process::id()));
    }

    #[test]
    fn pid_zero_never_has_a_name() {
        assert_eq!(super::process_name(0), None);
        assert!(!super::process_exists(0));
    }
}
