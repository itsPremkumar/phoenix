// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-extensions\src\channel.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_minimal_channel_is_valid() {
        let channel = ChannelSurface::new("telegram.channel");
        assert!(check(&channel, &[]).is_ok());
    }

    #[test]
    fn a_channel_may_stream_its_reply() {
        let mut channel = ChannelSurface::new("slack.channel");
        channel.reply.transport = ReplyTransport::Stream;
        assert!(check(&channel, &[]).is_ok());
    }

    #[test]
    fn an_unbounded_egress_is_refused() {
        let mut channel = ChannelSurface::new("telegram.channel");
        channel.egress.push(EgressSurface {
            scheme: "https".to_string(),
            host: "api.telegram.org".to_string(),
            methods: vec!["POST".to_string()],
            credential_handle: None,
            exact_paths: Vec::new(),
            path_prefixes: Vec::new(),
            injection: false,
        });
        assert!(matches!(
            check(&channel, &[]),
            Err(ChannelError::UnboundedEgress { .. })
        ));
    }

    #[test]
    fn a_bounded_egress_is_accepted() {
        let mut channel = ChannelSurface::new("telegram.channel");
        channel.egress.push(EgressSurface {
            scheme: "https".to_string(),
            host: "api.telegram.org".to_string(),
            methods: vec!["POST".to_string()],
            credential_handle: Some("telegram_bot_token".to_string()),
            exact_paths: Vec::new(),
            path_prefixes: vec!["/bot{token}/".to_string()],
            injection: true,
        });
        assert!(check(&channel, &["telegram_bot_token".to_string()]).is_ok());
