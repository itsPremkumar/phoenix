//! The resource sampler's contract, exercised against the machine the test runs on.

use std::path::Path;

use phoenix_vitals::{CpuUsage, DiskSpace, MemoryUsage, Sampler, Vitals};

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
fn a_free_space_threshold_is_compared_against_the_disk() {
    let vitals = Vitals {
        collected_at: "2026-01-01T00:00:00Z".into(),
        disk: Some(DiskSpace {
            path: "/".into(),
            total_bytes: 1000,
            available_bytes: 100,
            used_bytes: 900,
            used_percent: 90.0,
        }),
        memory: MemoryUsage {
            total_bytes: 1,
            used_bytes: 1,
            available_bytes: 0,
            used_percent: 100.0,
        },
        cpu: CpuUsage {
            used_percent: 0.0,
            cores: 1,
        },
        process: None,
    };
    assert!(vitals.disk_below(200));
    assert!(!vitals.disk_below(50));
}

#[test]
fn a_missing_disk_never_breaches_a_free_space_threshold() {
    let vitals = Vitals {
        collected_at: "2026-01-01T00:00:00Z".into(),
        disk: None,
        memory: MemoryUsage {
            total_bytes: 1,
            used_bytes: 1,
            available_bytes: 0,
            used_percent: 100.0,
        },
        cpu: CpuUsage {
            used_percent: 0.0,
            cores: 1,
        },
        process: None,
    };
    assert!(!vitals.disk_below(u64::MAX));
}
