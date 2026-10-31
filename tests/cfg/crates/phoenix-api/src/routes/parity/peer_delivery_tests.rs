// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\peer_delivery.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn inbound_url_keeps_a_path_prefix() {
        assert_eq!(
            peer_inbound_url("https://peer.example/base").unwrap(),
            "https://peer.example/base/api/peer-network/inbound/messages"
        );
        assert_eq!(
            peer_inbound_url("http://127.0.0.1:8181").unwrap(),
            "http://127.0.0.1:8181/api/peer-network/inbound/messages"
        );
        assert_eq!(
            peer_inbound_url("https://peer.example/").unwrap(),
            "https://peer.example/api/peer-network/inbound/messages"
        );
    }

    #[test]
    fn refused_endpoints_never_become_urls() {
        for refused in [
            "file:///etc/passwd",
            "ftp://peer.example",
            "https://user:pass@peer.example",
            "http://169.254.169.254",
            "http://metadata.google.internal/computeMetadata",
            "",
            "not a url",
        ] {
            assert!(peer_inbound_url(refused).is_err(), "{refused} must be refused");
        }
