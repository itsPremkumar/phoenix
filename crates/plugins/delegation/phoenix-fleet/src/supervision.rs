//! Hierarchical supervisor trees and recovery restart backoff.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RestartStrategy {
    OneForOne,
    OneForAll,
    RestForOne,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupervisorNode {
    pub supervisor_id: String,
    pub strategy: RestartStrategy,
    pub max_restarts: u32,
    pub children: Vec<String>,
}
