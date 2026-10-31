// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\capture.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_capture_never_holds_a_credential() {
        let mut redactor = Redactor::new();
        redactor.register_secret("sk-super-secret-value");
        let event = build_event(
            "openai",
            "provider-transport-completion",
            "POST",
            "https://api.example.invalid/v1/chat/completions",
            &[(
                "Authorization".to_string(),
                "Bearer sk-super-secret-value".to_string(),
            )],
            Some(&serde_json::json!({"model": "gpt-4o", "key": "sk-super-secret-value"})),
            Some(200),
            Some("{\"ok\":true}"),
            12,
            None,
            &redactor,
        );
        let rendered = serde_json::to_string(&event).unwrap();
        assert!(!rendered.contains("sk-super-secret-value"));
        assert_eq!(event.request_headers["Authorization"], CAPTURE_REDACTED);
    }

    #[test]
    fn a_captured_body_is_bounded() {
        let redactor = Redactor::new();
        let big = "x".repeat(MAX_CAPTURE_BODY_BYTES + 100);
        let event = build_event(
            "openai",
            "provider-transport-completion",
            "POST",
            "https://api.example.invalid/v1/chat/completions",
            &[],
            None,
            Some(200),
            Some(&big),
            1,
            None,
            &redactor,
        );
        let body = event.response_body.unwrap();
        assert!(body.len() <= MAX_CAPTURE_BODY_BYTES + 32);
        assert!(body.ends_with("[truncated]"));
    }

    #[test]
    fn the_memory_sink_keeps_the_newest_events() {
        let sink = MemoryCaptureSink::new();
        for index in 0..600 {
            sink.record(&CaptureEvent {
                id: format!("cap_{index}"),
                at: chrono::Utc::now().to_rfc3339(),
                provider: "openai".into(),
                seam: "seam".into(),
                method: "POST".into(),
                url: "https://example.invalid".into(),
                request_headers: Default::default(),
                request_body: None,
                status: Some(200),
                response_body: None,
                duration_ms: 1,
                error: None,
            });
