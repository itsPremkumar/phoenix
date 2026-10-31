// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\recipes.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::{FinishReason, ProviderKind};
    use phoenix_models::registry::ModelRegistry;
    use phoenix_models::types::{ChatRequest, ChatResponse, ChatStream, UpstreamModel};
    use phoenix_models::ChatProvider;
    use phoenix_storage::Store;

    fn step(id: &str) -> PlanStep {
        PlanStep {
            id: id.into(),
            title: id.into(),
            description: format!("do {id}"),
            role: None,
            depends_on: Vec::new(),
            acceptance: None,
            sub_recipe: None,
            priority: 0,
        }
