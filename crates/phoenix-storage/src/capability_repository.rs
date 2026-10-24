//! Backend-neutral persistence contract for capability profiles, observations and compositions.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::{CapabilityCompositionRow, CapabilityProfileRow, CapabilityRecordRow, Store};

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

#[async_trait]
impl CapabilityRepository for Store {
    async fn get_profile(&self, bot_name: &str) -> Result<Option<CapabilityProfileRow>> {
        self.get_capability_profile(bot_name).await
    }
    async fn set_profile(
        &self,
        bot_name: &str,
        capabilities: &str,
        calibration: &str,
    ) -> Result<()> {
        self.set_capability_profile(bot_name, capabilities, calibration)
            .await
    }
    async fn upsert_record(&self, record: &CapabilityRecordRow) -> Result<()> {
        self.upsert_capability_record(record).await
    }
    async fn list_records(&self, bot_name: Option<&str>) -> Result<Vec<CapabilityRecordRow>> {
        self.list_capability_records(bot_name).await
    }
    async fn insert_composition(&self, composition: &CapabilityCompositionRow) -> Result<()> {
        self.insert_capability_composition(composition).await
    }
    async fn list_compositions(&self) -> Result<Vec<CapabilityCompositionRow>> {
        self.list_capability_compositions().await
    }
    async fn get_composition(&self, name: &str) -> Result<Option<CapabilityCompositionRow>> {
        self.get_capability_composition(name).await
    }
}
