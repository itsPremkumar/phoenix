//! Capability profile calibration and composition repository contract.

use crate::{CapabilityCompositionRow, CapabilityProfileRow, CapabilityRecordRow};
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait CapabilityRepository: Send + Sync {
    async fn get_profile(&self, bot_name: &str) -> Result<Option<CapabilityProfileRow>>;
    async fn set_profile(
        &self,
        bot_name: &str,
        capabilities: &str,
        calibration: &str,
    ) -> Result<()>;
    async fn upsert_record(&self, record: &CapabilityRecordRow) -> Result<()>;
    async fn list_records(&self, bot_name: Option<&str>) -> Result<Vec<CapabilityRecordRow>>;
    async fn insert_composition(&self, composition: &CapabilityCompositionRow) -> Result<()>;
    async fn list_compositions(&self) -> Result<Vec<CapabilityCompositionRow>>;
    async fn get_composition(&self, name: &str) -> Result<Option<CapabilityCompositionRow>>;
}
