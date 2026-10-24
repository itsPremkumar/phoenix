//! SurrealDB persistence for nested group parent links and message relays.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{GroupGraphRepository, groups::GroupRow, nested::{GroupParentRow, GroupRelayRow, KIND_AUTHORITY, KIND_VISIBILITY}};
use surrealdb::types::{RecordId, SurrealValue};

use crate::SurrealEngine;

#[derive(Debug, Clone, SurrealValue)]
struct GroupRecord {
    record_id: String,
    name: String,
    parent_id: Option<String>,
    project_id: Option<String>,
    description: Option<String>,
    state: String,
    policy: String,
    owner_id: Option<String>,
    created_at: String,
    updated_at: Option<String>,
    archived_at: Option<String>,
}

impl GroupRecord {
    fn into_row(self) -> GroupRow {
        GroupRow { id: self.record_id, name: self.name, parent_id: self.parent_id, project_id: self.project_id, description: self.description, state: self.state, policy: self.policy, owner_id: self.owner_id, created_at: self.created_at, updated_at: self.updated_at, archived_at: self.archived_at }
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct ParentRecord {
    id: RecordId,
    group_id: String,
    parent_id: String,
    kind: String,
    authority_scope: Option<String>,
    created_at: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct RelayRecord {
    id: RecordId,
    record_id: String,
    message_id: String,
    from_group_id: String,
    to_group_id: String,
    forwarded_from: Option<String>,
    hops: i64,
    created_at: String,
}

#[derive(Clone)]
pub struct SurrealGroupGraphRepository {
    engine: SurrealEngine,
}

impl SurrealGroupGraphRepository {
    pub fn new(engine: SurrealEngine) -> Self { Self { engine } }

    fn storage(error: impl std::fmt::Display) -> PhoenixError { PhoenixError::Storage(error.to_string()) }
}

#[async_trait]
impl GroupGraphRepository for SurrealGroupGraphRepository {
    async fn get_group_by_name(&self, name: &str) -> Result<Option<GroupRow>> {
        let rows: Vec<GroupRecord> = self.engine.query_with(
            "SELECT * FROM phoenix_group WHERE name = $name LIMIT 1;",
            vec![("name", crate::engine::value(name.to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(GroupRecord::into_row))
    }

    async fn add_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool> {
        let group_id = group_id.trim();
        let parent_id = parent_id.trim();
        if group_id.is_empty() || parent_id.is_empty() { return Err(PhoenixError::Invalid("a parent link needs a group and a parent".into())); }
        if kind != KIND_VISIBILITY && kind != KIND_AUTHORITY { return Err(PhoenixError::Invalid(format!("a parent link must be `{KIND_VISIBILITY}` or `{KIND_AUTHORITY}`"))); }
        if group_id == parent_id { return Err(PhoenixError::Invalid("a group cannot be its own parent".into())); }
        if kind == KIND_AUTHORITY {
            let parents: Vec<ParentRecord> = self.engine.query_with(
                "SELECT * FROM phoenix_group_parent WHERE group_id = $group AND kind = 'authority' LIMIT 1;",
                vec![("group", crate::engine::value(group_id.to_owned()))],
            ).await.map_err(Self::storage)?;
            if !parents.is_empty() { return Err(PhoenixError::Invalid(format!("the group `{group_id}` already has an authority parent"))); }
        }
        let record = ParentRecord {
            id: RecordId::new("phoenix_group_parent", uuid::Uuid::now_v7().to_string()),
            group_id: group_id.to_owned(), parent_id: parent_id.to_owned(), kind: kind.to_owned(),
            authority_scope: (kind == KIND_AUTHORITY).then(|| group_id.to_owned()),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let created: Vec<ParentRecord> = self.engine.query_with(
            "INSERT IGNORE INTO phoenix_group_parent $record RETURN AFTER;",
            vec![("record", crate::engine::value(record))],
        ).await.map_err(|error| {
            let message = error.to_string();
            if message.contains("authority_scope") || message.contains("unique") { PhoenixError::Invalid(format!("the group `{group_id}` already has an authority parent")) } else { Self::storage(message) }
        })?;
        Ok(!created.is_empty())
    }

    async fn remove_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool> {
        let removed: Vec<ParentRecord> = self.engine.query_with(
            "DELETE phoenix_group_parent WHERE group_id = $group AND parent_id = $parent AND kind = $kind RETURN BEFORE;",
            vec![("group", crate::engine::value(group_id.trim().to_owned())), ("parent", crate::engine::value(parent_id.trim().to_owned())), ("kind", crate::engine::value(kind.to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(!removed.is_empty())
    }

    async fn list_group_parents(&self, group_id: &str) -> Result<Vec<GroupParentRow>> {
        let records: Vec<ParentRecord> = self.engine.query_with(
            "SELECT * FROM phoenix_group_parent WHERE group_id = $group ORDER BY kind ASC, created_at ASC, parent_id ASC;",
            vec![("group", crate::engine::value(group_id.trim().to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(records.into_iter().map(|row| GroupParentRow { group_id: row.group_id, parent_id: row.parent_id, kind: row.kind, created_at: row.created_at }).collect())
    }

    async fn authority_parent(&self, group_id: &str) -> Result<Option<String>> {
        Ok(self.list_group_parents(group_id).await?.into_iter().find(|row| row.kind == KIND_AUTHORITY).map(|row| row.parent_id))
    }

    async fn visibility_parents(&self, group_id: &str) -> Result<Vec<String>> {
        Ok(self.list_group_parents(group_id).await?.into_iter().filter(|row| row.kind == KIND_VISIBILITY).map(|row| row.parent_id).collect())
    }

    async fn list_group_relays(&self, message_id: &str) -> Result<Vec<GroupRelayRow>> {
        let records: Vec<RelayRecord> = self.engine.query_with(
            "SELECT * FROM phoenix_group_relay WHERE message_id = $message ORDER BY hops ASC;",
            vec![("message", crate::engine::value(message_id.trim().to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(records.into_iter().map(|row| GroupRelayRow { id: row.record_id, message_id: row.message_id, from_group_id: row.from_group_id, to_group_id: row.to_group_id, forwarded_from: row.forwarded_from, hops: row.hops, created_at: row.created_at }).collect())
    }

    async fn relay_group_message(&self, message_id: &str, from_group_id: &str, to_group_id: &str, max_hops: usize) -> Result<GroupRelayRow> {
        let message_id = message_id.trim();
        let from_group_id = from_group_id.trim();
        let to_group_id = to_group_id.trim();
        if message_id.is_empty() { return Err(PhoenixError::Invalid("a relay needs a message".into())); }
        if from_group_id == to_group_id { return Err(PhoenixError::Invalid("a message cannot be relayed to the group it is already in".into())); }
        let previous = self.list_group_relays(message_id).await?;
        let hops = previous.len() as i64 + 1;
        if hops > max_hops.max(1) as i64 { return Err(PhoenixError::Invalid(format!("the message has already made {} hops; the guard stops it at {}", previous.len(), max_hops.max(1)))); }
        let row = GroupRelayRow { id: uuid::Uuid::now_v7().to_string(), message_id: message_id.to_owned(), from_group_id: from_group_id.to_owned(), to_group_id: to_group_id.to_owned(), forwarded_from: previous.last().map(|relay| relay.from_group_id.clone()), hops, created_at: chrono::Utc::now().to_rfc3339() };
        let record = RelayRecord { id: RecordId::new("phoenix_group_relay", row.id.as_str()), record_id: row.id.clone(), message_id: row.message_id.clone(), from_group_id: row.from_group_id.clone(), to_group_id: row.to_group_id.clone(), forwarded_from: row.forwarded_from.clone(), hops, created_at: row.created_at.clone() };
        let _: Option<RelayRecord> = self.engine.db().create(record.id.clone()).content(record).await.map_err(Self::storage)?;
        Ok(row)
    }
}
