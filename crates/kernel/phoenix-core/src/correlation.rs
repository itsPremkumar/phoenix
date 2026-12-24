use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Correlation identifiers for a single request and the work it triggers.
///
/// Construct with [`Correlation::new`], which mints a fresh `request_id`.
/// The derived `Default` leaves `request_id` empty; it exists for
/// deserialization contexts and must not be used as a constructor.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[expect(
    clippy::struct_field_names,
    reason = "the shared `_id` suffix names the identifier; renaming ripples across the workspace and is tracked as a follow-up"
)]
pub struct Correlation {
    pub request_id: String,
    pub run_id: Option<String>,
    pub thread_id: Option<String>,
    pub session_id: Option<String>,
    pub tool_call_id: Option<String>,
}

impl Correlation {
    /// Create a correlation carrying a new, unique `request_id`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            request_id: format!("req_{}", Uuid::now_v7().simple()),
            run_id: None,
            thread_id: None,
            session_id: None,
            tool_call_id: None,
        }
    }

    #[must_use]
    pub fn with_run(mut self, run_id: String) -> Self {
        self.run_id = Some(run_id);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_correlation_has_a_unique_request_id() {
        let a = Correlation::new();
        let b = Correlation::new();
        assert_ne!(a.request_id.len(), 0);
        assert_ne!(a.request_id, b.request_id);
    }

    #[test]
    fn with_run_sets_run_id_and_preserves_request_id() {
        let correlation = Correlation::new();
        let request_id = correlation.request_id.clone();

        let correlation = correlation.with_run("run_123".to_string());

        assert_eq!(correlation.request_id, request_id);
        assert_eq!(correlation.run_id.as_deref(), Some("run_123"));
    }

    #[test]
    fn serde_round_trip_preserves_fields() {
        let mut correlation = Correlation::new().with_run("run_123".to_string());
        correlation.thread_id = Some("thr_123".to_string());
        correlation.session_id = Some("ses_123".to_string());
        correlation.tool_call_id = Some("call_123".to_string());

        let json = serde_json::to_string(&correlation).unwrap();
        let decoded: Correlation = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded.request_id, correlation.request_id);
        assert_eq!(decoded.run_id, correlation.run_id);
        assert_eq!(decoded.thread_id, correlation.thread_id);
        assert_eq!(decoded.session_id, correlation.session_id);
        assert_eq!(decoded.tool_call_id, correlation.tool_call_id);
    }
}
