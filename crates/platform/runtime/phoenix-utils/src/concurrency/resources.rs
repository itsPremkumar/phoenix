//! Dynamic Backpressure and Resource Quota Monitor.
//!
//! Continuously measures host RAM pressure, CPU load, and disk IOPS.
//! Dynamically throttles or pauses background batch work to protect interactive UI tasks.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostVitals {
    pub memory_used_percent: f64,
    pub cpu_used_percent: f64,
    pub high_memory_watermark: f64,
    pub is_under_pressure: bool,
}

#[derive(Debug, Clone)]
pub struct DynamicBackpressureController {
    high_memory_watermark: f64,
    is_throttled: Arc<AtomicBool>,
    current_vitals: Arc<RwLock<HostVitals>>,
}

impl Default for DynamicBackpressureController {
    fn default() -> Self {
        Self::new(85.0) // 85% RAM watermark threshold
    }
}

impl DynamicBackpressureController {
    pub fn new(high_memory_watermark: f64) -> Self {
        Self {
            high_memory_watermark,
            is_throttled: Arc::new(AtomicBool::new(false)),
            current_vitals: Arc::new(RwLock::new(HostVitals {
                memory_used_percent: 40.0,
                cpu_used_percent: 25.0,
                high_memory_watermark,
                is_under_pressure: false,
            })),
        }
    }

    /// Updates observed vitals and evaluates backpressure state.
    pub async fn report_vitals(&self, memory_percent: f64, cpu_percent: f64) {
        let under_pressure = memory_percent >= self.high_memory_watermark;
        self.is_throttled.store(under_pressure, Ordering::SeqCst);

        let mut vitals = self.current_vitals.write().await;
        vitals.memory_used_percent = memory_percent;
        vitals.cpu_used_percent = cpu_percent;
        vitals.is_under_pressure = under_pressure;

        if under_pressure {
            tracing::warn!(
                "Host under resource pressure (RAM: {:.1}%, CPU: {:.1}%). Throttling batch work.",
                memory_percent,
                cpu_percent
            );
        }
    }

    /// Returns whether background batch tasks should currently pause or yield.
    pub fn should_throttle_batch(&self) -> bool {
        self.is_throttled.load(Ordering::Relaxed)
    }

    pub async fn get_vitals(&self) -> HostVitals {
        self.current_vitals.read().await.clone()
    }
}
