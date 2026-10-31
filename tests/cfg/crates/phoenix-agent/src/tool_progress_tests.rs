// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\tool_progress.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    fn event(progress: f64, total: Option<f64>) -> ProgressEvent {
        ProgressEvent {
            progress_token: json!(7),
            progress,
            total,
            message: Some("working".into()),
        }
    }

    #[test]
    fn the_first_and_done_emissions_pass_and_the_rest_throttle() {
        let mut state = ThrottleState::new();
        assert!(relay(&mut state, &event(0.0, Some(10.0)), Some("mcp.x.y")).is_some());

        // Within 0.5 s of the last admitted emission: dropped.
        assert!(relay(&mut state, &event(1.0, Some(10.0)), None).is_none());
        // The done report always passes, even inside the window.
        assert!(relay(&mut state, &event(10.0, Some(10.0)), None).is_some());

        // The pure predicate agrees with the state machine: nothing admitted
        // yet, a done report, and an ordinary report after the window.
        assert!(passes_throttle(None, 1.0, Some(10.0)));
        assert!(passes_throttle(
            Some(Instant::now()),
            10.0,
            Some(10.0)
        ));
        assert!(passes_throttle(
            Some(Instant::now() - Duration::from_millis(600)),
            5.0,
            Some(10.0)
        ));
        assert!(!passes_throttle(Some(Instant::now()), 5.0, Some(10.0)));
        let _ = Duration::from_millis(0);
    }

    #[test]
    fn the_payload_carries_the_upstream_shape() {
        let payload = tool_progress_payload(
            Some("mcp.search.query"),
            Some("page 2"),
            &json!(7),
            5.0,
            Some(10.0),
        );
        assert_eq!(payload["tool_id"], json!("7"));
        assert_eq!(payload["name"], json!("mcp.search.query"));
        assert_eq!(payload["progress"], json!(5.0));
        assert_eq!(payload["total"], json!(10.0));
        assert_eq!(payload["percent"], json!(50));
        assert_eq!(payload["message"], json!("page 2"));

        // No total: the percent is absent, not guessed.
        let payload = tool_progress_payload(None, None, &json!(1), 3.0, None);
        assert_eq!(payload["percent"], Value::Null);
        assert_eq!(payload["name"], json!(""));
    }

    #[test]
    fn concurrent_calls_throttle_independently() {
        let mut state = ThrottleState::new();
        let mut first = event(0.0, None);
        first.progress_token = json!("a");
        let mut second = event(0.0, None);
        second.progress_token = json!("b");
        assert!(relay(&mut state, &first, None).is_some());
        assert!(relay(&mut state, &second, None).is_some());
        // Both are over their own budget now.
        assert!(relay(&mut state, &first, None).is_none());
        assert!(relay(&mut state, &second, None).is_none());
    }
