//! Emergency stop (e-stop) state and circuit breaker.

use chrono::{DateTime, Utc};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EstopStatus {
    pub engaged: bool,
    pub engaged_at: Option<DateTime<Utc>>,
    pub operator_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EstopController {
    status: Arc<RwLock<EstopStatus>>,
}

impl Default for EstopController {
    fn default() -> Self {
        Self::new()
    }
}

impl EstopController {
    pub fn new() -> Self {
        Self {
            status: Arc::new(RwLock::new(EstopStatus {
                engaged: false,
                engaged_at: None,
                operator_id: None,
                reason: None,
            })),
        }
    }

    pub fn is_engaged(&self) -> bool {
        self.status.read().engaged
    }

    pub fn status(&self) -> EstopStatus {
        self.status.read().clone()
    }

    pub fn engage(&self, operator_id: Option<String>, reason: Option<String>) -> EstopStatus {
        let mut w = self.status.write();
        w.engaged = true;
        w.engaged_at = Some(Utc::now());
        w.operator_id = operator_id;
        w.reason = reason;
        w.clone()
    }

    pub fn release(&self, operator_id: Option<String>) -> EstopStatus {
        let mut w = self.status.write();
        w.engaged = false;
        w.engaged_at = None;
        w.operator_id = operator_id;
        w.reason = None;
        w.clone()
    }
}
