// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-channels\src\adapters.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_signature_round_trips() {
        let adapter = WebhookAdapter::new("hook", "secret", None);
        let body = b"{\"text\":\"hello\"}";
        let signature = adapter.sign(body);
        assert!(adapter.verify(body, &signature));
        assert!(!adapter.verify(b"{\"text\":\"other\"}", &signature));
    }

    #[test]
    fn a_wrong_signature_is_refused() {
        let adapter = WebhookAdapter::new("hook", "secret", None);
        assert!(!adapter.verify(b"body", "sha256=0000"));
        assert!(!adapter.verify(b"body", ""));
    }

    #[test]
    fn a_body_becomes_an_inbound_message() {
        let body = json!({"chat_id": "c1", "text": "hello", "sender_id": "u1"});
        let message = parse_body("hook", &body).expect("parsed");
        assert_eq!(message.channel, "hook");
        assert_eq!(message.chat_id, "c1");
        assert_eq!(message.text, "hello");
        assert!(message.is_direct);
    }

    #[test]
    fn a_body_without_a_chat_is_refused() {
        assert!(parse_body("hook", &json!({"text": "hello"})).is_none());
    }

    #[test]
    fn a_channel_without_a_secret_is_unavailable() {
        let adapter = WebhookAdapter::new("hook", "  ", None);
        let health = futures_lite_block_on(adapter.health());
        assert!(matches!(health, ChannelHealth::Unavailable { .. }));
    }

    /// A tiny blocking helper, so the test does not need an async runtime.
    fn futures_lite_block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(future)
    }
