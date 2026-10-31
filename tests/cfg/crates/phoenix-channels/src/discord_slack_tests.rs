// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-channels\src\discord_slack.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_discord_adapter_without_a_token_is_unavailable() {
        let adapter = DiscordAdapter::new("", vec!["1".into()]);
        let health = futures_block_on(adapter.health());
        assert!(matches!(health, ChannelHealth::Unavailable { .. }));
    }

    #[test]
    fn a_slack_adapter_without_a_token_is_unavailable() {
        let adapter = SlackAdapter::new("", vec!["C1".into()]);
        let health = futures_block_on(adapter.health());
        assert!(matches!(health, ChannelHealth::Unavailable { .. }));
    }

    /// A tiny blocking helper, so the test does not need an async runtime.
    fn futures_block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(future)
    }
