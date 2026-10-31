// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\supervision.rs
// original inline module name: tests

    use super::{
        effective_open_anomalies, fleet_status, frozen_progress, valid_worker_id,
        worker_record_id,
    };
    use phoenix_storage::capability_ledger::LedgerRecord;
    use serde_json::json;

    #[test]
    fn worker_ids_are_bounded_and_record_keys_do_not_expose_them() {
        assert!(valid_worker_id("worker-1"));
        assert!(!valid_worker_id("  "));
        assert!(!valid_worker_id(&"w".repeat(129)));
        assert!(!valid_worker_id("observed"));
        assert!(worker_record_id("worker/one").starts_with("worker_"));
        assert!(!worker_record_id("worker/one").contains('/'));
    }

    #[test]
    fn freeze_detection_requires_three_nonprogressing_active_heartbeats() {
        let rows = vec![
            json!({"worker_id":"w","task_id":"t","progress_percent":10.0,"artifacts_count":1,"step_index":2}),
            json!({"worker_id":"w","task_id":"t","progress_percent":10.0,"artifacts_count":1,"step_index":2}),
        ];
        assert!(frozen_progress(&rows).is_none());
        let mut rows = rows;
        rows.push(json!({"worker_id":"w","task_id":"t","progress_percent":10.0,"artifacts_count":1,"step_index":2}));
        assert_eq!(frozen_progress(&rows).unwrap()["anomaly_type"], "progress_frozen");
        rows[2]["step_index"] = json!(3);
        assert!(frozen_progress(&rows).is_none());
    }

    #[test]
    fn fleet_status_discloses_expired_leases_and_overrides() {
        let record = LedgerRecord {
            collection: "supervision_worker".into(),
            record_id: "worker_hash".into(),
            owner_id: "owner".into(),
            state: "reporting".into(),
            version: 1,
            body: json!({
                "latest": {"worker_id":"w","timestamp":10.0,"lease_seconds":5.0,"task_id":"t","progress_percent":20.0},
                "anomalies": [],
                "status_override": null,
            }),
            created_at: String::new(),
            updated_at: String::new(),
