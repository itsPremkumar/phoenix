// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\completion_engine.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn canonical_json_sorts_keys() {
        assert_eq!(
            canonical_json(&json!({"b": 1, "a": 2})),
            r#"{"a":2,"b":1}"#
        );
    }

    #[test]
    fn contract_digest_changes_when_obligations_change() {
        let first = json!({"mode": "normal", "version": 1, "requirements": [
            {"requirement_id": "req-1", "intent": "ship it", "mandatory": true, "observable": "file exists"}
        ]});
        let second = json!({"mode": "normal", "version": 1, "requirements": [
            {"requirement_id": "req-1", "intent": "ship it well", "mandatory": true, "observable": "file exists"}
        ]});
        assert_ne!(contract_digest(&first), contract_digest(&second));
