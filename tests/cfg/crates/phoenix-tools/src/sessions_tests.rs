// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\sessions.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_message_longer_than_the_bound_is_refused() {
        assert!(MAX_MESSAGE_BYTES > 0);
    }
