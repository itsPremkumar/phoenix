use crate::{
    groups::{
        GroupActivityRow, GroupClaimRow, GroupEventRow, GroupGoalRow, GroupLinkRow, GroupMemberRow,
        GroupMessageRow, GroupPresenceRow, GroupRow, GroupRuleRow,
    },
    nested::{GroupParentRow, GroupRelayRow, KIND_AUTHORITY, KIND_VISIBILITY},
    GroupGraphRepository,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_contracts::contracts::group_graph_repository::GroupGraphAdminRepository;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use super::common::storage_error;
use crate::SurrealEngine;

/// Rows per keyset page when a group list drains its whole result.
const GROUP_DOC_PAGE_SIZE: usize = 500;

#[derive(Debug, Clone, SurrealValue)]
struct GroupRecord {
    id: RecordId,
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
        GroupRow {
            id: self.record_id,
            name: self.name,
            parent_id: self.parent_id,
            project_id: self.project_id,
            description: self.description,
            state: self.state,
            policy: self.policy,
            owner_id: self.owner_id,
            created_at: self.created_at,
            updated_at: self.updated_at,
            archived_at: self.archived_at,
        }
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct CountRecord {
    count: i64,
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
struct ParentWriteRecord {
    id: RecordId,
    group_id: String,
    parent_id: String,
    kind: String,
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

#[derive(Debug, Clone, SurrealValue)]
struct GroupDocument {
    id: RecordId,
    record_id: String,
    domain: String,
    group_id: Option<String>,
    key1: Option<String>,
    key2: Option<String>,
    key3: Option<String>,
    status: Option<String>,
    order_num: Option<i64>,
    created_at: String,
    payload: String,
}

/// Metadata of a `GroupDocument` row; bundled so `document` stays within the
/// argument limit.
struct DocumentMeta<'a> {
    domain: &'a str,
    id: &'a str,
    group_id: Option<&'a str>,
    key1: Option<&'a str>,
    key2: Option<&'a str>,
    key3: Option<&'a str>,
    status: Option<&'a str>,
    order_num: Option<i64>,
    created_at: &'a str,
}

impl<'a> DocumentMeta<'a> {
    fn new(domain: &'a str, id: &'a str, created_at: &'a str) -> Self {
        Self {
            domain,
            id,
            group_id: None,
            key1: None,
            key2: None,
            key3: None,
            status: None,
            order_num: None,
            created_at,
        }
    }
}

/// The per-group event sequence counter, stored as one
/// `phoenix_group_document` row (`domain = event_sequence`, `record_id` = group).
#[derive(Debug, Clone, SurrealValue)]
struct EventSequence {
    order_num: i64,
}

#[derive(Debug, Clone, SurrealValue)]
struct MessageDocument {
    id: RecordId,
    record_id: String,
    owner_id: String,
    swarm_id: Option<RecordId>,
    topic: Option<String>,
    from_bot: RecordId,
    to_bot: Option<RecordId>,
    kind: String,
    content: String,
    payload: String,
    correlation_id: Option<String>,
    group_id: Option<String>,
    reply_to: Option<String>,
    pinned: bool,
    status: String,
    read_at: Option<Datetime>,
    acked_at: Option<Datetime>,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealGroupGraphRepository {
    engine: SurrealEngine,
    /// The owner this handle acts as. Group rows are only read, updated or
    /// deleted through this scope; the installation-wide surface is the
    /// separate `GroupGraphAdminRepository` binding.
    owner_id: String,
}

impl SurrealGroupGraphRepository {
    /// Total transaction chains one group event append may run.
    ///
    /// Appends to the same group serialize on that group's sequence record, so
    /// in a burst of N appends the unluckiest writer can lose a round to each
    /// competitor. `transaction_with_retry` already replays commit conflicts up
    /// to the configured `max_conflict_attempts` (four by default); this outer
    /// bound adds fresh retry chains so the eight-way burst pinned by
    /// `concurrent_group_events_never_share_a_sequence` converges instead of
    /// surfacing a conflict. Eight chains of four attempts match the
    /// 32-attempt bound the durable storage backend uses for its global
    /// sequence under burst load.
    const EVENT_SEQUENCE_ATTEMPTS: u32 = 8;

    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn stable_id(domain: &str, key: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(domain.as_bytes());
        hash.update([0]);
        hash.update(key.as_bytes());
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    async fn group_by_id(&self, id: &str) -> Result<Option<GroupRecord>> {
        let rows: Vec<GroupRecord> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_group WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", crate::engine::value(id.to_owned())),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next())
    }

    async fn save_group(&self, row: &GroupRow) -> Result<()> {
        let record = GroupRecord {
            id: RecordId::new("phoenix_group", row.id.as_str()),
            record_id: row.id.clone(),
            name: row.name.clone(),
            parent_id: row.parent_id.clone(),
            project_id: row.project_id.clone(),
            description: row.description.clone(),
            state: row.state.clone(),
            policy: row.policy.clone(),
            owner_id: row.owner_id.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
            archived_at: row.archived_at.clone(),
        };
        let group_id = row.id.clone();
        let owner = self.owner_id.clone();
        let saved = self
            .engine
            .transaction_with_retry(move || {
                let record = record.clone();
                let group_id = group_id.clone();
                let owner = owner.clone();
                move |transaction| {
                    Box::pin(async move {
                        // The stored owner is read and the write is decided in
                        // the same transaction, so a concurrent owner change
                        // cannot slip between the check and the upsert.
                        let mut response = transaction
                            .query(
                                "SELECT VALUE owner_id FROM phoenix_group WHERE record_id = $id LIMIT 1;",
                            )
                            .bind(("id", crate::engine::value(group_id.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let existing: Vec<Option<String>> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        if existing
                            .first()
                            .is_some_and(|stored| stored.as_deref() != Some(owner.as_str()))
                        {
                            // Conflict: commit nothing and report it outside.
                            return Ok(false);
                        }
                        let _: Vec<GroupRecord> = transaction
                            .query("UPSERT $id CONTENT $record RETURN AFTER;")
                            .bind(("id", crate::engine::value(record.id.clone())))
                            .bind(("record", crate::engine::value(record)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        Ok(true)
                    })
                }
            })
            .await
            .map_err(storage_error)?;
        if !saved {
            return Err(PhoenixError::Conflict(format!(
                "group `{}` belongs to another owner",
                row.id
            )));
        }
        Ok(())
    }

    fn encode<T: serde::Serialize>(row: &T) -> Result<String> {
        serde_json::to_string(row).map_err(|error| PhoenixError::Storage(error.to_string()))
    }

    fn decode<T: serde::de::DeserializeOwned>(row: GroupDocument) -> Result<T> {
        serde_json::from_str(&row.payload).map_err(|error| PhoenixError::Storage(error.to_string()))
    }

    fn document<T: serde::Serialize>(meta: DocumentMeta<'_>, row: &T) -> Result<GroupDocument> {
        Ok(GroupDocument {
            id: RecordId::new(
                "phoenix_group_document",
                format!("{}-{}", meta.domain, meta.id),
            ),
            record_id: meta.id.to_owned(),
            domain: meta.domain.to_owned(),
            group_id: meta.group_id.map(str::to_owned),
            key1: meta.key1.map(str::to_owned),
            key2: meta.key2.map(str::to_owned),
            key3: meta.key3.map(str::to_owned),
            status: meta.status.map(str::to_owned),
            order_num: meta.order_num,
            created_at: meta.created_at.to_owned(),
            payload: Self::encode(row)?,
        })
    }

    async fn save(&self, record: GroupDocument) -> Result<()> {
        let _: Option<GroupDocument> = self
            .engine
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn find<T: serde::de::DeserializeOwned>(
        &self,
        domain: &str,
        record_id: &str,
    ) -> Result<Option<T>> {
        let rows: Vec<GroupDocument> = self.engine.query_with(
            "SELECT * FROM phoenix_group_document WHERE domain = $domain AND record_id = $record_id LIMIT 1;",
            vec![("domain", crate::engine::value(domain.to_owned())), ("record_id", crate::engine::value(record_id.to_owned()))],
        ).await.map_err(storage_error)?;
        rows.into_iter().next().map(Self::decode).transpose()
    }

    /// One bounded keyset page of group documents for a domain/filter.
    async fn docs_page(
        &self,
        domain: &str,
        filter: &str,
        extra: &[crate::engine::Param],
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<GroupDocument>, Option<String>)> {
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement =
            format!("SELECT * FROM phoenix_group_document WHERE domain = $domain AND {filter}");
        let mut bindings = vec![
            ("domain", crate::engine::value(domain.to_owned())),
            ("limit", crate::engine::value(fetch as i64)),
        ];
        bindings.extend_from_slice(extra);
        if let Some(cursor) = cursor {
            statement.push_str(" AND record_id > $cursor");
            bindings.push(("cursor", crate::engine::value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows: Vec<GroupDocument> = self
            .engine
            .query_with(&statement, bindings)
            .await
            .map_err(Self::storage)?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    /// Drain a document query and restore its historical `(created_at, record_id)`
    /// ordering before decoding.
    async fn docs_all(
        &self,
        domain: &str,
        filter: &str,
        extra: &[crate::engine::Param],
    ) -> Result<Vec<GroupDocument>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .docs_page(
                    domain,
                    filter,
                    extra,
                    cursor.as_deref(),
                    GROUP_DOC_PAGE_SIZE,
                )
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.record_id.cmp(&b.record_id))
        });
        Ok(rows)
    }

    /// One bounded keyset page of project groups ordered by `record_id`.
    async fn groups_by_project_page(
        &self,
        project_id: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<GroupRecord>, Option<String>)> {
        let limit = limit.clamp(1, 500);
        let fetch = limit.saturating_add(1);
        let mut statement = String::from("SELECT * FROM phoenix_group WHERE project_id = $project");
        let mut bindings = vec![
            ("project", crate::engine::value(project_id.to_owned())),
            ("limit", crate::engine::value(fetch as i64)),
        ];
        if let Some(cursor) = cursor {
            statement.push_str(" AND record_id > $cursor");
            bindings.push(("cursor", crate::engine::value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows: Vec<GroupRecord> = self
            .engine
            .query_with(&statement, bindings)
            .await
            .map_err(Self::storage)?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    async fn list_docs<T: serde::de::DeserializeOwned>(
        &self,
        domain: &str,
        group_id: &str,
    ) -> Result<Vec<T>> {
        let rows = self
            .docs_all(
                domain,
                "group_id = $group",
                &[("group", crate::engine::value(group_id.to_owned()))],
            )
            .await?;
        rows.into_iter().map(Self::decode).collect()
    }

    async fn list_key<T: serde::de::DeserializeOwned>(
        &self,
        domain: &str,
        key1: &str,
    ) -> Result<Vec<T>> {
        let rows = self
            .docs_all(
                domain,
                "key1 = $key",
                &[("key", crate::engine::value(key1.to_owned()))],
            )
            .await?;
        rows.into_iter().map(Self::decode).collect()
    }

    async fn delete_doc(&self, domain: &str, id: &str) -> Result<bool> {
        let rows: Vec<GroupDocument> = self.engine.query_with(
            "DELETE phoenix_group_document WHERE domain = $domain AND record_id = $record_id RETURN BEFORE;",
            vec![("domain", crate::engine::value(domain.to_owned())), ("record_id", crate::engine::value(id.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    pub async fn migrate_legacy_messages(&self) -> Result<usize> {
        let rows: Vec<GroupDocument> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_group_document WHERE domain = 'message' AND record_id NOT IN (SELECT VALUE record_id FROM agent_message);",
                vec![],
            )
            .await
            .map_err(storage_error)?;
        let mut moved = 0;
        for row in rows {
            let message: GroupMessageRow = serde_json::from_str(&row.payload).map_err(|error| {
                PhoenixError::Storage(format!(
                    "legacy group message `{}` cannot be read: {error}",
                    row.record_id
                ))
            })?;
            let owner = if message.group_id.is_empty() {
                crate::LOCAL_OWNER_SCOPE.to_owned()
            } else {
                self.message_owner(&message.group_id).await?
            };
            self.write_message(&message, &owner).await?;
            moved += 1;
        }
        Ok(moved)
    }

    fn message_key(id: &RecordId) -> String {
        super::common::record_key_from_id(id)
    }

    async fn message_owner(&self, group_id: &str) -> Result<String> {
        let rows: Vec<GroupRecord> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_group WHERE record_id = $id LIMIT 1;",
                vec![("id", crate::engine::value(group_id.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .next()
            .and_then(|group| group.owner_id)
            .unwrap_or_else(|| crate::LOCAL_OWNER_SCOPE.to_owned()))
    }

    /// Owner- and membership-checked message lookup. Returns `None` unless
    /// the row belongs to `owner_id`, its group is owned by the same owner,
    /// and (when supplied) `bot_name` is an active member of that group.
    async fn authorized_message(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<Option<MessageDocument>> {
        let rows: Vec<MessageDocument> = self
            .engine
            .query_with(
                "SELECT * FROM agent_message WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", crate::engine::value(id.to_owned())),
                    ("owner", crate::engine::value(owner_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        let Some(group_id) = row.group_id.as_deref() else {
            return Ok(None);
        };
        let Some(group) = self.group_by_id(group_id).await? else {
            return Ok(None);
        };
        if group.owner_id.as_deref() != Some(owner_id) {
            return Ok(None);
        }
        if let Some(bot) = bot_name {
            if !self.is_group_member(group_id, bot).await? {
                return Ok(None);
            }
        }
        Ok(Some(row))
    }

    async fn write_message(&self, row: &GroupMessageRow, owner: &str) -> Result<()> {
        let created_at = row
            .created_at
            .parse::<Datetime>()
            .unwrap_or_else(|_| Datetime::now());
        let read_at = row
            .read_at
            .as_deref()
            .and_then(|raw| raw.parse::<Datetime>().ok());
        let acked_at = row
            .acked_at
            .as_deref()
            .and_then(|raw| raw.parse::<Datetime>().ok());
        let rows: Vec<MessageDocument> = self
            .engine
            .query_with(
                "UPSERT $id CONTENT { record_id: $record_id, owner_id: $owner, swarm_id: NONE, topic: NONE, from_bot: $from, to_bot: $to, kind: $kind, content: $content, payload: $payload, correlation_id: $correlation, group_id: $group, reply_to: $reply_to, pinned: $pinned, status: $status, read_at: $read_at, acked_at: $acked_at, created_at: $created } RETURN AFTER;",
                vec![
                    (
                        "id",
                        crate::engine::value(RecordId::new("agent_message", row.id.as_str())),
                    ),
                    ("record_id", crate::engine::value(row.id.clone())),
                    ("owner", crate::engine::value(owner.to_owned())),
                    (
                        "from",
                        crate::engine::value(RecordId::new("bot", row.from_bot.as_str())),
                    ),
                    (
                        "to",
                        crate::engine::value(
                            row.to_bot
                                .as_deref()
                                .map(|bot| RecordId::new("bot", bot)),
                        ),
                    ),
                    ("kind", crate::engine::value(row.kind.clone())),
                    ("content", crate::engine::value(row.content.clone())),
                    ("payload", crate::engine::value(row.payload.clone())),
                    (
                        "correlation",
                        crate::engine::value(row.correlation_id.clone()),
                    ),
                    ("group", crate::engine::value(row.group_id.clone())),
                    ("reply_to", crate::engine::value(row.reply_to.clone())),
                    ("pinned", crate::engine::value(row.pinned)),
                    ("status", crate::engine::value(row.status.clone())),
                    ("read_at", crate::engine::value(read_at)),
                    ("acked_at", crate::engine::value(acked_at)),
                    ("created", crate::engine::value(created_at)),
                ],
            )
            .await
            .map_err(storage_error)?;
        if rows.is_empty() {
            return Err(PhoenixError::Storage(
                "message write returned no row".into(),
            ));
        }
        Ok(())
    }

    fn message_row(record: MessageDocument) -> GroupMessageRow {
        GroupMessageRow {
            id: record.record_id,
            group_id: record.group_id.unwrap_or_default(),
            from_bot: Self::message_key(&record.from_bot),
            to_bot: record.to_bot.as_ref().map(Self::message_key),
            kind: record.kind,
            content: record.content,
            payload: record.payload,
            correlation_id: record.correlation_id,
            reply_to: record.reply_to,
            status: record.status,
            pinned: record.pinned,
            read_at: record.read_at.map(|value| value.to_string()),
            acked_at: record.acked_at.map(|value| value.to_string()),
            created_at: record.created_at.to_string(),
        }
    }
}

/// Installation-wide group/message bodies. They are deliberately kept as
/// inherent methods so the only public route to them is the capability-gated
/// `GroupGraphAdminRepository`; the owner-scoped `GroupGraphRepository` bound
/// into normal plugin stores cannot reach them.
impl SurrealGroupGraphRepository {
    /// Installation-level lookup only. Never use this on a request path with a
    /// principal: it matches a name across every owner. Use
    /// `get_group_by_name_for_owner` for tenant-scoped callers.
    async fn get_group_by_name_unscoped(&self, name: &str) -> Result<Option<GroupRow>> {
        let rows: Vec<GroupRecord> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_group WHERE name = $name LIMIT 1;",
                vec![("name", crate::engine::value(name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(GroupRecord::into_row))
    }

    async fn list_groups_unscoped(
        &self,
        parent_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<GroupRow>> {
        let limit = limit.min(10_000) as i64;
        let rows: Vec<GroupRecord> = match parent_id {
            Some(parent) => self.engine.query_with(
                "SELECT * FROM phoenix_group WHERE parent_id = $parent ORDER BY created_at ASC LIMIT $limit;",
                vec![("parent", crate::engine::value(parent.to_owned())), ("limit", crate::engine::value(limit))],
            ).await.map_err(storage_error)?,
            None => self.engine.query_with(
                "SELECT * FROM phoenix_group WHERE parent_id IS NONE ORDER BY created_at ASC LIMIT $limit;",
                vec![("limit", crate::engine::value(limit))],
            ).await.map_err(storage_error)?,
        };
        Ok(rows.into_iter().map(GroupRecord::into_row).collect())
    }

    async fn get_group_message_unscoped(&self, id: &str) -> Result<Option<GroupMessageRow>> {
        let rows: Vec<MessageDocument> = self
            .engine
            .query_with(
                "SELECT * FROM agent_message WHERE record_id = $id LIMIT 1;",
                vec![("id", crate::engine::value(id.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Self::message_row))
    }

    async fn update_group_message_content_unscoped(&self, id: &str, content: &str) -> Result<bool> {
        let rows: Vec<MessageDocument> = self
            .engine
            .query_with(
                "UPDATE agent_message SET content = $content WHERE record_id = $id RETURN AFTER;",
                vec![
                    ("id", crate::engine::value(id.to_owned())),
                    ("content", crate::engine::value(content.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn update_group_message_unscoped(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> Result<bool> {
        let Some(mut row) = self.get_group_message_unscoped(id).await? else {
            return Ok(false);
        };
        if let Some(status) = status {
            row.status = status.to_owned();
        }
        if let Some(pinned) = pinned {
            row.pinned = pinned;
        }
        if let Some(Some(read_at)) = read_at {
            row.read_at = Some(read_at);
        }
        let owner = self.message_owner(&row.group_id).await?;
        self.write_message(&row, &owner).await?;
        Ok(true)
    }

    async fn delete_group_message_unscoped(&self, id: &str) -> Result<bool> {
        let rows: Vec<MessageDocument> = self
            .engine
            .query_with(
                "DELETE agent_message WHERE record_id = $id RETURN BEFORE;",
                vec![("id", crate::engine::value(id.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        if rows.is_empty() {
            return Ok(false);
        }
        for domain in ["reaction", "read"] {
            let rows: Vec<GroupDocument> = self.engine.query_with(
                "DELETE phoenix_group_document WHERE domain = $domain AND key1 = $message RETURN BEFORE;",
                vec![("domain", crate::engine::value(domain.to_owned())), ("message", crate::engine::value(id.to_owned()))],
            ).await.map_err(storage_error)?;
            let _ = rows;
        }
        let _: Vec<RelayRecord> = self
            .engine
            .query_with(
                "DELETE phoenix_group_relay WHERE message_id = $message RETURN BEFORE;",
                vec![("message", crate::engine::value(id.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(true)
    }
}

#[async_trait]
impl GroupGraphRepository for SurrealGroupGraphRepository {
    /// Owner-scoped name lookup. Request handlers must use this variant; the
    /// unscoped `get_group_by_name` is an installation-level footgun because
    /// group names are not globally unique across owners (S-08).
    async fn get_group_by_name_for_owner(
        &self,
        name: &str,
        owner_id: &str,
    ) -> Result<Option<GroupRow>> {
        let rows: Vec<GroupRecord> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_group WHERE name = $name AND owner_id = $owner LIMIT 1;",
                vec![
                    ("name", crate::engine::value(name.to_owned())),
                    ("owner", crate::engine::value(owner_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(GroupRecord::into_row))
    }

    async fn list_groups_for_owner(&self, owner_id: &str, limit: usize) -> Result<Vec<GroupRow>> {
        let limit = limit.min(10_000) as i64;
        let rows: Vec<GroupRecord> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_group WHERE owner_id = $owner ORDER BY created_at ASC LIMIT $limit;",
                vec![
                    ("owner", crate::engine::value(owner_id.to_owned())),
                    ("limit", crate::engine::value(limit)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(GroupRecord::into_row).collect())
    }

    async fn insert_group(&self, group: &GroupRow) -> Result<()> {
        let record = GroupRecord {
            id: RecordId::new("phoenix_group", group.id.as_str()),
            record_id: group.id.clone(),
            name: group.name.clone(),
            parent_id: group.parent_id.clone(),
            project_id: group.project_id.clone(),
            description: group.description.clone(),
            state: group.state.clone(),
            policy: group.policy.clone(),
            owner_id: group.owner_id.clone(),
            created_at: group.created_at.clone(),
            updated_at: group.updated_at.clone(),
            archived_at: group.archived_at.clone(),
        };
        let _: Option<GroupRecord> = self
            .engine
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_groups_by_project(&self, project_id: &str) -> Result<Vec<GroupRow>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .groups_by_project_page(project_id, cursor.as_deref(), GROUP_DOC_PAGE_SIZE)
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.record_id.cmp(&b.record_id))
        });
        Ok(rows.into_iter().map(GroupRecord::into_row).collect())
    }

    async fn update_group(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        policy: Option<&str>,
        state: Option<&str>,
    ) -> Result<bool> {
        let Some(mut row) = self.group_by_id(id).await? else {
            return Ok(false);
        };
        if let Some(name) = name {
            row.name = name.to_owned();
        }
        if let Some(description) = description {
            row.description = Some(description.to_owned());
        }
        if let Some(policy) = policy {
            row.policy = policy.to_owned();
        }
        if let Some(state) = state {
            row.state = state.to_owned();
        }
        row.updated_at = Some(chrono::Utc::now().to_rfc3339());
        self.save_group(&row.into_row()).await?;
        Ok(true)
    }

    async fn set_group_project(&self, id: &str, project_id: Option<&str>) -> Result<bool> {
        let Some(mut row) = self.group_by_id(id).await? else {
            return Ok(false);
        };
        row.project_id = project_id.map(str::to_owned);
        row.updated_at = Some(chrono::Utc::now().to_rfc3339());
        self.save_group(&row.into_row()).await?;
        Ok(true)
    }

    async fn move_group(&self, id: &str, parent_id: Option<&str>) -> Result<bool> {
        if let Some(parent) = parent_id {
            if parent == id || self.is_descendant(parent, id).await? {
                return Err(PhoenixError::Invalid(
                    "a group cannot be moved under itself or one of its descendants".into(),
                ));
            }
        }
        let Some(mut row) = self.group_by_id(id).await? else {
            return Ok(false);
        };
        row.parent_id = parent_id.map(str::to_owned);
        row.updated_at = Some(chrono::Utc::now().to_rfc3339());
        self.save_group(&row.into_row()).await?;
        Ok(true)
    }

    async fn delete_group(&self, id: &str) -> Result<bool> {
        let id = id.to_owned();
        let owner = self.owner_id.clone();
        self.engine
            .transaction_with_retry(move || {
                let id = id.clone();
                let owner = owner.clone();
                move |transaction| {
                    Box::pin(async move {
                        // The group row and every dependent row are removed in
                        // one transaction: a failed dependent delete no longer
                        // leaves an orphaned half-deleted group. The owner
                        // filter makes another owner's group undeletable here.
                        let mut response = transaction
                            .query(
                                "DELETE phoenix_group WHERE record_id = $id AND owner_id = $owner RETURN BEFORE;",
                            )
                            .bind(("id", crate::engine::value(id.clone())))
                            .bind(("owner", crate::engine::value(owner)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let rows: Vec<GroupRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        if rows.is_empty() {
                            return Ok(false);
                        }
                        transaction
                            .query(
                                "DELETE phoenix_group_document WHERE group_id = $id; \
                                 DELETE phoenix_group_parent WHERE group_id = $id OR parent_id = $id; \
                                 DELETE phoenix_group_relay WHERE from_group_id = $id OR to_group_id = $id; \
                                 DELETE agent_message WHERE group_id = $id;",
                            )
                            .bind(("id", crate::engine::value(id)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        Ok(true)
                    })
                }
            })
            .await
            .map_err(storage_error)
    }

    async fn is_descendant(&self, candidate: &str, ancestor: &str) -> Result<bool> {
        let mut current = Some(candidate.to_owned());
        for _ in 0..64 {
            let Some(id) = current else { return Ok(false) };
            let Some(row) = self.group_by_id(&id).await? else {
                return Ok(false);
            };
            current = row.parent_id;
            if current.as_deref() == Some(ancestor) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn group_ancestors(&self, id: &str) -> Result<Vec<GroupRow>> {
        let mut output = Vec::new();
        let mut current = self.group_by_id(id).await?;
        for _ in 0..64 {
            let Some(row) = current else { break };
            current = match row.parent_id.as_deref() {
                Some(parent) => self.group_by_id(parent).await?,
                None => None,
            };
            if let Some(parent) = current.clone() {
                output.push(parent.into_row());
            }
        }
        output.reverse();
        Ok(output)
    }

    async fn group_descendants(&self, id: &str) -> Result<Vec<GroupRow>> {
        let mut output = Vec::new();
        let mut frontier = vec![id.to_owned()];
        for _ in 0..64 {
            let Some(parent) = frontier.pop() else { break };
            let children = self.list_groups_unscoped(Some(&parent), 1000).await?;
            frontier.extend(children.iter().map(|row| row.id.clone()));
            output.extend(children);
        }
        Ok(output)
    }

    async fn add_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
        role: Option<&str>,
    ) -> Result<()> {
        let natural = format!("{group_id}\u{1f}{bot_name}");
        let id = Self::stable_id("member", &natural);
        let old: Option<GroupMemberRow> = self.find("member", &id).await?;
        let row = GroupMemberRow {
            group_id: group_id.to_owned(),
            bot_name: bot_name.to_owned(),
            role: role.map(str::to_owned),
            state: "active".into(),
            joined_at: old
                .map(|row| row.joined_at)
                .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
        };
        let record = Self::document(
            DocumentMeta {
                group_id: Some(group_id),
                key1: Some(bot_name),
                status: Some("active"),
                ..DocumentMeta::new("member", &id, &row.joined_at)
            },
            &row,
        )?;
        self.save(record).await
    }

    async fn remove_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        self.delete_doc(
            "member",
            &Self::stable_id("member", &format!("{group_id}\u{1f}{bot_name}")),
        )
        .await
    }

    async fn exclude_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        let id = Self::stable_id("member", &format!("{group_id}\u{1f}{bot_name}"));
        let Some(mut row): Option<GroupMemberRow> = self.find("member", &id).await? else {
            return Ok(false);
        };
        row.state = "excluded".into();
        let record = Self::document(
            DocumentMeta {
                group_id: Some(group_id),
                key1: Some(bot_name),
                status: Some("excluded"),
                ..DocumentMeta::new("member", &id, &row.joined_at)
            },
            &row,
        )?;
        self.save(record).await?;
        Ok(true)
    }

    async fn list_group_members(&self, group_id: &str) -> Result<Vec<GroupMemberRow>> {
        let mut rows: Vec<GroupMemberRow> = self.list_docs("member", group_id).await?;
        rows.sort_by(|a, b| a.bot_name.cmp(&b.bot_name));
        Ok(rows)
    }

    async fn is_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        Ok(self
            .list_group_members(group_id)
            .await?
            .iter()
            .any(|row| row.bot_name == bot_name && row.state == "active"))
    }

    async fn insert_group_message(&self, row: &GroupMessageRow) -> Result<()> {
        let owner = self.message_owner(&row.group_id).await?;
        self.write_message(row, &owner).await
    }

    async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> Result<Vec<GroupMessageRow>> {
        let owner = self.message_owner(group_id).await?;
        let limit = if limit == usize::MAX {
            1_000_000
        } else {
            limit
        };
        // Newest page, returned oldest-first. A bounded read is the tail of the
        // transcript: its last row is the newest message, so a read cursor or
        // "read up to here" marker derived from it points at the latest
        // message instead of message #N of an old page.
        let rows: Vec<MessageDocument> = self
            .engine
            .query_with(
                "SELECT * FROM (SELECT * FROM agent_message WHERE owner_id = $owner AND group_id = $group ORDER BY created_at DESC, record_id DESC LIMIT $limit) ORDER BY created_at ASC, record_id ASC;",
                vec![
                    ("owner", crate::engine::value(owner)),
                    ("group", crate::engine::value(group_id.to_owned())),
                    ("limit", crate::engine::value(limit as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::message_row).collect())
    }

    async fn count_group_messages(&self, group_id: &str) -> Result<usize> {
        let owner = self.message_owner(group_id).await?;
        let rows: Vec<CountRecord> = self
            .engine
            .query_with(
                "SELECT count() AS count FROM agent_message WHERE owner_id = $owner AND group_id = $group GROUP ALL;",
                vec![
                    ("owner", crate::engine::value(owner)),
                    ("group", crate::engine::value(group_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows
            .first()
            .map(|row| usize::try_from(row.count).unwrap_or_default())
            .unwrap_or_default())
    }

    async fn get_group_message_for_owner(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<Option<GroupMessageRow>> {
        Ok(self
            .authorized_message(id, owner_id, bot_name)
            .await?
            .map(Self::message_row))
    }

    async fn update_group_message_content_for_owner(
        &self,
        id: &str,
        content: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool> {
        if self
            .authorized_message(id, owner_id, bot_name)
            .await?
            .is_none()
        {
            return Ok(false);
        }
        let rows: Vec<MessageDocument> = self
            .engine
            .query_with(
                "UPDATE agent_message SET content = $content WHERE record_id = $id AND owner_id = $owner RETURN AFTER;",
                vec![
                    ("id", crate::engine::value(id.to_owned())),
                    ("content", crate::engine::value(content.to_owned())),
                    ("owner", crate::engine::value(owner_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn update_group_message_for_owner(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool> {
        let Some(record) = self.authorized_message(id, owner_id, bot_name).await? else {
            return Ok(false);
        };
        let mut row = Self::message_row(record);
        if let Some(status) = status {
            row.status = status.to_owned();
        }
        if let Some(pinned) = pinned {
            row.pinned = pinned;
        }
        if let Some(Some(read_at)) = read_at {
            row.read_at = Some(read_at);
        }
        self.write_message(&row, owner_id).await?;
        Ok(true)
    }

    async fn delete_group_message_for_owner(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool> {
        if self
            .authorized_message(id, owner_id, bot_name)
            .await?
            .is_none()
        {
            return Ok(false);
        }
        let rows: Vec<MessageDocument> = self
            .engine
            .query_with(
                "DELETE agent_message WHERE record_id = $id AND owner_id = $owner RETURN BEFORE;",
                vec![
                    ("id", crate::engine::value(id.to_owned())),
                    ("owner", crate::engine::value(owner_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        if rows.is_empty() {
            return Ok(false);
        }
        for domain in ["reaction", "read"] {
            let _: Vec<GroupDocument> = self.engine.query_with(
                "DELETE phoenix_group_document WHERE domain = $domain AND key1 = $message RETURN BEFORE;",
                vec![("domain", crate::engine::value(domain.to_owned())), ("message", crate::engine::value(id.to_owned()))],
            ).await.map_err(storage_error)?;
        }
        let _: Vec<RelayRecord> = self
            .engine
            .query_with(
                "DELETE phoenix_group_relay WHERE message_id = $message RETURN BEFORE;",
                vec![("message", crate::engine::value(id.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(true)
    }

    async fn count_group_unread(&self, group_id: &str, bot_name: &str) -> Result<usize> {
        Ok(self
            .list_group_messages(group_id, usize::MAX)
            .await?
            .iter()
            .filter(|row| row.to_bot.as_deref() == Some(bot_name) && row.status == "unread")
            .count())
    }

    async fn react_to_group_message(
        &self,
        message_id: &str,
        bot_name: &str,
        reaction: &str,
    ) -> Result<()> {
        let id = Self::stable_id(
            "reaction",
            &format!("{message_id}\u{1f}{bot_name}\u{1f}{reaction}"),
        );
        if self
            .find::<serde_json::Value>("reaction", &id)
            .await?
            .is_some()
        {
            return Ok(());
        }
        let now = chrono::Utc::now().to_rfc3339();
        let payload = serde_json::json!({"bot_name": bot_name, "reaction": reaction});
        let record = Self::document(
            DocumentMeta {
                key1: Some(message_id),
                key2: Some(bot_name),
                key3: Some(reaction),
                ..DocumentMeta::new("reaction", &id, &now)
            },
            &payload,
        )?;
        self.save(record).await
    }

    async fn group_message_reactions(&self, message_id: &str) -> Result<Vec<(String, String)>> {
        let rows = self
            .docs_all(
                "reaction",
                "key1 = $message",
                &[("message", crate::engine::value(message_id.to_owned()))],
            )
            .await?;
        rows.into_iter()
            .map(|row| {
                let data: serde_json::Value = serde_json::from_str(&row.payload)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok((
                    data["bot_name"].as_str().unwrap_or_default().to_owned(),
                    data["reaction"].as_str().unwrap_or_default().to_owned(),
                ))
            })
            .collect()
    }

    async fn mark_group_message_read(&self, message_id: &str, bot_name: &str) -> Result<()> {
        let id = Self::stable_id("read", &format!("{message_id}\u{1f}{bot_name}"));
        if self.find::<serde_json::Value>("read", &id).await?.is_some() {
            return Ok(());
        }
        let now = chrono::Utc::now().to_rfc3339();
        let payload = serde_json::json!({"bot_name": bot_name});
        let record = Self::document(
            DocumentMeta {
                key1: Some(message_id),
                key2: Some(bot_name),
                ..DocumentMeta::new("read", &id, &now)
            },
            &payload,
        )?;
        self.save(record).await
    }

    async fn group_message_readers(&self, message_id: &str) -> Result<Vec<String>> {
        let rows = self
            .docs_all(
                "read",
                "key1 = $message",
                &[("message", crate::engine::value(message_id.to_owned()))],
            )
            .await?;
        rows.into_iter()
            .map(|row| {
                let data: serde_json::Value = serde_json::from_str(&row.payload)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(data["bot_name"].as_str().unwrap_or_default().to_owned())
            })
            .collect()
    }

    async fn set_group_presence(
        &self,
        group_id: &str,
        bot_name: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<()> {
        let id = Self::stable_id("presence", &format!("{group_id}\u{1f}{bot_name}"));
        let now = chrono::Utc::now().to_rfc3339();
        let row = GroupPresenceRow {
            group_id: group_id.to_owned(),
            bot_name: bot_name.to_owned(),
            status: status.to_owned(),
            note: note.map(str::to_owned),
            last_seen_at: now.clone(),
        };
        let record = Self::document(
            DocumentMeta {
                group_id: Some(group_id),
                key1: Some(bot_name),
                status: Some(status),
                ..DocumentMeta::new("presence", &id, &now)
            },
            &row,
        )?;
        self.save(record).await
    }

    async fn list_group_presence(&self, group_id: &str) -> Result<Vec<GroupPresenceRow>> {
        let mut rows: Vec<GroupPresenceRow> = self.list_docs("presence", group_id).await?;
        rows.sort_by(|a, b| a.bot_name.cmp(&b.bot_name));
        Ok(rows)
    }

    async fn insert_group_activity(&self, row: &GroupActivityRow) -> Result<()> {
        let record = Self::document(
            DocumentMeta {
                group_id: Some(&row.group_id),
                key1: Some(&row.bot_name),
                key2: Some(&row.kind),
                ..DocumentMeta::new("activity", &row.id, &row.created_at)
            },
            row,
        )?;
        self.save(record).await
    }

    async fn list_group_activity(
        &self,
        group_id: &str,
        bot_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<GroupActivityRow>> {
        let mut rows: Vec<GroupActivityRow> = self.list_docs("activity", group_id).await?;
        if let Some(bot) = bot_name {
            rows.retain(|row| row.bot_name == bot);
        }
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn claim_group_resource(
        &self,
        id: &str,
        group_id: &str,
        bot_name: &str,
        resource: &str,
        detail: Option<&str>,
    ) -> Result<()> {
        let key = format!("{group_id}\u{1f}{resource}");
        let natural = Self::stable_id("claim", &key);
        let existing: Option<GroupClaimRow> = self.find("claim", &natural).await?;
        let now = chrono::Utc::now().to_rfc3339();
        let row = GroupClaimRow {
            id: existing
                .as_ref()
                .map(|r| r.id.clone())
                .unwrap_or_else(|| id.to_owned()),
            group_id: group_id.to_owned(),
            bot_name: bot_name.to_owned(),
            resource: resource.to_owned(),
            detail: detail.map(str::to_owned),
            state: "held".into(),
            claimed_at: existing.map(|r| r.claimed_at).unwrap_or(now.clone()),
            released_at: None,
        };
        let record = Self::document(
            DocumentMeta {
                group_id: Some(group_id),
                key1: Some(resource),
                key2: Some(bot_name),
                status: Some("held"),
                ..DocumentMeta::new("claim", &natural, &row.claimed_at)
            },
            &row,
        )?;
        self.save(record).await
    }

    async fn release_group_claim(&self, group_id: &str, resource: &str) -> Result<bool> {
        let id = Self::stable_id("claim", &format!("{group_id}\u{1f}{resource}"));
        let Some(mut row): Option<GroupClaimRow> = self.find("claim", &id).await? else {
            return Ok(false);
        };
        if row.state != "held" {
            return Ok(false);
        }
        row.state = "released".into();
        row.released_at = Some(chrono::Utc::now().to_rfc3339());
        let record = Self::document(
            DocumentMeta {
                group_id: Some(group_id),
                key1: Some(resource),
                key2: Some(&row.bot_name),
                status: Some("released"),
                ..DocumentMeta::new("claim", &id, &row.claimed_at)
            },
            &row,
        )?;
        self.save(record).await?;
        Ok(true)
    }

    async fn list_group_claims(&self, group_id: &str) -> Result<Vec<GroupClaimRow>> {
        self.list_docs("claim", group_id).await
    }

    async fn insert_group_rule(&self, row: &GroupRuleRow) -> Result<()> {
        let record = Self::document(
            DocumentMeta {
                group_id: Some(&row.group_id),
                key1: Some(&row.kind),
                key2: Some(&row.pattern),
                status: Some(if row.enabled { "enabled" } else { "disabled" }),
                ..DocumentMeta::new("rule", &row.id, &row.created_at)
            },
            row,
        )?;
        self.save(record).await
    }

    async fn list_group_rules(&self, group_id: &str) -> Result<Vec<GroupRuleRow>> {
        self.list_docs("rule", group_id).await
    }
    async fn delete_group_rule(&self, id: &str) -> Result<bool> {
        self.delete_doc("rule", id).await
    }

    async fn insert_group_link(&self, row: &GroupLinkRow) -> Result<()> {
        let natural = Self::stable_id(
            "link",
            &format!("{}\u{1f}{}", row.group_id, row.target_group_id),
        );
        let existing: Option<GroupLinkRow> = self.find("link", &natural).await?;
        let mut row = row.clone();
        if let Some(old) = existing {
            row.id = old.id;
            row.position = old.position;
            row.created_at = old.created_at;
        }
        let record = Self::document(
            DocumentMeta {
                group_id: Some(&row.group_id),
                key1: Some(&row.target_group_id),
                key2: Some(&row.kind),
                order_num: Some(row.position),
                ..DocumentMeta::new("link", &natural, &row.created_at)
            },
            &row,
        )?;
        self.save(record).await
    }

    async fn list_group_links(&self, group_id: &str) -> Result<Vec<GroupLinkRow>> {
        let mut rows: Vec<GroupLinkRow> = self.list_docs("link", group_id).await?;
        rows.sort_by_key(|row| row.position);
        Ok(rows)
    }

    async fn reorder_group_links(
        &self,
        group_id: &str,
        ordered_ids: &[String],
    ) -> Result<Vec<GroupLinkRow>> {
        let existing = self.list_group_links(group_id).await?;
        let existing_ids = existing
            .iter()
            .map(|row| row.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        let requested_ids = ordered_ids
            .iter()
            .map(String::as_str)
            .collect::<std::collections::HashSet<_>>();
        if existing.len() != ordered_ids.len()
            || requested_ids.len() != ordered_ids.len()
            || requested_ids != existing_ids
        {
            return Err(PhoenixError::Invalid(
                "link_ids must contain every current group link exactly once".into(),
            ));
        }
        let updates = ordered_ids
            .iter()
            .enumerate()
            .map(|(position, id)| {
                let mut row = existing
                    .iter()
                    .find(|row| &row.id == id)
                    .ok_or_else(|| {
                        PhoenixError::Invalid("group link changed during reorder".into())
                    })?
                    .clone();
                row.position = position as i64;
                // The stored document is keyed by its natural id, not the
                // caller-visible link id (`insert_group_link` computes the
                // same value), so the UPDATE must address that key.
                let natural = Self::stable_id(
                    "link",
                    &format!("{}\u{1f}{}", row.group_id, row.target_group_id),
                );
                Ok((natural, row.position, Self::encode(&row)?))
            })
            .collect::<Result<Vec<_>>>()?;
        let group_id = group_id.to_owned();
        let stored_group_id = group_id.clone();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    for (record_id, position, payload) in updates {
                        let response = transaction
                            .query(
                                "UPDATE phoenix_group_document SET order_num = $position, payload = $payload WHERE domain = 'link' AND group_id = $group_id AND record_id = $record_id;",
                            )
                            .bind(("position", position))
                            .bind(("payload", payload))
                            .bind(("group_id", stored_group_id.clone()))
                            .bind(("record_id", record_id))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        response
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    }
                    Ok(())
                })
            })
            .await
            .map_err(storage_error)?;
        self.list_group_links(&group_id).await
    }

    async fn delete_group_link(&self, id: &str) -> Result<bool> {
        self.delete_doc("link", id).await
    }

    async fn insert_group_goal(&self, row: &GroupGoalRow) -> Result<()> {
        let record = Self::document(
            DocumentMeta {
                group_id: Some(&row.group_id),
                key1: Some(&row.title),
                key2: row.owner_bot.as_deref(),
                status: Some(&row.state),
                ..DocumentMeta::new("goal", &row.id, &row.created_at)
            },
            row,
        )?;
        self.save(record).await
    }

    async fn list_group_goals(&self, group_id: &str) -> Result<Vec<GroupGoalRow>> {
        self.list_docs("goal", group_id).await
    }

    async fn update_group_goal_state(&self, id: &str, state: &str) -> Result<bool> {
        let Some(mut row): Option<GroupGoalRow> = self.find("goal", id).await? else {
            return Ok(false);
        };
        row.state = state.to_owned();
        row.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let record = Self::document(
            DocumentMeta {
                group_id: Some(&row.group_id),
                key1: Some(&row.title),
                key2: row.owner_bot.as_deref(),
                status: Some(state),
                ..DocumentMeta::new("goal", id, &row.created_at)
            },
            &row,
        )?;
        self.save(record).await?;
        Ok(true)
    }

    async fn append_group_event(&self, event: &GroupEventRow) -> Result<i64> {
        let group_id = event.group_id.clone();
        let event = event.clone();
        // The sequence lives in a per-group counter document, not in the event
        // rows themselves: the previous read-max-then-write let concurrent
        // appends read the same maximum and persist the same `order_num`.
        // Every append now increments the same counter inside the same
        // transaction that stores the event, so two appends cannot both win:
        // SurrealDB aborts the conflicting transaction and
        // `transaction_with_retry` replays it against the committed value.
        let counter = RecordId::new(
            "phoenix_group_document",
            format!("event_sequence-{group_id}"),
        );
        let mut attempt = 1;
        loop {
            let group_id = group_id.clone();
            let counter = counter.clone();
            let event = event.clone();
            let outcome = self
                .engine
                .transaction_with_retry(move || {
                    let group_id = group_id.clone();
                    let counter = counter.clone();
                    let event = event.clone();
                    move |transaction| {
                        let group_id = group_id.clone();
                        let counter = counter.clone();
                        let event = event.clone();
                        Box::pin(async move {
                            // `order_num` is read and written by the same
                            // statement, so the increment is atomic. The first
                            // allocation continues after the highest legacy event
                            // instead of colliding with rows written before the
                            // counter existed.
                            let mut response = transaction
                                .query(
                                    "UPSERT $counter SET domain = 'event_sequence', record_id = $group, group_id = $group, \
                                     order_num = (IF order_num = NONE THEN (SELECT VALUE order_num FROM phoenix_group_document \
                                     WHERE domain = 'event' AND group_id = $group ORDER BY order_num DESC LIMIT 1)[0] ?? 0 \
                                     ELSE order_num END) + 1, \
                                     created_at = created_at ?? <string>time::now(), payload = payload ?? '{}' RETURN AFTER;",
                                )
                                .bind(("counter", crate::engine::value(counter)))
                                .bind(("group", crate::engine::value(group_id)))
                                .await
                                .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                                .check()
                                .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                            let counters: Vec<EventSequence> = response
                                .take(0)
                                .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                            let Some(counter) = counters.first() else {
                                return Err(crate::SurrealError::Record(
                                    "the group event sequence was not allocated".into(),
                                ));
                            };
                            let seq = counter.order_num;
                            let mut stored = event;
                            stored.seq = seq;
                            let record = Self::document(
                                DocumentMeta {
                                    group_id: Some(&stored.group_id),
                                    key1: Some(&stored.kind),
                                    key2: stored.actor.as_deref(),
                                    order_num: Some(seq),
                                    ..DocumentMeta::new("event", &stored.id, &stored.created_at)
                                },
                                &stored,
                            )
                            .map_err(|error| crate::SurrealError::Record(error.to_string()))?;
                            let mut response = transaction
                                .query("UPSERT $id CONTENT $record RETURN AFTER;")
                                .bind(("id", crate::engine::value(record.id.clone())))
                                .bind(("record", crate::engine::value(record)))
                                .await
                                .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                                .check()
                                .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                            let created: Vec<GroupDocument> = response
                                .take(0)
                                .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                            if created.is_empty() {
                                return Err(crate::SurrealError::Record(
                                    "the group event write returned no row".into(),
                                ));
                            }
                            Ok(seq)
                        })
                    }
                })
                .await;
            match outcome {
                Ok(seq) => return Ok(seq),
                Err(error) if error.is_conflict() && attempt < Self::EVENT_SEQUENCE_ATTEMPTS => {
                    attempt += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(u64::from(attempt) * 5))
                        .await;
                }
                Err(error) => return Err(storage_error(error)),
            }
        }
    }

    async fn list_group_events(&self, group_id: &str, limit: usize) -> Result<Vec<GroupEventRow>> {
        let mut rows: Vec<GroupEventRow> = self.list_docs("event", group_id).await?;
        rows.sort_by_key(|row| row.seq);
        rows.truncate(limit);
        Ok(rows)
    }

    async fn add_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool> {
        let group_id = group_id.trim();
        let parent_id = parent_id.trim();
        if group_id.is_empty() || parent_id.is_empty() {
            return Err(PhoenixError::Invalid(
                "a parent link needs a group and a parent".into(),
            ));
        }
        if kind != KIND_VISIBILITY && kind != KIND_AUTHORITY {
            return Err(PhoenixError::Invalid(format!(
                "a parent link must be `{KIND_VISIBILITY}` or `{KIND_AUTHORITY}`"
            )));
        }
        if group_id == parent_id {
            return Err(PhoenixError::Invalid(
                "a group cannot be its own parent".into(),
            ));
        }
        let groups: Vec<GroupRecord> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_group WHERE record_id IN $ids;",
                vec![(
                    "ids",
                    crate::engine::value(vec![group_id.to_owned(), parent_id.to_owned()]),
                )],
            )
            .await
            .map_err(storage_error)?;
        if groups.len() != 2 {
            return Err(PhoenixError::Storage(
                "FOREIGN KEY constraint failed".into(),
            ));
        }
        if kind == KIND_AUTHORITY {
            let parents: Vec<ParentRecord> = self.engine.query_with(
                "SELECT * FROM phoenix_group_parent WHERE group_id = $group AND kind = 'authority' LIMIT 1;",
                vec![("group", crate::engine::value(group_id.to_owned()))],
            ).await.map_err(storage_error)?;
            if !parents.is_empty() {
                return Err(PhoenixError::Invalid(format!(
                    "the group `{group_id}` already has an authority parent"
                )));
            }
        }
        let record = ParentWriteRecord {
            id: RecordId::new("phoenix_group_parent", uuid::Uuid::now_v7().to_string()),
            group_id: group_id.to_owned(),
            parent_id: parent_id.to_owned(),
            kind: kind.to_owned(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let created: Vec<ParentRecord> = self
            .engine
            .query_with(
                "INSERT IGNORE INTO phoenix_group_parent $record RETURN AFTER;",
                vec![("record", crate::engine::value(record))],
            )
            .await
            .map_err(|error| {
                let message = error.to_string();
                if message.contains("authority_scope")
                    || message.contains("phoenix_group_parent_authority")
                    || message.contains("unique")
                {
                    PhoenixError::Invalid(format!(
                        "the group `{group_id}` already has an authority parent"
                    ))
                } else {
                    PhoenixError::Storage(message)
                }
            })?;
        if created.is_empty() && kind == KIND_AUTHORITY {
            let parents: Vec<ParentRecord> = self
                .engine
                .query_with(
                    "SELECT * FROM phoenix_group_parent WHERE group_id = $group AND kind = 'authority' LIMIT 1;",
                    vec![("group", crate::engine::value(group_id.to_owned()))],
                )
                .await
                .map_err(storage_error)?;
            if !parents.is_empty() {
                return Err(PhoenixError::Invalid(format!(
                    "the group `{group_id}` already has an authority parent"
                )));
            }
        }
        Ok(!created.is_empty())
    }

    async fn remove_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> Result<bool> {
        let removed: Vec<ParentRecord> = self.engine.query_with(
            "DELETE phoenix_group_parent WHERE group_id = $group AND parent_id = $parent AND kind = $kind RETURN BEFORE;",
            vec![("group", crate::engine::value(group_id.trim().to_owned())), ("parent", crate::engine::value(parent_id.trim().to_owned())), ("kind", crate::engine::value(kind.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(!removed.is_empty())
    }

    async fn list_group_parents(&self, group_id: &str) -> Result<Vec<GroupParentRow>> {
        let mut records = Vec::new();
        let mut cursor: Option<(String, String, String)> = None;
        loop {
            let mut statement =
                String::from("SELECT * FROM phoenix_group_parent WHERE group_id = $group");
            let mut bindings = vec![
                ("group", crate::engine::value(group_id.trim().to_owned())),
                (
                    "limit",
                    crate::engine::value((GROUP_DOC_PAGE_SIZE + 1) as i64),
                ),
            ];
            if let Some((kind, created_at, parent_id)) = &cursor {
                statement.push_str(
                    " AND (kind > $c_kind OR (kind = $c_kind AND (created_at > $c_created OR (created_at = $c_created AND parent_id > $c_parent))))",
                );
                bindings.push(("c_kind", crate::engine::value(kind.clone())));
                bindings.push(("c_created", crate::engine::value(created_at.clone())));
                bindings.push(("c_parent", crate::engine::value(parent_id.clone())));
            }
            statement.push_str(" ORDER BY kind ASC, created_at ASC, parent_id ASC LIMIT $limit;");
            let mut page: Vec<ParentRecord> = self
                .engine
                .query_with(&statement, bindings)
                .await
                .map_err(Self::storage)?;
            let next = if page.len() > GROUP_DOC_PAGE_SIZE {
                page.truncate(GROUP_DOC_PAGE_SIZE);
                page.last().map(|row| {
                    (
                        row.kind.clone(),
                        row.created_at.clone(),
                        row.parent_id.clone(),
                    )
                })
            } else {
                None
            };
            records.extend(page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(records
            .into_iter()
            .map(|row| GroupParentRow {
                group_id: row.group_id,
                parent_id: row.parent_id,
                kind: row.kind,
                created_at: row.created_at,
            })
            .collect())
    }

    async fn authority_parent(&self, group_id: &str) -> Result<Option<String>> {
        Ok(self
            .list_group_parents(group_id)
            .await?
            .into_iter()
            .find(|row| row.kind == KIND_AUTHORITY)
            .map(|row| row.parent_id))
    }

    async fn visibility_parents(&self, group_id: &str) -> Result<Vec<String>> {
        Ok(self
            .list_group_parents(group_id)
            .await?
            .into_iter()
            .filter(|row| row.kind == KIND_VISIBILITY)
            .map(|row| row.parent_id)
            .collect())
    }

    async fn list_group_relays(&self, message_id: &str) -> Result<Vec<GroupRelayRow>> {
        let mut records = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut statement =
                String::from("SELECT * FROM phoenix_group_relay WHERE message_id = $message");
            let mut bindings = vec![
                (
                    "message",
                    crate::engine::value(message_id.trim().to_owned()),
                ),
                (
                    "limit",
                    crate::engine::value((GROUP_DOC_PAGE_SIZE + 1) as i64),
                ),
            ];
            if let Some(cursor) = &cursor {
                statement.push_str(" AND record_id > $cursor");
                bindings.push(("cursor", crate::engine::value(cursor.clone())));
            }
            statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
            let mut page: Vec<RelayRecord> = self
                .engine
                .query_with(&statement, bindings)
                .await
                .map_err(Self::storage)?;
            let next = if page.len() > GROUP_DOC_PAGE_SIZE {
                page.truncate(GROUP_DOC_PAGE_SIZE);
                page.last().map(|row| row.record_id.clone())
            } else {
                None
            };
            records.extend(page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        records.sort_by(|a, b| {
            a.hops
                .cmp(&b.hops)
                .then_with(|| a.record_id.cmp(&b.record_id))
        });
        Ok(records
            .into_iter()
            .map(|row| GroupRelayRow {
                id: row.record_id,
                message_id: row.message_id,
                from_group_id: row.from_group_id,
                to_group_id: row.to_group_id,
                forwarded_from: row.forwarded_from,
                hops: row.hops,
                created_at: row.created_at,
            })
            .collect())
    }

    async fn relay_group_message(
        &self,
        message_id: &str,
        from_group_id: &str,
        to_group_id: &str,
        max_hops: usize,
    ) -> Result<GroupRelayRow> {
        let message_id = message_id.trim();
        let from_group_id = from_group_id.trim();
        let to_group_id = to_group_id.trim();
        if message_id.is_empty() {
            return Err(PhoenixError::Invalid("a relay needs a message".into()));
        }
        if from_group_id == to_group_id {
            return Err(PhoenixError::Invalid(
                "a message cannot be relayed to the group it is already in".into(),
            ));
        }
        let previous = self.list_group_relays(message_id).await?;
        let hops = previous.len() as i64 + 1;
        if hops > max_hops.max(1) as i64 {
            return Err(PhoenixError::Invalid(format!(
                "the message has already made {} hops; the guard stops it at {}",
                previous.len(),
                max_hops.max(1)
            )));
        }
        let row = GroupRelayRow {
            id: uuid::Uuid::now_v7().to_string(),
            message_id: message_id.to_owned(),
            from_group_id: from_group_id.to_owned(),
            to_group_id: to_group_id.to_owned(),
            forwarded_from: previous.last().map(|relay| relay.from_group_id.clone()),
            hops,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let record = RelayRecord {
            id: RecordId::new("phoenix_group_relay", row.id.as_str()),
            record_id: row.id.clone(),
            message_id: row.message_id.clone(),
            from_group_id: row.from_group_id.clone(),
            to_group_id: row.to_group_id.clone(),
            forwarded_from: row.forwarded_from.clone(),
            hops,
            created_at: row.created_at.clone(),
        };
        let _: Option<RelayRecord> = self
            .engine
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(row)
    }
}

/// Installation-wide surface. Binding this trait is only permitted for callers
/// holding the `storage.admin.unscoped` capability; the bodies are the exact
/// pre-split implementations, kept as inherent methods above and unchanged.
#[async_trait]
impl GroupGraphAdminRepository for SurrealGroupGraphRepository {
    async fn get_group_by_name(&self, name: &str) -> Result<Option<GroupRow>> {
        self.get_group_by_name_unscoped(name).await
    }

    async fn list_groups(&self, parent_id: Option<&str>, limit: usize) -> Result<Vec<GroupRow>> {
        self.list_groups_unscoped(parent_id, limit).await
    }

    async fn get_group_message(&self, id: &str) -> Result<Option<GroupMessageRow>> {
        self.get_group_message_unscoped(id).await
    }

    async fn update_group_message_content(&self, id: &str, content: &str) -> Result<bool> {
        self.update_group_message_content_unscoped(id, content)
            .await
    }

    async fn update_group_message(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> Result<bool> {
        self.update_group_message_unscoped(id, status, pinned, read_at)
            .await
    }

    async fn delete_group_message(&self, id: &str) -> Result<bool> {
        self.delete_group_message_unscoped(id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SurrealEngine;

    async fn seed_group(engine: &SurrealEngine, id: &str) {
        let row = GroupRecord {
            id: RecordId::new("phoenix_group", id),
            record_id: id.to_owned(),
            name: format!("group-{id}"),
            parent_id: None,
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        };
        let _: Option<GroupRecord> = engine
            .db()
            .create(RecordId::new("phoenix_group", id))
            .content(row)
            .await
            .unwrap();
    }

    async fn seed_group_for_owner(engine: &SurrealEngine, id: &str, owner: &str, name: &str) {
        let row = GroupRecord {
            id: RecordId::new("phoenix_group", id),
            record_id: id.to_owned(),
            name: name.to_owned(),
            parent_id: None,
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: Some(owner.to_owned()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        };
        let _: Option<GroupRecord> = engine
            .db()
            .create(RecordId::new("phoenix_group", id))
            .content(row)
            .await
            .unwrap();
    }

    /// Two-owner regression: a message owned by `owner-a` is invisible and
    /// immutable to `owner-b`, while every `*_for_owner` variant succeeds for
    /// the real owner. The installation-wide trait is checked separately.
    #[tokio::test]
    async fn wrong_owner_cannot_get_update_or_delete_another_owners_message() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealGroupGraphRepository::new(engine.clone(), "owner-a");
        seed_group_for_owner(&engine, "alice-group", "owner-a", "shared-room").await;
        seed_group_for_owner(&engine, "bob-group", "owner-b", "shared-room").await;
        let message = GroupMessageRow {
            id: "message-1".into(),
            group_id: "alice-group".into(),
            from_bot: "alice-bot".into(),
            to_bot: None,
            kind: "note".into(),
            content: "private".into(),
            payload: "{}".into(),
            correlation_id: None,
            reply_to: None,
            status: "unread".into(),
            pinned: false,
            read_at: None,
            acked_at: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        repository.insert_group_message(&message).await.unwrap();

        // Wrong owner: read, both update forms and delete all refuse the row.
        assert!(repository
            .get_group_message_for_owner("message-1", "owner-b", None)
            .await
            .unwrap()
            .is_none());
        assert!(!repository
            .update_group_message_content_for_owner("message-1", "tampered", "owner-b", None)
            .await
            .unwrap());
        assert!(!repository
            .update_group_message_for_owner("message-1", None, Some(true), None, "owner-b", None,)
            .await
            .unwrap());
        assert!(!repository
            .delete_group_message_for_owner("message-1", "owner-b", None)
            .await
            .unwrap());

        // Owner-scoped variants succeed and see the untouched row.
        let owned = repository
            .get_group_message_for_owner("message-1", "owner-a", None)
            .await
            .unwrap()
            .expect("owner-a can read its own message");
        assert_eq!(owned.content, "private");
        assert!(repository
            .update_group_message_content_for_owner("message-1", "edited", "owner-a", None)
            .await
            .unwrap());
        assert!(repository
            .update_group_message_for_owner("message-1", None, Some(true), None, "owner-a", None,)
            .await
            .unwrap());
        let edited = repository
            .get_group_message_for_owner("message-1", "owner-a", None)
            .await
            .unwrap()
            .expect("owner-a still sees its own message");
        assert_eq!(edited.content, "edited");
        assert!(edited.pinned);

        // The capability-gated admin trait still delegates to the original
        // installation-wide implementation.
        #[allow(deprecated)]
        let global = GroupGraphAdminRepository::get_group_message(&repository, "message-1")
            .await
            .unwrap()
            .expect("admin binding can read across owners");
        assert_eq!(global.content, "edited");

        assert!(repository
            .delete_group_message_for_owner("message-1", "owner-a", None)
            .await
            .unwrap());
        assert!(repository
            .get_group_message_for_owner("message-1", "owner-a", None)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn update_and_delete_never_touch_another_owners_group() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let owner_a = SurrealGroupGraphRepository::new(engine.clone(), "owner-a");
        let owner_b = SurrealGroupGraphRepository::new(engine, "owner-b");
        let base = GroupRow {
            id: "bob-room".into(),
            name: "original".into(),
            parent_id: None,
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: Some("owner-b".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        };
        owner_b.save_group(&base).await.unwrap();
        owner_a
            .save_group(&GroupRow {
                id: "alice-room".into(),
                owner_id: Some("owner-a".into()),
                ..base.clone()
            })
            .await
            .unwrap();

        // Even a direct save carrying the foreign id is refused instead of
        // silently overwriting the other owner's row.
        let hijack = GroupRow {
            name: "hijacked".into(),
            owner_id: Some("owner-a".into()),
            ..base.clone()
        };
        let hijack_result = owner_a.save_group(&hijack).await;
        assert!(
            matches!(&hijack_result, Err(PhoenixError::Conflict(_))),
            "foreign save must conflict, got: {hijack_result:?}"
        );

        assert!(!owner_a
            .update_group("bob-room", Some("hijacked"), None, None, None)
            .await
            .unwrap());
        assert!(!owner_a
            .set_group_project("bob-room", Some("project-hijack"))
            .await
            .unwrap());
        assert!(!owner_a.delete_group("bob-room").await.unwrap());

        let stored = owner_b
            .group_by_id("bob-room")
            .await
            .unwrap()
            .expect("owner-b still owns its group");
        assert_eq!(stored.name, "original");
        assert_eq!(stored.project_id, None);
    }

    #[tokio::test]
    async fn visibility_fans_out_but_authority_is_unique_and_relays_keep_provenance() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealGroupGraphRepository::new(engine.clone(), "owner-a");
        for id in ["child", "p1", "p2", "p3"] {
            seed_group(&engine, id).await;
        }

        assert!(repository
            .add_group_parent("child", "p1", KIND_VISIBILITY)
            .await
            .unwrap());
        assert!(!repository
            .add_group_parent("child", "p1", KIND_VISIBILITY)
            .await
            .unwrap());
        assert!(repository
            .add_group_parent("child", "p2", KIND_VISIBILITY)
            .await
            .unwrap());
        assert_eq!(
            repository.visibility_parents("child").await.unwrap().len(),
            2
        );
        assert!(repository
            .add_group_parent("child", "p1", KIND_AUTHORITY)
            .await
            .unwrap());
        assert!(repository
            .add_group_parent("child", "p2", KIND_AUTHORITY)
            .await
            .is_err());
        assert_eq!(
            repository
                .authority_parent("child")
                .await
                .unwrap()
                .as_deref(),
            Some("p1")
        );

        let first = repository
            .relay_group_message("m1", "p1", "p2", 2)
            .await
            .unwrap();
        assert_eq!(first.hops, 1);
        let second = repository
            .relay_group_message("m1", "p2", "p3", 2)
            .await
            .unwrap();
        assert_eq!(second.hops, 2);
        assert_eq!(second.forwarded_from.as_deref(), Some("p1"));
        assert!(repository
            .relay_group_message("m1", "p3", "p1", 2)
            .await
            .is_err());
    }

    /// Race regression: eight appends started together must each get their own
    /// sequence. The old read-max-then-write path let every task read the same
    /// maximum and persist the same `order_num`, so the stored events lost
    /// their total order.
    #[tokio::test]
    async fn concurrent_group_events_never_share_a_sequence() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealGroupGraphRepository::new(engine, "owner-a");
        let event = |id: &str| GroupEventRow {
            id: id.to_owned(),
            group_id: "race-group".into(),
            seq: 0,
            kind: "race".into(),
            actor: None,
            message: None,
            payload: "{}".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        // One committed event first, so a lost race collides with an existing
        // sequence instead of merely starting from zero.
        assert_eq!(
            repository
                .append_group_event(&event("event-seed"))
                .await
                .unwrap(),
            1
        );

        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(8));
        let mut handles = Vec::new();
        for index in 0..8 {
            let repository = repository.clone();
            let barrier = barrier.clone();
            handles.push(tokio::spawn(async move {
                barrier.wait().await;
                repository
                    .append_group_event(&event(&format!("event-{index}")))
                    .await
            }));
        }
        let mut sequences = Vec::new();
        for handle in handles {
            sequences.push(handle.await.unwrap().unwrap());
        }
        sequences.sort_unstable();
        assert_eq!(
            sequences,
            (2..=9).collect::<Vec<_>>(),
            "every concurrent append must get its own contiguous sequence"
        );

        let stored: Vec<i64> = repository
            .list_group_events("race-group", 100)
            .await
            .unwrap()
            .into_iter()
            .map(|row| row.seq)
            .collect();
        let mut distinct = stored.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(
            distinct.len(),
            stored.len(),
            "stored events share a sequence"
        );
        assert_eq!(distinct, (1..=9).collect::<Vec<_>>());
    }

    /// S-08 regression: a group name shared by two owners must resolve to the
    /// caller's own group only; the global lookup is not a substitute.
    #[tokio::test]
    async fn owner_scoped_name_lookup_never_returns_another_owners_group() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealGroupGraphRepository::new(engine.clone(), "owner-a");
        for (id, owner) in [("alice-room", "owner-a"), ("bob-room", "owner-b")] {
            let row = GroupRecord {
                id: RecordId::new("phoenix_group", id),
                record_id: id.to_owned(),
                name: "shared-room".into(),
                parent_id: None,
                project_id: None,
                description: None,
                state: "active".into(),
                policy: "{}".into(),
                owner_id: Some(owner.to_owned()),
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: None,
                archived_at: None,
            };
            let _: Option<GroupRecord> = engine
                .db()
                .create(RecordId::new("phoenix_group", id))
                .content(row)
                .await
                .unwrap();
        }

        let alice = repository
            .get_group_by_name_for_owner("shared-room", "owner-a")
            .await
            .unwrap()
            .expect("owner-a group");
        assert_eq!(alice.id, "alice-room");
        let bob = repository
            .get_group_by_name_for_owner("shared-room", "owner-b")
            .await
            .unwrap()
            .expect("owner-b group");
        assert_eq!(bob.id, "bob-room");
        assert!(repository
            .get_group_by_name_for_owner("shared-room", "owner-c")
            .await
            .unwrap()
            .is_none());
        // The installation-wide lookup is preserved, but only reachable through
        // the explicit capability-gated admin binding.
        #[allow(deprecated)]
        let global = GroupGraphAdminRepository::get_group_by_name(&repository, "shared-room")
            .await
            .unwrap();
        assert!(global.is_some());
    }

    /// Task 10: group list reads used to select whole families in one
    /// statement. 120 rows at page size 50 must take exactly three bounded
    /// pages, every row once.
    #[tokio::test]
    async fn group_lists_are_paged_and_walk_every_row_once() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealGroupGraphRepository::new(engine.clone());
        for n in 0..120 {
            let id = format!("group-{n:03}");
            let row = GroupRecord {
                id: RecordId::new("phoenix_group", id.as_str()),
                record_id: id.clone(),
                name: format!("group-{n:03}"),
                parent_id: None,
                project_id: Some("project-page".into()),
                description: None,
                state: "active".into(),
                policy: "{}".into(),
                owner_id: Some("owner-a".into()),
                created_at: format!("2026-01-01T00:00:{:02}Z", n % 60),
                updated_at: None,
                archived_at: None,
            };
            let _: Option<GroupRecord> = engine
                .db()
                .create(RecordId::new("phoenix_group", id.as_str()))
                .content(row)
                .await
                .unwrap();
            repository
                .insert_group_rule(&GroupRuleRow {
                    id: format!("rule-{n:03}"),
                    group_id: "group-000".into(),
                    kind: "kind".into(),
                    pattern: "pattern".into(),
                    action: "action".into(),
                    enabled: true,
                    created_at: format!("2026-01-01T00:00:{:02}Z", n % 60),
                })
                .await
                .unwrap();
        }

        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = repository
                .groups_by_project_page("project-page", cursor.as_deref(), 50)
                .await
                .unwrap();
            assert!(page.len() <= 50, "group page {pages} exceeded the limit");
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.record_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "120 groups at 50 per page is three pages");
        assert_eq!(seen.len(), 120);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 120, "no group is returned by two pages");
        assert_eq!(
            repository
                .list_groups_by_project("project-page")
                .await
                .unwrap()
                .len(),
            120
        );

        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = repository
                .docs_page(
                    "rule",
                    "group_id = $group",
                    &[("group", crate::engine::value("group-000".to_owned()))],
                    cursor.as_deref(),
                    50,
                )
                .await
                .unwrap();
            assert!(page.len() <= 50, "rule page {pages} exceeded the limit");
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.record_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "120 rules at 50 per page is three pages");
        assert_eq!(seen.len(), 120);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 120, "no rule is returned by two pages");
        assert_eq!(
            repository
                .list_group_rules("group-000")
                .await
                .unwrap()
                .len(),
            120
        );
    }
}
