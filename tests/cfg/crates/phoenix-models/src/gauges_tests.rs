// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\gauges.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn the_wire_list_parses_with_its_rules() {
        let now = now_millis();
        let value = json!([
            {"id": "day", "used_bp": 2500, "resets_at_ms": now + 3_600_000},
            {"id": "week", "scope": "all", "used_bp": 7000},
            {"id": "top_tier", "scope": "top_tier", "used_bp": 10000},
            // Dropped, never misread:
            {"id": "day", "used_bp": 1},                    // repeated id
            {"id": "odd", "scope": "galactic", "used_bp": 1}, // unknown scope
            {"id": "over", "used_bp": 10001},                // out of range
            {"id": "floaty", "used_bp": 12.5},               // not an integer
            {"used_bp": 1},                                  // no id
            "nonsense",                                      // not an object
            {"id": "future", "used_bp": 1, "resets_at_ms": now + 400 * 24 * 60 * 60 * 1000}
        ]);
        let gauges = parse_gauges(&value).expect("the list parses");
        assert_eq!(gauges.len(), 4);
        assert_eq!(gauges[0].scope, "all");
        assert!(gauges[0].resets_at_ms.is_some());
        assert!(gauges[2].full());
        assert!(!gauges[0].full());
        assert_eq!(gauges[0].used_fraction(), 0.25);
        // An implausible reset drops the timestamp, not the gauge.
        let future = gauges
            .iter()
            .find(|g| g.id == "future")
            .expect("the gauge survives with its reset dropped");
        assert_eq!(future.resets_at_ms, None);
    }

    #[test]
    fn unreadable_input_yields_none_and_strings_parse() {
        assert!(parse_gauges(&json!(null)).is_none());
        assert!(parse_gauges(&json!([])).is_none());
        assert!(parse_gauges(&json!({})).is_none());
        let as_string = serde_json::to_string(&json!([{"id": "day", "used_bp": 1000}])).unwrap();
        let gauges = parse_gauges(&Value::String(as_string)).expect("the string form parses");
        assert_eq!(gauges[0].id, "day");
    }

    #[test]
    fn the_binding_gauge_is_the_full_one_that_frees_last() {
        let gauges = vec![
            WindowGauge {
                id: "day".into(),
                scope: SCOPE_ALL.into(),
                label: "Day".into(),
                used_bp: 9_000,
                resets_at_ms: Some(1_000),
            },
            WindowGauge {
                id: "month".into(),
                scope: SCOPE_ALL.into(),
                label: "Month".into(),
                used_bp: 10_000,
                resets_at_ms: Some(9_000),
            },
        ];
        assert_eq!(binding_gauge(&gauges).map(|g| g.id.as_str()), Some("month"));

        // None full: the fullest binds.
        let calm = vec![WindowGauge {
            id: "week".into(),
            scope: SCOPE_ALL.into(),
            label: "Week".into(),
            used_bp: 4_000,
            resets_at_ms: None,
        }];
        assert_eq!(binding_gauge(&calm).map(|g| g.id.as_str()), Some("week"));

        // A top-tier gauge never binds the all scope.
        let top = vec![WindowGauge {
            id: "top_tier".into(),
            scope: SCOPE_TOP_TIER.into(),
            label: "Top".into(),
            used_bp: 10_000,
            resets_at_ms: None,
        }];
        assert!(binding_gauge(&top).is_none());
        assert!(top_tier_gauge(&top).is_some());
    }

    #[test]
    fn the_words_table_names_the_known_ids_and_falls_back() {
        let day = WindowGauge {
            id: "day".into(),
            scope: SCOPE_ALL.into(),
            label: "Whatever".into(),
            used_bp: 0,
            resets_at_ms: None,
        };
        assert_eq!(gauge_title(&day), "Today");
        assert_eq!(gauge_limit_name(&day), "daily");
        assert_eq!(gauge_short(&day), "today");
        let custom = WindowGauge {
            id: "custom-x".into(),
            scope: SCOPE_ALL.into(),
            label: "Custom Window".into(),
            used_bp: 0,
            resets_at_ms: None,
        };
        assert_eq!(gauge_title(&custom), "Custom Window");
    }

    #[test]
    fn payment_pauses_are_recognised() {
        assert!(paused_for_payment(Some("payment_past_due")));
        assert!(!paused_for_payment(Some("rate_limited")));
        assert!(!paused_for_payment(None));
    }
