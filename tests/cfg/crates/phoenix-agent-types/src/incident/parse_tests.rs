// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\incident\parse.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn timestamp_parses_the_daemon_shapes() {
        assert_eq!(
            timestamp_to_ms("2026-09-10T20:00:00.000Z"),
            Some(1_789_070_400_000)
        );
        // The motivating incident's window (the TS test's `Date.parse` ground truth).
        assert_eq!(
            timestamp_to_ms("2026-09-10T20:00:00Z"),
            Some(1_789_070_400_000)
        );
        // Date-only is UTC midnight.
        assert_eq!(timestamp_to_ms("2026-09-10"), Some(1_788_998_400_000));
        // Fractional seconds scale.
        assert_eq!(
            timestamp_to_ms("2026-09-10T20:00:00.7Z"),
            Some(1_789_070_400_700)
        );
        assert_eq!(
            timestamp_to_ms("2026-09-10T20:00:00.764Z"),
            Some(1_789_070_400_764)
        );
        // A zone offset shifts.
        assert_eq!(
            timestamp_to_ms("2026-09-10T22:02+02:00"),
            Some(1_789_070_520_000)
        );
        assert_eq!(
            timestamp_to_ms("2026-09-10T22:02+0200"),
            Some(1_789_070_520_000)
        );
        // Pre-epoch timestamps stay exact.
        assert_eq!(timestamp_to_ms("1969-12-31T23:59:59.999Z"), Some(-1));
    }

    #[test]
    fn timestamp_rejects_impossible_and_malformed_values() {
        assert_eq!(timestamp_to_ms("not-a-timestamp"), None);
        assert_eq!(timestamp_to_ms(""), None);
        assert_eq!(timestamp_to_ms("2026-13-01"), None);
        assert_eq!(timestamp_to_ms("2026-09-32"), None);
        assert_eq!(timestamp_to_ms("2026-02-31T00:00:00Z"), None);
        assert_eq!(timestamp_to_ms("2026-09-10T25:00:00Z"), None);
        assert_eq!(timestamp_to_ms("2026-09-10T20:00:00."), None);
        assert_eq!(timestamp_to_ms("2026-09-10T20:00:00+25:00"), None);
        assert_eq!(timestamp_to_ms("2026-09-10T20:00:00+02:60"), None);
    }

    #[test]
    fn log_line_parses_the_structured_record() {
        let entry = parse_incident_log_line(
            r#"{"ts":"2026-09-10T20:02:53.374Z","level":"error","component":"ai.provider","pid":53615,"msg":"provider stream failure","kind":"rate_limit","status":429}"#,
        )
        .expect("valid line");
        assert_eq!(entry.time_ms, 1_789_070_573_374);
        assert_eq!(entry.level, "error");
        assert_eq!(entry.component, "ai.provider");
        assert_eq!(entry.pid, Some(53615));
        assert_eq!(entry.socket_path, None);
        assert_eq!(
            entry.fields.get("kind").and_then(serde_json::Value::as_str),
            Some("rate_limit")
        );
        assert_eq!(
            entry
                .fields
                .get("status")
                .and_then(serde_json::Value::as_i64),
            Some(429)
        );
    }

    #[test]
    fn log_line_defaults_level_and_component() {
        let entry = parse_incident_log_line(r#"{"ts":"2026-09-10T20:00:00Z","msg":"hi"}"#)
            .expect("valid line");
        assert_eq!(entry.level, "warn");
        assert_eq!(entry.component, "unknown");
    }

    #[test]
    fn log_line_skips_malformed_records() {
        assert!(parse_incident_log_line("").is_none());
        assert!(parse_incident_log_line("   ").is_none());
        assert!(parse_incident_log_line("this is not json").is_none());
        assert!(parse_incident_log_line(r#"{"noTs":true,"msg":"missing ts"}"#).is_none());
        assert!(parse_incident_log_line(r#"{"ts":123,"msg":"ts must be a string"}"#).is_none());
        assert!(parse_incident_log_line(r#"{"ts":"garbage","msg":true}"#).is_none());
        assert!(parse_incident_log_line(r#"{"ts":"2026-09-10T20:00:00Z"}"#).is_none());
        assert!(parse_incident_log_line(r#"["an","array"]"#).is_none());
    }

    #[test]
    fn daemon_log_line_parses_supervisor_and_worker_lines() {
        let supervisor = parse_incident_daemon_log_line(
            "[2026-09-10T20:02:39.765Z] supervisor: Supervisor command attach failed: Error: Timed out waiting for daemon worker response to attach",
        )
        .expect("supervisor line");
        assert_eq!(supervisor.component, "coding-agent.daemon-supervisor");
        assert_eq!(
            supervisor.msg,
            "Supervisor command attach failed: Error: Timed out waiting for daemon worker response to attach"
        );
        assert_eq!(supervisor.time_ms, 1_789_070_559_765);
        assert_eq!(supervisor.level, "warn");
        assert_eq!(supervisor.pid, None);

        let worker = parse_incident_daemon_log_line(
            "[2026-09-10T20:23:24.945Z] uncaught exception: Error: write EPIPE",
        )
        .expect("worker line");
        assert_eq!(worker.component, "coding-agent.daemon");
        assert_eq!(worker.msg, "uncaught exception: Error: write EPIPE");
    }

    #[test]
    fn daemon_log_line_skips_malformed_lines() {
        assert!(parse_incident_daemon_log_line("not a log line").is_none());
        assert!(parse_incident_daemon_log_line("[not-a-timestamp] supervisor: msg").is_none());
        assert!(parse_incident_daemon_log_line("[]").is_none());
        assert!(parse_incident_daemon_log_line("[2026-09-10T20:00:00Z]   ").is_none());
        assert!(parse_incident_daemon_log_line("[2026-09-10T20:00:00Z] supervisor:").is_none());
    }
