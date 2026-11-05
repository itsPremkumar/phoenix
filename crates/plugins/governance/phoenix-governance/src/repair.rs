//! Self-healing diagnosis and failure taxonomy classification.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FailureClass {
    TransientNetwork,
    ContextLengthExceeded,
    ToolPermissionDenied,
    SandboxedProcessTimeout,
    StateDrift,
    SchemaValidation,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosisReport {
    pub failure_class: FailureClass,
    pub root_cause: String,
    pub suggested_remedy: String,
    pub auto_repairable: bool,
}

pub struct RepairDiagnostician;

impl RepairDiagnostician {
    pub fn diagnose(error_text: &str) -> DiagnosisReport {
        let text = error_text.to_lowercase();
        if text.contains("timeout") || text.contains("timed out") {
            DiagnosisReport {
                failure_class: FailureClass::SandboxedProcessTimeout,
                root_cause: "Operation timed out during execution".into(),
                suggested_remedy: "Increase execution timeout or decompose task".into(),
                auto_repairable: true,
            }
        } else if text.contains("permission")
            || text.contains("denied")
            || text.contains("forbidden")
        {
            DiagnosisReport {
                failure_class: FailureClass::ToolPermissionDenied,
                root_cause: "Missing required tool or path capability".into(),
                suggested_remedy: "Request capability grant or elevated operator token".into(),
                auto_repairable: false,
            }
        } else if text.contains("context")
            || text.contains("token limit")
            || text.contains("maximum context")
        {
            DiagnosisReport {
                failure_class: FailureClass::ContextLengthExceeded,
                root_cause: "Context window budget reached".into(),
                suggested_remedy: "Compact conversation or trigger memory distillation".into(),
                auto_repairable: true,
            }
        } else {
            DiagnosisReport {
                failure_class: FailureClass::Unknown,
                root_cause: error_text.to_string(),
                suggested_remedy: "Inspect trace logs and rollback to prior checkpoint".into(),
                auto_repairable: false,
            }
        }
    }
}
