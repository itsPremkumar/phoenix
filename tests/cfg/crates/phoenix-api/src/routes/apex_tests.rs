// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\apex.rs
// original inline module name: dispatch_recovery_tests

    use super::starting_dispatch_is_stale;
    use phoenix_storage::capability_ledger::LedgerRecord;
    use serde_json::json;

    fn starting_record(updated_at: i64) -> LedgerRecord {
        LedgerRecord {
            collection: "apex_session".into(),
            record_id: "apex-test".into(),
            owner_id: "owner-test".into(),
            state: "active".into(),
            version: 1,
            body: json!({"dispatch_state": "starting", "updated_at": updated_at}),
            created_at: String::new(),
            updated_at: String::new(),
        }
