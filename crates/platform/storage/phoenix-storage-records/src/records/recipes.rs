use phoenix_core::PhoenixError;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeStepState {
    pub id: String,
    pub attempts: u32,
    pub succeeded: bool,
    pub output: String,
    pub error: Option<String>,
}

/// A persisted `steps` column that is present but cannot be decoded.
///
/// Absent state (`""`, `"null"`, or `"{}"`) is an empty list of finished
/// steps; corrupt state is never treated as "no steps finished", because a
/// resume would then repeat side effects that already ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipeStepStateError {
    Invalid {
        run_id: String,
        reason: String,
    },
}

impl std::fmt::Display for RecipeStepStateError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid { run_id, reason } => {
                write!(formatter, "recipe run `{run_id}` has unreadable step state: {reason}")
            }
        }
    }
}

impl std::error::Error for RecipeStepStateError {}

impl From<RecipeStepStateError> for PhoenixError {
    fn from(error: RecipeStepStateError) -> Self {
        match error {
            RecipeStepStateError::Invalid { run_id, reason } => Self::Storage(format!(
                "recipe run `{run_id}` has unreadable step state: {reason}"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeRunRow {
    pub id: String,
    pub recipe_name: String,
    pub thread_id: String,
    pub plan: String,
    pub steps: String,
    pub state: String,
    pub output: Option<String>,
    pub error: Option<String>,
    pub max_attempts: i64,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub ended_at: Option<String>,
}

impl RecipeRunRow {
    /// Decode persisted step state, distinguishing "no state yet" from a
    /// corrupt `steps` value. Callers that resume work must use this method so
    /// a decode failure aborts instead of silently re-running finished steps.
    pub fn try_step_states(&self) -> Result<Vec<RecipeStepState>, RecipeStepStateError> {
        let raw = self.steps.trim();
        if raw.is_empty() || raw == "null" || raw == "{}" {
            return Ok(Vec::new());
        }
        let invalid = |reason: String| RecipeStepStateError::Invalid {
            run_id: self.id.clone(),
            reason,
        };
        let value: Value = serde_json::from_str(raw).map_err(|error| invalid(error.to_string()))?;
        let map = value
            .as_object()
            .ok_or_else(|| invalid(format!("expected an object of step states, found {value}")))?;
        Ok(map
            .iter()
            .map(|(id, state)| RecipeStepState {
                id: id.clone(),
                attempts: state
                    .get("attempts")
                    .and_then(Value::as_u64)
                    .unwrap_or_default() as u32,
                succeeded: state
                    .get("succeeded")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                output: state
                    .get("output")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                error: state
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            })
            .collect())
    }

    /// Lenient view for display-only callers. Resume paths must use
    /// [`Self::try_step_states`] so corrupt state is not mistaken for progress.
    pub fn step_states(&self) -> Vec<RecipeStepState> {
        self.try_step_states().unwrap_or_default()
    }
}
