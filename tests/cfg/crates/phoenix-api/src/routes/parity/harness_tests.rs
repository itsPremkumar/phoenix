// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\harness.rs
// original inline module name: experience_maintenance_tests

    use super::*;

    fn record(id: &str, status: &str, created_at: &str, body: Value) -> LedgerRecord {
        LedgerRecord {
            collection: EXPERIENCES.to_owned(),
            record_id: id.to_owned(),
            owner_id: "test-owner".to_owned(),
            state: status.to_owned(),
            version: 1,
            body,
            created_at: created_at.to_owned(),
            updated_at: created_at.to_owned(),
        }
    }

    #[test]
    fn duplicate_analysis_is_additive_and_points_to_newest_record() {
        let first = record(
            "old",
            "active",
            "2026-01-01T00:00:00Z",
            json!({"status":"active","finding":"benefit","component_ids":["planner"]}),
        );
        let newest = record(
            "new",
            "active",
            "2026-02-01T00:00:00Z",
            json!({"status":"active","finding":"benefit","component_ids":["planner"]}),
        );

        let plan = analyze_experience_maintenance(&[first, newest], "2026-03-01T00:00:00Z");
        let actions = plan["actions"].as_array().expect("actions array");
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["action"], "supersede");
        assert_eq!(actions[0]["experience_id"], "old");
        assert_eq!(actions[0]["target_id"], "new");
        assert_eq!(actions[0]["expected_version"], 1);
    }

    #[test]
    fn expired_entries_are_marked_for_staleness_without_deletion() {
        let expired = record(
            "expired",
            "active",
            "2026-01-01T00:00:00Z",
            json!({
                "status":"active",
                "finding":"benefit",
                "component_ids":["retriever"],
                "expires_at":"2026-02-01T00:00:00Z"
            }),
        );

        let plan = analyze_experience_maintenance(&[expired], "2026-03-01T00:00:00Z");
        let actions = plan["actions"].as_array().expect("actions array");
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["action"], "stale");
        assert_eq!(actions[0]["experience_id"], "expired");
    }

    #[test]
    fn invalid_expiry_does_not_trigger_a_mutation() {
        assert!(!experience_expired("not-a-date", "2026-03-01T00:00:00Z"));
    }

    #[test]
    fn opposing_findings_are_reported_without_choosing_a_winner() {
        let benefit = record(
            "benefit",
            "active",
            "2026-01-01T00:00:00Z",
            json!({"status":"active","finding":"benefit","component_ids":["planner"]}),
        );
        let regression = record(
            "regression",
            "active",
            "2026-02-01T00:00:00Z",
            json!({"status":"active","finding":"regression","component_ids":["planner"]}),
        );

        let plan = analyze_experience_maintenance(&[benefit, regression], "2026-03-01T00:00:00Z");
        assert_eq!(plan["actions"].as_array().expect("actions array").len(), 0);
        assert_eq!(plan["conflicts"].as_array().expect("conflicts array").len(), 1);
        assert_eq!(plan["conflicts"][0]["left_id"], "benefit");
        assert_eq!(plan["conflicts"][0]["right_id"], "regression");
    }
