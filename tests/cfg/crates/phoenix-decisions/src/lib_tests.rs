// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-decisions\src\lib.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    fn key(tool: &str, arguments: serde_json::Value) -> DecisionKey {
        DecisionKey::derive(tool, &arguments, "fp")
    }

    #[test]
    fn the_key_ignores_the_order_of_the_arguments() {
        let first = key("fs_read", json!({"path": "a.rs", "limit": 5}));
        let second = key("fs_read", json!({"limit": 5, "path": "a.rs"}));
        assert_eq!(first.digest, second.digest);
    }

    #[test]
    fn the_key_separates_different_tools_and_arguments() {
        let base = key("fs_read", json!({"path": "a.rs"}));
        assert_ne!(base.digest, key("fs_grep", json!({"path": "a.rs"})).digest);
        assert_ne!(base.digest, key("fs_read", json!({"path": "b.rs"})).digest);
    }

    #[test]
    fn the_key_separates_different_fingerprints() {
        let first = DecisionKey::derive("fs_read", &json!({"path": "a.rs"}), "digest-1");
        let second = DecisionKey::derive("fs_read", &json!({"path": "a.rs"}), "digest-2");
        assert_ne!(first.digest, second.digest);
    }

    #[test]
    fn shadow_mode_records_but_never_serves() {
        let mut cache = DecisionCache::new(DecisionMode::Shadow, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        cache.store(decision.clone(), "the contents", false, 120);
        assert!(matches!(cache.lookup(&decision), Lookup::ShadowHit(_)));
        assert_eq!(cache.stats().served, 0);
        assert_eq!(cache.stats().shadow_hits, 1);
        assert_eq!(cache.stats().stored, 1);
    }

    #[test]
    fn live_mode_serves_the_recorded_decision() {
        let mut cache = DecisionCache::new(DecisionMode::Live, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        cache.store(decision.clone(), "the contents", false, 120);
        let lookup = cache.lookup(&decision);
        match lookup {
            Lookup::Serve(served) => assert_eq!(served.output, "the contents"),
            other => panic!("expected a served decision, got {other:?}"),
        }
        assert_eq!(cache.stats().served, 1);
        assert_eq!(cache.stats().saved_tokens, 120);
