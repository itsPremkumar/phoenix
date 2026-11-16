use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadLetter {
    pub id: String,
    pub kind: String,
    pub payload: serde_json::Value,
    pub reason: String,
    pub at: String,
    pub recovered: bool,
}
