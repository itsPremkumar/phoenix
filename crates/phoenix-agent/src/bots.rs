//! Bot-profile runtime boundaries.
//!
//! The selected `BotRepository` is provided by the storage engine. This small shared handle lets
//! the plugin host expose that one repository instance to the agent runtime without introducing
//! a second profile store or changing bot persistence semantics.

use std::sync::Arc;

#[derive(Clone)]
pub struct BotDirectory {
    repository: Arc<dyn phoenix_storage_surrealdb::BotRepository>,
}

impl BotDirectory {
    pub fn new(repository: Arc<dyn phoenix_storage_surrealdb::BotRepository>) -> Self {
        Self { repository }
    }

    pub fn repository(&self) -> Arc<dyn phoenix_storage_surrealdb::BotRepository> {
        self.repository.clone()
    }
}
