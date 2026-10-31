// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\peer_discovery.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn discovery_beacons_are_sanitized_and_metadata_targets_are_rejected() {
        let local = json!({
            "agent_id": "phoenix-local",
            "name": "Phoenix",
            "url": "http://127.0.0.1:8080",
            "secret": "must-not-be-advertised",
        });
        let beacon = discovery_beacon(&local);
        assert!(beacon.get("secret").is_none());
        assert_eq!(beacon["type"], "alpha-discovery");
        let hostile = json!({
            "protocol": "alpha-a2a",
            "protocol_version": "1.0",
            "agent_id": "alpha-hostile",
            "name": "Hostile",
            "url": "http://169.254.169.254/latest/meta-data",
        });
        assert!(validate_beacon(&serde_json::to_vec(&hostile).unwrap(), Some("phoenix-local")).is_none());
    }

    #[test]
    fn discovered_card_allowlists_fields_and_skips_our_own_identity() {
        let remote = json!({
            "type": "alpha-discovery",
            "protocol": "alpha-a2a",
            "protocol_version": "1.0",
            "agent_id": "alpha-remote",
            "name": "Alpha Remote",
            "description": "peer",
            "version": "1.2",
            "url": "http://192.168.1.8:8080",
            "websocket_url": "ws://192.168.1.8:8080/api/peer-network/ws",
            "capabilities": ["chat", 4],
            "skills": [{"name": "search", "description": "Find public information", "secret": "omit"}],
            "pairing_code": "never-store-this",
        });
        let encoded = serde_json::to_vec(&remote).unwrap();
        let peer = validate_beacon(&encoded, Some("phoenix-local")).unwrap();
        assert_eq!(peer["source"], "udp");
        assert_eq!(peer["capabilities"], json!(["chat"]));
        assert_eq!(peer["skills"], json!([{"name": "search", "description": "Find public information"}]));
        assert!(peer.get("pairing_code").is_none());
        assert!(validate_beacon(&encoded, Some("alpha-remote")).is_none());
        let mut wrong_type = remote.clone();
        wrong_type["type"] = json!("unrelated-packet");
        assert!(validate_beacon(&serde_json::to_vec(&wrong_type).unwrap(), Some("phoenix-local")).is_none());
