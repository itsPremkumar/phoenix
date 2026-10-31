// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-swarm\src\storage\sqlite.rs
// original inline module name: persisted_enum_tests

    use super::{
        event_kind_from, lease_state_from, proposal_status_from, session_status_from,
        trust_from,
    };

    #[test]
    fn every_known_persisted_enum_value_round_trips() {
        for value in ["available", "claimed", "held", "completed", "expired", "reclaimed"] {
            assert!(lease_state_from(value).is_ok(), "lease state {value}");
        }
        for value in ["registered", "active", "idle", "draining", "disconnected", "revoked"] {
            assert!(session_status_from(value).is_ok(), "session status {value}");
        }
        for value in [
            "credential_issued", "credential_rotated", "credential_revoked", "worker_registered",
            "heartbeat", "worker_disconnected", "lease_claimed", "lease_expired", "lease_reclaimed",
            "task_completed", "message_sent", "message_acked", "note_posted", "plan_proposed",
            "plan_validated", "plan_activated", "capacity_changed", "dead_letter", "recovery_action",
        ] {
            assert!(event_kind_from(value).is_ok(), "event kind {value}");
        }
        for value in ["unverified", "corroborated", "attested", "contested"] {
            assert!(trust_from(value).is_ok(), "trust class {value}");
        }
        for value in ["draft", "proposed", "validated", "activated", "rejected", "superseded"] {
            assert!(proposal_status_from(value).is_ok(), "proposal status {value}");
        }
