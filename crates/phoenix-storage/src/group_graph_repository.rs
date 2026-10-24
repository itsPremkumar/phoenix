//! Backend-neutral persistence for nested group parent links and relays.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

use crate::{groups::GroupRow, nested::{GroupParentRow, GroupRelayRow}};

#[async_trait]
pub trait GroupGraphRepository: Send + Sync {
    async fn get_group_by_name(&self, name: &str) -> Result<Option<GroupRow>>;
    async fn add_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool>;
    async fn remove_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool>;
    async fn list_group_parents(&self, group_id: &str) -> Result<Vec<GroupParentRow>>;
    async fn authority_parent(&self, group_id: &str) -> Result<Option<String>>;
    async fn visibility_parents(&self, group_id: &str) -> Result<Vec<String>>;
    async fn list_group_relays(&self, message_id: &str) -> Result<Vec<GroupRelayRow>>;
    async fn relay_group_message(&self, message_id: &str, from_group_id: &str, to_group_id: &str, max_hops: usize) -> Result<GroupRelayRow>;
}

#[async_trait]
impl GroupGraphRepository for crate::Store {
    async fn get_group_by_name(&self, name: &str) -> Result<Option<GroupRow>> { crate::Store::get_group_by_name(self, name).await }
    async fn add_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool> { crate::Store::add_group_parent(self, group_id, parent_id, kind).await }
    async fn remove_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool> { crate::Store::remove_group_parent(self, group_id, parent_id, kind).await }
    async fn list_group_parents(&self, group_id: &str) -> Result<Vec<GroupParentRow>> { crate::Store::list_group_parents(self, group_id).await }
    async fn authority_parent(&self, group_id: &str) -> Result<Option<String>> { crate::Store::authority_parent(self, group_id).await }
    async fn visibility_parents(&self, group_id: &str) -> Result<Vec<String>> { crate::Store::visibility_parents(self, group_id).await }
    async fn list_group_relays(&self, message_id: &str) -> Result<Vec<GroupRelayRow>> { crate::Store::list_group_relays(self, message_id).await }
    async fn relay_group_message(&self, message_id: &str, from_group_id: &str, to_group_id: &str, max_hops: usize) -> Result<GroupRelayRow> { crate::Store::relay_group_message(self, message_id, from_group_id, to_group_id, max_hops).await }
}

pub fn sqlite(store: crate::Store) -> Arc<dyn GroupGraphRepository> { Arc::new(store) }
