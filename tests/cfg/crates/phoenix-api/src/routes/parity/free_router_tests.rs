// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\free_router.rs
// original inline module name: tests

    use super::*;

    fn state_with(name: &str, healthy: Option<bool>, failures: u32, cooldown_until: f64, models: &[&str]) -> FreeRouterState {
        let mut state = FreeRouterState::default();
        let entry = FreeProviderState {
            healthy,
            consecutive_failures: failures,
            cooldown_until,
            models: models.iter().map(|model| (*model).to_string()).collect(),
            ..Default::default()
        };
        state.providers.insert(name.to_string(), entry);
        state
    }

    fn order(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn a_chat_success_resets_health_and_cooldown() {
        let mut state = state_with("a", Some(false), 3, 999.0, &["m1"]);
        state.mark_success("a", 123.456, 10.0);
        let entry = &state.providers["a"];
        assert_eq!(entry.healthy, Some(true));
        assert_eq!(entry.consecutive_failures, 0);
        assert_eq!(entry.cooldown_until, 0.0);
        assert_eq!(entry.latency_ms, Some(123.46));
    }

    #[test]
    fn failures_double_the_cooldown_up_to_the_ceiling() {
        let mut state = FreeRouterState::default();
        let now = 1000.0;
        state.mark_failure("a", "boom", now, now as i64);
        let first = state.providers["a"].cooldown_until - now;
        state.mark_failure("a", "boom", now, now as i64);
        let second = state.providers["a"].cooldown_until - now;
        assert!(first > 0.0 && first <= COOLDOWN_MAX_SECONDS);
        assert!(second > first * 1.5, "the window must grow: {first} then {second}");
        for _ in 0..20 {
            state.mark_failure("a", "boom", now, now as i64);
        }
        let capped = state.providers["a"].cooldown_until - now;
        assert!(capped <= COOLDOWN_MAX_SECONDS * (1.0 + COOLDOWN_JITTER) + 1.0);
    }

    #[test]
    fn an_inconclusive_probe_never_proves_death() {
        let mut state = state_with("a", None, 0, 0.0, &["m1"]);
        state.mark_discovery("a", false, Vec::new(), Some("catalog refused".into()), "t".into());
        assert_eq!(state.providers["a"].healthy, None);
        let mut state = state_with("a", Some(true), 0, 0.0, &["m1"]);
        state.mark_discovery("a", false, Vec::new(), None, "t".into());
        assert_eq!(state.providers["a"].healthy, Some(true), "an observed success is not revoked by a probe");
    }

    #[test]
    fn candidates_rank_health_then_order_and_skip_cooldowns() {
        let mut state = FreeRouterState::default();
        let mut a = FreeProviderState { healthy: Some(false), cooldown_until: 10_000.0, ..Default::default() };
        a.models = vec!["am".to_string()];
        state.providers.insert("a".to_string(), a);
        let mut b = FreeProviderState { healthy: Some(true), ..Default::default() };
        b.models = vec!["bm".to_string()];
        state.providers.insert("b".to_string(), b);
        let mut c = FreeProviderState::default();
        c.models = vec!["cm".to_string()];
        state.providers.insert("c".to_string(), c);
        let order = order(&["a", "b", "c"]);
        let pairs = state.candidates("auto", None, &order, &BTreeMap::new(), 0.0).expect("candidates");
        // `a` is cooling down and skipped; healthy `b` outranks unmeasured `c`
        // even though `a` is first in the configured order.
        assert_eq!(
            pairs,
            vec![
                ("b".to_string(), "bm".to_string()),
                ("c".to_string(), "cm".to_string()),
            ]
        );
    }

    #[test]
    fn all_cooling_down_reports_the_earliest_retry() {
        let mut state = FreeRouterState::default();
        let mut a = FreeProviderState { cooldown_until: 2_000.0, ..Default::default() };
        a.models = vec!["am".to_string()];
        state.providers.insert("a".to_string(), a);
        let mut b = FreeProviderState { cooldown_until: 1_500.0, ..Default::default() };
        b.models = vec!["bm".to_string()];
        state.providers.insert("b".to_string(), b);
        let order = order(&["a", "b"]);
        let error = state
            .candidates("auto", None, &order, &BTreeMap::new(), 1_000.0)
            .expect_err("everything is cooling down");
        match error {
            FreeRouterUnavailable::AllCoolingDown { count, retry_after_seconds } => {
                assert_eq!(count, 2);
                assert!((retry_after_seconds - 500.0).abs() < 1.0);
            }
            other => panic!("wrong unavailability: {other:?}"),
        }
