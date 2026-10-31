// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-plugins\src\host.rs
// original inline module name: tests

    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn protocol_frames_are_bounded_and_response_envelopes_are_correlated() {
        let valid = decode_protocol_frame("{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{}}\n")
            .unwrap();
        assert_eq!(valid["id"], 7);
        assert!(decode_protocol_frame("{}").is_err());
        let oversized = format!("{}\n", "x".repeat(MAX_PROTOCOL_FRAME_BYTES));
        assert!(decode_protocol_frame(&oversized).is_err());

        let response = json!({"jsonrpc":"2.0", "id":7, "result":{}});
        assert!(validate_response_envelope(&response, 7).is_ok());
        assert!(validate_response_envelope(&response, 8).is_err());
        assert!(validate_response_envelope(&json!({"id":7}), 7).is_err());
