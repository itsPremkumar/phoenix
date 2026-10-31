// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\executor.rs
// original inline module name: tests

    use super::*;
    use crate::budget::Budget;
    use crate::events::{EventSink, InMemoryEventSink};
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ProgressReporter, SpawnRequest};
    use std::sync::Arc;
    use std::time::Duration;

    fn context() -> ChildContext {
        let run_id = phoenix_core::RunId::new();
        ChildContext {
            run_id: run_id.clone(),
            request: SpawnRequest::new("test goal"),
            spec: crate::spawn::ResolvedSpec {
                preset_id: None,
                role_id: None,
                soul: String::new(),
                guidelines: Vec::new(),
                toolsets: Vec::new(),
                output_schema: None,
            },
            budget: Budget::default(),
            lineage: Lineage::root(&run_id),
            cancel: CancelFlag::new(),
            progress: ProgressReporter::new(run_id.to_string(), Arc::new(InMemoryEventSink::new(64))),
        }
