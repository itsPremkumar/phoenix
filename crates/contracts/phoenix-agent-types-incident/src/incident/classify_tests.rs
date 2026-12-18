use super::*;

fn entry(time_ms: i64, socket_path: Option<&str>, pid: Option<i64>) -> IncidentLogEntry {
    IncidentLogEntry {
        time_ms,
        level: "info".to_string(),
        component: "phoenix.test".to_string(),
        msg: String::new(),
        socket_path: socket_path.map(|path| path.to_string()),
        pid,
        fields: serde_json::Map::new(),
    }
}

#[test]
fn worker_id_is_parsed_from_unix_and_windows_socket_paths() {
    assert_eq!(
        worker_id_from_socket_path(Some("/tmp/worker-1-0123456789ab.sock")),
        Some("0123456789ab")
    );
    assert_eq!(
        worker_id_from_socket_path(Some(r"C:\phoenix\worker-2-abcdef123456")),
        Some("abcdef123456")
    );
    assert_eq!(worker_id_from_socket_path(None), None);
    assert_eq!(
        worker_id_from_socket_path(Some("worker-invalid.sock")),
        None
    );
}

#[test]
fn worker_pid_sightings_are_grouped_and_sorted_by_time() {
    let entries = [
        entry(20, Some("worker-2-abcdef123456.sock"), Some(42)),
        entry(10, Some("worker-1-0123456789ab.sock"), Some(42)),
        entry(15, Some("worker-3-fedcba654321.sock"), Some(7)),
        entry(30, Some("worker-invalid.sock"), Some(42)),
        entry(40, Some("worker-4-111111111111.sock"), None),
    ];

    let worker_pids = collect_worker_pid_map(&entries);
    assert_eq!(
        worker_pids.get(&42).map(|sightings| {
            sightings
                .iter()
                .map(|sighting| (sighting.time_ms, sighting.worker_id.clone()))
                .collect::<Vec<_>>()
        }),
        Some(vec![
            (10, "0123456789ab".to_string()),
            (20, "abcdef123456".to_string()),
        ])
    );
    assert_eq!(
        worker_pids.get(&7).map(|sightings| {
            sightings
                .iter()
                .map(|sighting| (sighting.time_ms, sighting.worker_id.clone()))
                .collect::<Vec<_>>()
        }),
        Some(vec![(15, "fedcba654321".to_string())])
    );
}
