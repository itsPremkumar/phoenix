// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-channels\src\relay.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_dingtalk_signature_is_percent_encoded_hmac() {
        let adapter = DingTalkAdapter::new("token", Some("secret".to_string()));
        let url = adapter.webhook_url();
        assert!(url.starts_with(
            "https://oapi.dingtalk.com/robot/send?access_token=token&timestamp="
        ));
        // The signature parameter is present, and base64's `+`, `/` and `=`
        // never appear literally: they are percent-encoded for the query.
        let sign = url.split("&sign=").nth(1).unwrap_or_default();
        assert!(!sign.is_empty());
        assert!(!sign.contains('+'), "raw plus in signature: {sign}");
        assert!(!sign.contains('/') && !sign.contains('='), "raw base64 punctuation in signature: {sign}");
    }

    #[test]
    fn an_unsigned_dingtalk_webhook_has_no_signature_parameter() {
        let adapter = DingTalkAdapter::new("token", None);
        assert_eq!(
            adapter.webhook_url(),
            "https://oapi.dingtalk.com/robot/send?access_token=token"
        );
    }

    #[test]
    fn media_messages_are_refused_before_any_http_call() {
        let error = relay_text(&OutboundMessage::File {
            path: "/tmp/report.pdf".to_string(),
            caption: Some("report".to_string()),
        });
        assert!(error.is_err());
        let text = relay_text(&OutboundMessage::Text {
            text: "hello".to_string(),
        });
        assert_eq!(text.expect("text"), "hello");
    }

    #[test]
    fn oversized_text_is_refused_locally() {
        let long = "x".repeat(RELAY_MAX_MESSAGE_CHARS + 1);
        assert!(relay_text(&OutboundMessage::Text { text: long }).is_err());
    }

    #[test]
    fn lifecycle_only_adapters_refuse_delivery_with_their_reason() {
        let wechat = WeChatAdapter::new(true);
        let error = tokio_block_on(wechat.deliver(
            &ChannelTarget::new("wechat", "chat-1"),
            &OutboundMessage::Text {
                text: "hi".to_string(),
            },
        ));
        assert!(matches!(error, Err(ChannelError::Refused { channel, .. }) if channel == "wechat"));

        let buzz = BuzzAdapter::new(true);
        let error = tokio_block_on(buzz.deliver(
            &ChannelTarget::new("buzz", "chat-1"),
            &OutboundMessage::Text {
                text: "hi".to_string(),
            },
        ));
        assert!(matches!(error, Err(ChannelError::Refused { channel, .. }) if channel == "buzz"));
    }

    #[test]
    fn unconfigured_lifecycle_adapters_report_unavailable_health() {
        let wechat = WeChatAdapter::new(false);
        assert!(matches!(
            tokio_block_on(wechat.health()),
            ChannelHealth::Unavailable { .. }
        ));
        let configured = WeChatAdapter::new(true);
        assert!(matches!(
            tokio_block_on(configured.health()),
            ChannelHealth::Degraded { .. }
        ));
    }

    /// The tests only await adapter calls; a tiny current-thread runtime keeps
    /// them independent of the caller's executor.
    fn tokio_block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime")
            .block_on(future)
    }
