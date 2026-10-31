// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-learning\src\ledger.rs
// original inline module name: tests

    use super::*;

    fn entry(name: &str, action: &str, before: &str, after: &str) -> LedgerEntry {
        LedgerEntry {
            id: format!("{name}-{action}-{}", content_hash(after)[..8].to_string()),
            at: Utc::now(),
            name: name.to_string(),
            action: action.to_string(),
            before_sha256: before.to_string(),
            after_sha256: after.to_string(),
            reason: "test".to_string(),
        }
