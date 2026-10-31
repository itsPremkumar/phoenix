// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\flow.rs
// original inline module name: tests

    use super::*;

    fn definitions(names: &[&str]) -> BTreeMap<String, FlowTaskDefinition> {
        names
            .iter()
            .map(|name| {
                (
                    (*name).to_string(),
                    FlowTaskDefinition {
                        title: format!("{name} task"),
                        ..FlowTaskDefinition::default()
                    },
                )
