// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\mods.rs
// original inline module name: tests

    use super::*;

    fn manifest() -> ModManifest {
        ModManifest {
            id: "statusline".into(),
            name: "Status line".into(),
            version: "1.0.0".into(),
            description: "Shows the branch.".into(),
            capabilities: vec![Capability::UiPanels, Capability::EventTurns],
            panels: vec![ModPanel {
                id: "primary".into(),
                order: 0,
                title: "branch".into(),
            }],
            commands: Vec::new(),
            tools: Vec::new(),
            events: vec!["turn_start".into()],
        }
