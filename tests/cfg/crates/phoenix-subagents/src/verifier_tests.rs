// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\verifier.rs
// original inline module name: tests

    use super::*;
    use crate::budget::Budget;
    use crate::events::NullEventSink;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ProgressReporter, ResolvedSpec};
    use phoenix_core::RunId;
    use std::sync::Arc;

    fn context(schema: Option<Value>, guidelines: Vec<String>) -> ChildContext {
        let run_id = RunId::new();
        ChildContext {
            run_id: run_id.clone(),
            request: crate::spawn::SpawnRequest::new("verify me"),
            spec: ResolvedSpec {
                preset_id: None,
                role_id: None,
                soul: String::new(),
                guidelines,
                toolsets: Vec::new(),
                output_schema: schema,
            },
            budget: Budget::default(),
            lineage: Lineage::root(&run_id),
            cancel: CancelFlag::new(),
            progress: ProgressReporter::new(run_id.to_string(), Arc::new(NullEventSink)),
        }
