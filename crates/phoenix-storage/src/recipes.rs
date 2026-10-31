//! Recovered backend-neutral contracts; no database implementation.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeStepState {
    pub id: String,
    pub attempts: u32,
    pub succeeded: bool,
    pub output: String,
    pub error: Option<String>,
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
    pub fn step_states(&self) -> Vec<RecipeStepState> {
        let Ok(value) = serde_json::from_str::<Value>(&self.steps) else {
            return Vec::new();
        };
        let Some(map) = value.as_object() else {
            return Vec::new();
        };
        map.iter()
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
                    .map(|error| error.to_string()),
            })
            .collect()
    }
}
