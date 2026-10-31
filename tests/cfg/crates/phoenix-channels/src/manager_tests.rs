// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-channels\src\manager.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::RiskLevel;

    struct FakeAdapter;

    #[async_trait]
    impl ChannelAdapter for FakeAdapter {
        fn id(&self) -> &'static str {
            "fake"
        }
        fn display_name(&self) -> &'static str {
            "Fake"
        }
        async fn health(&self) -> ChannelHealth {
            ChannelHealth::Ok
        }
        async fn deliver(
            &self,
            _target: &ChannelTarget,
            _message: &OutboundMessage,
        ) -> std::result::Result<DeliveryReceipt, ChannelError> {
            Ok(DeliveryReceipt {
                message_id: Some("1".into()),
                timestamp: None,
            })
        }
