// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\daemon\update_flow\roster.rs
// original inline module name: tests

    use super::*;

    fn rt<T: serde::Serialize + for<'de> serde::Deserialize<'de>>(json: &str) {
        let original: serde_json::Value = serde_json::from_str(json).unwrap();
        let parsed: T = serde_json::from_str(json).expect("deserialize");
        let out = serde_json::to_string(&parsed).expect("serialize");
        let reparsed: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(original, reparsed, "round trip changed the value: {out}");
    }

    /// A full roster in the spec §8 shape (mirrored in
    /// `tests/update_flow_artifacts.rs` with the full spec example).
    const ROSTER_JSON: &str = r#"{
        "format_version": 1,
        "update_id": "018f1234-abcd-7abc-8def-0123456789ab",
        "socket_path": "/tmp/prime-agent-1000/daemon.sock",
        "created_at": "2026-10-01T12:00:00Z",
        "supervisor": {"pid": 4242, "process_start_id": "4242/170000", "generation": "gen-7"},
        "binary": {"from_version": "0.9.5", "to_version": "0.9.6"},
        "sessions": [
            {
                "session_id": "01a0b4f6-0000-7000-8000-000000000001",
                "active_session_id": "a-1",
                "session_file": "~/.prime/agent/sessions/01a0b4f6-0000-7000-8000-000000000001.jsonl",
                "name": "worker-1",
                "kind": "top-level",
                "rlm_depth": 0,
                "cwd": "/home/ubuntu/prime-agent-rs",
                "runtime_config": {"model": "glm-5.3"},
                "queue": {"next_turn": [], "actions": {"pending": []}},
                "in_flight": {
                    "streaming": false, "compacting": false, "bash_running": true,
                    "rlm_children": false, "retrying": false, "prompt_in_flight": false
                },
                "should_resume": true
