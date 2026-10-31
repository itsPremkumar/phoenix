// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-gateway\src\adapter.rs
// original inline module name: tests

    use super::*;
    use std::sync::Mutex;

    /// An adapter that records what it was asked to do.
    struct RecordingAdapter {
        sent: Mutex<Vec<(String, OutboundMessage)>>,
        interactions: Mutex<Vec<(String, Interaction)>>,
        connected: Mutex<bool>,
        supports_interactions: bool,
    }

    impl RecordingAdapter {
        fn new(supports_interactions: bool) -> Self {
            Self {
                sent: Mutex::new(Vec::new()),
                interactions: Mutex::new(Vec::new()),
                connected: Mutex::new(false),
                supports_interactions,
            }
        }
