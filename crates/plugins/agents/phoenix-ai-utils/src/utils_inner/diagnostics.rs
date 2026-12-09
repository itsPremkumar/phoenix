pub use crate::types::{AssistantMessage, AssistantMessageDiagnostic, DiagnosticErrorInfo};

#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[must_use]
pub fn create_assistant_message_diagnostic(
    diagnostic_type: &str,
    error: Option<DiagnosticErrorInfo>,
    details: Option<serde_json::Value>,
) -> AssistantMessageDiagnostic {
    AssistantMessageDiagnostic {
        type_: diagnostic_type.to_string(),
        timestamp: now_ms(),
        error,
        details: details.and_then(|value| value.as_object().cloned()),
    }
}

pub fn append_assistant_message_diagnostic(
    message: &mut AssistantMessage,
    diagnostic: AssistantMessageDiagnostic,
) {
    message
        .diagnostics
        .get_or_insert_with(Vec::new)
        .push(diagnostic);
}
