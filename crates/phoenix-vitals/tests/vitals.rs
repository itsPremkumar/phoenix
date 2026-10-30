//! The resource sampler's contract, exercised against the machine the test runs on.

use std::path::Path;

use phoenix_vitals::{
    CpuUsage, DiskSpace, MemoryUsage, Sampler, SystemHostInfo, SystemInternet, SystemNetwork,
    SwapUsage, Vitals,
};

#[test]
fn a_sampler_reports_the_machine_it_runs_on() {
    let mut sampler = Sampler::new();
    let vitals = sampler.sample(Path::new("."), None);
    assert!(
        vitals.memory.total_bytes > 0,
        "a machine has installed memory"
    );
    assert!(vitals.cpu.cores >= 1, "a machine has at least one core");
    assert!(vitals.cpu.used_percent >= 0.0);
    assert!(vitals.cpu.used_percent <= 100.0);
    assert!(!vitals.collected_at.is_empty());
    assert!(vitals.epoch_seconds > 0, "the sample carries an epoch time");
    assert_eq!(
        vitals.cpu.per_core.len(),
        vitals.cpu.cores,
        "every logical core has a reading"
    );
}

#[test]
fn the_sampler_reports_disks_swap_and_uptime() {
    let mut sampler = Sampler::new();
    let vitals = sampler.sample(Path::new("."), None);
    assert!(
        !vitals.disks.is_empty(),
        "a machine reports at least one filesystem"
    );
    for disk in &vitals.disks {
        assert!(disk.total_bytes >= disk.free_bytes);
        assert!(disk.used_percent >= 0.0 && disk.used_percent <= 100.0);
    }
    // Swap may legitimately be absent (total zero), but the field is always populated.
    assert!(vitals.swap.used_bytes <= vitals.swap.total_bytes);
    assert!(vitals.system.uptime_seconds > 0, "the machine has been up");
}

#[test]
fn a_sampler_that_samples_twice_reuses_the_fresh_pass() {
    let mut sampler = Sampler::new();
    let first = sampler.sample(Path::new("."), None);
    let second = sampler.sample(Path::new("."), None);
    assert_eq!(
        first.epoch_seconds, second.epoch_seconds,
        "a second sample inside the reuse window returns the same pass"
    );
    assert_eq!(sampler.history(5).len(), 1, "one pass produced one point");
}

#[test]
fn the_disk_of_a_watched_path_is_found_or_the_field_is_absent() {
    let mut sampler = Sampler::new();
    let vitals = sampler.sample(Path::new("."), None);
    if let Some(disk) = &vitals.disk {
        assert!(disk.total_bytes >= disk.available_bytes);
        assert!(disk.used_percent >= 0.0);
        assert!(disk.used_percent <= 100.0);
        assert!(!disk.path.is_empty());
    }
}

#[test]
fn a_process_that_does_not_exist_is_reported_as_absent() {
    let sampler = Sampler::new();
    assert!(sampler.process(0).is_none());
}

#[test]
fn the_current_process_is_reported() {
    let mut sampler = Sampler::new();
    let pid = std::process::id();
    let vitals = sampler.sample(Path::new("."), Some(pid));
    match vitals.process {
        Some(process) => {
            assert_eq!(process.pid, pid);
            assert!(process.memory_bytes > 0);
        }
        None => assert!(
            false,
            "the running process should be visible to the sampler"
        ),
    }
}

#[test]
fn top_processes_are_sorted_and_bounded() {
    let mut sampler = Sampler::new();
    sampler.sample(Path::new("."), None);
    let top_cpu = sampler.top_processes(5, false);
    assert!(!top_cpu.is_empty(), "a running machine has processes");
    assert!(top_cpu.len() <= 5, "the limit is honoured");
    let top_memory = sampler.top_processes(5, true);
    assert!(!top_memory.is_empty());
    assert!(top_memory.windows(2).all(|pair| pair[0].memory_bytes >= pair[1].memory_bytes));
}

/// A vitals value with every non-disk field stubbed, so the two free-space tests
/// differ only in the disk they name.
fn vitals_with_disk(disk: Option<DiskSpace>) -> Vitals {
    Vitals {
        collected_at: "2026-01-01T00:00:00Z".into(),
        epoch_seconds: 1_767_225_600,
        disks: Vec::new(),
        disk,
        memory: MemoryUsage {
            total_bytes: 1,
            used_bytes: 1,
            available_bytes: 0,
            used_percent: 100.0,
        },
        swap: SwapUsage {
            total_bytes: 0,
            used_bytes: 0,
            available_bytes: 0,
            used_percent: 0.0,
        },
        cpu: CpuUsage {
            used_percent: 0.0,
            cores: 1,
            physical_cores: None,
            frequency_mhz: None,
            min_frequency_mhz: None,
            max_frequency_mhz: None,
            load: phoenix_vitals::SystemLoadAverage {
                one: 0.0,
                five: 0.0,
                fifteen: 0.0,
            },
            per_core: Vec::new(),
        },
        process: None,
        gpus: Vec::new(),
        network: SystemNetwork {
            bytes_sent: 0,
            bytes_recv: 0,
            upload_mbps: 0.0,
            download_mbps: 0.0,
            interfaces: Vec::new(),
        },
        internet: SystemInternet {
            reachable: false,
            rtt_ms: None,
            host: "1.1.1.1".into(),
        },
        system: SystemHostInfo {
            hostname: "test".into(),
            os: "test".into(),
            os_version: "test".into(),
            uptime_seconds: 1,
        },
        psutil_available: true,
        alerts: Vec::new(),
    }
}

#[test]
fn a_free_space_threshold_is_compared_against_the_disk() {
    let vitals = vitals_with_disk(Some(DiskSpace {
        path: "/".into(),
        total_bytes: 1000,
        available_bytes: 100,
        used_bytes: 900,
        used_percent: 90.0,
    }));
    assert!(vitals.disk_below(200));
    assert!(!vitals.disk_below(50));
}

#[test]
fn a_missing_disk_never_breaches_a_free_space_threshold() {
    let vitals = vitals_with_disk(None);
    assert!(!vitals.disk_below(u64::MAX));
}
