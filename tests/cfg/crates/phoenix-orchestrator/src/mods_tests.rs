// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\mods.rs
// original inline module name: tests

    use super::*;
    use phoenix_storage::mods::{ModRule, ACTION_DENY, ACTION_HOLD, ACTION_NOTE};

    fn rule(id: &str, position: i64, pattern: &str, action: &str) -> ModRule {
        ModRule {
            id: id.to_string(),
            name: id.to_string(),
            origin: "mod".to_string(),
            position,
            command_pattern: pattern.to_string(),
            argument_contains: None,
            action: action.to_string(),
            reason: format!("{id} says so"),
            enabled: true,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
