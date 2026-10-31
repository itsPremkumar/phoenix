// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\group_coordination.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn an_unrecognised_presence_status_is_not_idle() {
        assert_eq!(activity_from_presence("teleporting"), "unknown");
        assert_eq!(activity_from_presence(""), "unknown");
        assert_eq!(activity_from_presence("online"), "idle");
        assert_eq!(activity_from_presence("CRASHED"), "crashed");
    }

    #[test]
    fn an_expired_claim_is_projected_as_expired() {
        let body = json!({"state": "active", "expires_at": 100.0});
        assert_eq!(effective_state(&body, 99.0), "active");
        assert_eq!(effective_state(&body, 101.0), "expired");
        assert_eq!(
            effective_state(&json!({"state": "orphaned", "expires_at": 1.0}), 100.0),
            "orphaned"
        );
    }

    #[test]
    fn a_conflict_needs_two_holders() {
        let claim = |holder: &str| json!({"claim_id": format!("c_{holder}"), "holder": holder, "subject": "src/lib.rs", "kind": "file"});
        let live = vec![claim("bot-a"), claim("bot-a")];
        assert!(conflicts_json(&live, &BTreeMap::new()).is_empty());
        let live = vec![claim("bot-a"), claim("bot-b")];
        let mut activity = BTreeMap::new();
        activity.insert("bot-a".to_owned(), "working".to_owned());
        activity.insert("bot-b".to_owned(), "crashed".to_owned());
        let conflicts = conflicts_json(&live, &activity);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["reclaimable"], json!(true));
        assert_eq!(conflicts[0]["dead_holder"], json!("bot-b"));
