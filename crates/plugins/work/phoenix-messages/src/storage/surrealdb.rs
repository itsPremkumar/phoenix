use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::{
    AgentMessageRepository, AgentMessageRow, GroupActivityRow, GroupGraphRepository, GroupRow,
    Store,
};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::repository::MessagesPluginRepository;
use crate::domain::{
    admit_reply_once, BotReplyAdmission, ChatMessage, DmThread, GroupRoom, MemberPresence,
    ReplyAdmissionLedger, RoomActivity, RoomMode, RoomStatus,
};

/// How a room write treats a row that already has the same name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RoomWrite {
    /// Insert only: an existing room is a conflict and is left untouched.
    Create,
    /// Merge into the existing room (legacy KV migration).
    Upsert,
}

pub struct SurrealMessagesStore {
    store: Store,
    /// Install-scope handle used only by the one-time legacy KV migration.
    /// The old KV payload predates owner scoping, so it must never be
    /// migrated under whichever tenant happens to trigger the migration.
    migration_store: Store,
    migrated: Arc<AtomicBool>,
    migration_lock: Arc<tokio::sync::Mutex<()>>,
}

impl SurrealMessagesStore {
    const ROOMS_KEY: &'static str = "plugin.messages.rooms.v1";
    const MESSAGES_KEY: &'static str = "plugin.messages.messages.v1";
    const DM_KEY: &'static str = "plugin.messages.dms.v1";
    const ACTIVITY_KEY: &'static str = "plugin.messages.activity.v1";
    const MIGRATED_KEY: &'static str = "plugin.messages.migrated.v2";
    const MAX_MESSAGES: usize = 5_000;

    pub fn new(store: Store) -> Self {
        Self {
            migration_store: store.clone(),
            store,
            migrated: Arc::new(AtomicBool::new(false)),
            migration_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    async fn migrate_once(&self) -> Result<()> {
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.migration_lock.lock().await;
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let store = &self.migration_store;
        if store.kv_get(Self::MIGRATED_KEY).await?.is_some() {
            self.migrated.store(true, Ordering::Release);
            return Ok(());
        }
        if let Some(raw) = store.kv_get(Self::ROOMS_KEY).await? {
            if let Ok(rooms) = serde_json::from_str::<Vec<GroupRoom>>(&raw) {
                for room in rooms {
                    self.write_room_in(store, &room, RoomWrite::Upsert).await?;
                }
            }
        }
        if let Some(raw) = store.kv_get(Self::MESSAGES_KEY).await? {
            if let Ok(messages) = serde_json::from_str::<Vec<ChatMessage>>(&raw) {
                for message in messages {
                    self.write_message_in(store, &message).await?;
                }
            }
        }
        if let Some(raw) = store.kv_get(Self::DM_KEY).await? {
            if let Ok(messages) = serde_json::from_str::<Vec<ChatMessage>>(&raw) {
                for message in messages {
                    self.write_message_in(store, &message).await?;
                }
            }
        }
        if let Some(raw) = store.kv_get(Self::ACTIVITY_KEY).await? {
            if let Ok(activities) = serde_json::from_str::<Vec<RoomActivity>>(&raw) {
                for activity in activities {
                    self.write_activity_in(store, &activity).await?;
                }
            }
        }
        store.kv_set(Self::MIGRATED_KEY, "1").await?;
        self.migrated.store(true, Ordering::Release);
        Ok(())
    }

    async fn room_group_in(store: &Store, name: &str) -> Result<Option<GroupRow>> {
        if let Some(group) = store
            .get_group_by_name_for_owner(name, store.owner_id())
            .await?
        {
            return Ok(Some(group));
        }
        store.get_group_by_name(name).await
    }

    async fn room_group(&self, name: &str) -> Result<Option<GroupRow>> {
        Self::room_group_in(&self.store, name).await
    }

    fn room_owner_in(store: &Store, group: &GroupRow) -> String {
        group
            .owner_id
            .clone()
            .unwrap_or_else(|| store.owner_id().to_owned())
    }

    fn room_owner(&self, group: &GroupRow) -> String {
        Self::room_owner_in(&self.store, group)
    }

    async fn room_scope_in(store: &Store, name: &str) -> Result<(String, Store)> {
        match Self::room_group_in(store, name).await? {
            Some(group) => {
                let owner = Self::room_owner_in(store, &group);
                Ok((group.id.clone(), store.scoped_to(&owner)))
            }
            None => Ok((name.to_owned(), store.clone())),
        }
    }

    async fn room_scope(&self, name: &str) -> Result<(String, Store)> {
        Self::room_scope_in(&self.store, name).await
    }

    fn policy_value(raw: &str) -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(raw)
            .ok()
            .filter(serde_json::Value::is_object)
            .unwrap_or_else(|| json!({}))
    }

    fn policy_mode(raw: &str) -> RoomMode {
        let policy = Self::policy_value(raw);
        policy
            .pointer("/phoenix_messages/mode")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                policy
                    .pointer("/phoenix_group_chat/mode")
                    .and_then(serde_json::Value::as_str)
            })
            .map(RoomMode::parse)
            .unwrap_or_else(|| RoomMode::parse(raw))
    }

    fn policy_category(raw: &str) -> Option<String> {
        Self::policy_value(raw)
            .pointer("/phoenix_messages/category")
            .and_then(serde_json::Value::as_str)
            .filter(|category| !category.trim().is_empty())
            .map(str::to_owned)
    }

    fn policy_document(mode: RoomMode, category: Option<&str>, existing: Option<&str>) -> String {
        let mut policy = existing
            .map(Self::policy_value)
            .unwrap_or_else(|| json!({}));
        if let Some(object) = policy.as_object_mut() {
            object.insert(
                "phoenix_messages".into(),
                json!({ "mode": mode.as_str(), "category": category }),
            );
        }
        policy.to_string()
    }

    fn timestamp(raw: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(raw)
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now())
    }

    async fn room_from_group(&self, group: &GroupRow) -> Result<GroupRoom> {
        let member_rows = self.store.list_group_members(&group.id).await?;
        let members = member_rows
            .iter()
            .filter(|member| member.state == "active")
            .map(|member| member.bot_name.clone())
            .collect();
        let roles = member_rows
            .iter()
            .filter(|member| member.state == "active")
            .filter_map(|member| {
                member
                    .role
                    .as_ref()
                    .map(|role| (member.bot_name.clone(), role.clone()))
            })
            .collect();
        Ok(GroupRoom {
            name: group.name.clone(),
            members,
            roles,
            status: RoomStatus::parse(&group.state),
            mode: Self::policy_mode(&group.policy),
            category: Self::policy_category(&group.policy),
            description: group.description.clone(),
            parent_room: group.parent_id.clone(),
            created_at: Self::timestamp(&group.created_at),
            updated_at: group
                .updated_at
                .as_deref()
                .map(Self::timestamp)
                .unwrap_or_else(|| Self::timestamp(&group.created_at)),
        })
    }

    async fn write_room_in(
        &self,
        store: &Store,
        room: &GroupRoom,
        write: RoomWrite,
    ) -> Result<GroupRow> {
        let owner = store.owner_id();
        let existing = Self::room_group_in(store, &room.name).await?;
        if write == RoomWrite::Create && existing.is_some() {
            // A duplicate create must not reactivate an archived room or
            // rewrite its crew: the existing row is returned untouched only
            // through reads. The (owner, name) unique index backs this check
            // against a concurrent create that won the race.
            return Err(PhoenixError::Conflict(format!(
                "room '{}' already exists",
                room.name
            )));
        }
        let policy = Self::policy_document(
            room.mode.clone(),
            room.category.as_deref(),
            existing.as_ref().map(|group| group.policy.as_str()),
        );
        let parent_id = match room.parent_room.as_deref() {
            Some(name) if name != room.name => Self::room_group_in(store, name)
                .await?
                .map(|parent| parent.id),
            _ => existing.as_ref().and_then(|group| group.parent_id.clone()),
        };
        let mut group = match existing {
            Some(mut group) => {
                // The room's own owner, not the ambient store owner: the
                // scoped handle makes the repository refuse a foreign group.
                let group_owner = Self::room_owner_in(store, &group);
                store
                    .scoped_to(&group_owner)
                    .update_group(
                        &group.id,
                        Some(&room.name),
                        room.description.as_deref(),
                        Some(&policy),
                        Some(room.status.as_str()),
                    )
                    .await?;
                group.name = room.name.clone();
                group.description = room.description.clone();
                group.policy = policy;
                group.state = room.status.as_str().to_owned();
                group.updated_at = Some(Utc::now().to_rfc3339());
                group
            }
            None => {
                let group = GroupRow {
                    id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
                    name: room.name.clone(),
                    parent_id: parent_id.clone(),
                    project_id: None,
                    description: room.description.clone(),
                    state: room.status.as_str().to_owned(),
                    policy,
                    owner_id: Some(owner.to_owned()),
                    created_at: room.created_at.to_rfc3339(),
                    updated_at: Some(room.updated_at.to_rfc3339()),
                    archived_at: None,
                };
                store.insert_group(&group).await?;
                group
            }
        };
        if group.parent_id != parent_id {
            store.move_group(&group.id, parent_id.as_deref()).await?;
            group.parent_id = parent_id;
        }

        let current = store.list_group_members(&group.id).await?;
        for member in &room.members {
            if !current.iter().any(|row| &row.bot_name == member) {
                store.add_group_member(&group.id, member, None).await?;
            }
        }
        if write == RoomWrite::Upsert {
            for member in current {
                if !room.members.contains(&member.bot_name) {
                    store
                        .remove_group_member(&group.id, &member.bot_name)
                        .await?;
                }
            }
        }
        Ok(group)
    }

    fn message_row(message: &ChatMessage, group_id: Option<&str>) -> AgentMessageRow {
        let kind = if message.kind.trim().is_empty() {
            "text".to_owned()
        } else {
            message.kind.clone()
        };
        AgentMessageRow {
            id: message.id.clone(),
            swarm_id: None,
            topic: None,
            from_bot: message.sender.clone(),
            to_bot: message.to.clone(),
            kind,
            content: message.content.clone(),
            payload: serde_json::to_string(message).unwrap_or_else(|_| "{}".into()),
            correlation_id: None,
            group_id: group_id.map(str::to_owned),
            reply_to: message.reply_to.clone(),
            pinned: message.pinned,
            status: if message.read == Some(true) {
                "read".into()
            } else {
                "unread".into()
            },
            read_at: message
                .read
                .filter(|read| *read)
                .map(|_| message.at.to_rfc3339()),
            acked_at: None,
            created_at: message.at.to_rfc3339(),
        }
    }

    fn chat_message(row: &AgentMessageRow, room: Option<&str>) -> ChatMessage {
        if let Ok(mut message) = serde_json::from_str::<ChatMessage>(&row.payload) {
            if message.id.is_empty() {
                message.id = row.id.clone();
            }
            if message.room_name.is_none() {
                message.room_name = room.map(str::to_owned);
            }
            return message;
        }
        ChatMessage {
            id: row.id.clone(),
            room_name: room.map(str::to_owned),
            sender: row.from_bot.clone(),
            content: row.content.clone(),
            at: Self::timestamp(&row.created_at),
            kind: row.kind.clone(),
            read: Some(row.status == "read"),
            to: row.to_bot.clone(),
            reply_to: row.reply_to.clone(),
            forwarded_from: None,
            edited_at: None,
            deleted: false,
            reactions: Default::default(),
            pinned: row.pinned,
        }
    }

    async fn write_message_in(&self, store: &Store, message: &ChatMessage) -> Result<()> {
        let (group_id, store) = match message.room_name.as_deref() {
            Some(room) => {
                let (group_id, store) = Self::room_scope_in(store, room).await?;
                (Some(group_id), store)
            }
            None => (None, store.clone()),
        };
        store
            .insert_owner_message(&Self::message_row(message, group_id.as_deref()))
            .await?;
        Ok(())
    }

    async fn write_activity_in(&self, store: &Store, activity: &RoomActivity) -> Result<()> {
        let (group_id, store) = Self::room_scope_in(store, &activity.room_name).await?;
        let row = GroupActivityRow {
            id: activity.id.clone(),
            group_id,
            bot_name: activity.actor.clone(),
            kind: activity.activity_type.clone(),
            message: Some(activity.summary.clone()),
            payload: serde_json::to_string(&activity.payload).unwrap_or_else(|_| "{}".into()),
            created_at: activity.timestamp.to_rfc3339(),
        };
        store.insert_group_activity(&row).await
    }

    /// Owner-scoped handle for one caller. The migration state is shared with
    /// the install-scope store so the legacy KV payload is migrated exactly
    /// once, under the install scope.
    fn scoped_store(&self, owner_id: &str) -> Self {
        Self {
            store: self.store.scoped_to(owner_id),
            migration_store: self.migration_store.clone(),
            migrated: self.migrated.clone(),
            migration_lock: self.migration_lock.clone(),
        }
    }
}

#[async_trait]
impl ReplyAdmissionLedger for Store {
    async fn admission_get(&self, key: &str) -> Result<Option<String>> {
        self.kv_get(key).await
    }

    async fn admission_set(&self, key: &str, value: &str) -> Result<()> {
        self.kv_set(key, value).await
    }

    async fn admission_delete(&self, key: &str) -> Result<()> {
        self.kv_del(key).await.map(|_| ())
    }
}

#[async_trait]
impl MessagesPluginRepository for SurrealMessagesStore {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn MessagesPluginRepository> {
        Arc::new(self.scoped_store(owner_id))
    }

    async fn list_rooms(&self) -> Result<Vec<GroupRoom>> {
        let mut groups = self
            .store
            .list_groups_for_owner(self.store.owner_id(), 10_000)
            .await?;
        for group in self.store.list_groups(None, 10_000).await? {
            if group.owner_id.is_none() && !groups.iter().any(|owned| owned.id == group.id) {
                groups.push(group);
            }
        }
        let mut rooms = Vec::with_capacity(groups.len());
        for group in &groups {
            rooms.push(self.room_from_group(group).await?);
        }
        Ok(rooms)
    }

    async fn get_room(&self, name: &str) -> Result<Option<GroupRoom>> {
        match self.room_group(name).await? {
            Some(group) => Ok(Some(self.room_from_group(&group).await?)),
            None => Ok(None),
        }
    }

    async fn create_room(&self, room: &GroupRoom) -> Result<()> {
        self.migrate_once().await?;
        self.write_room_in(&self.store, room, RoomWrite::Create)
            .await?;
        Ok(())
    }

    async fn delete_room(&self, name: &str) -> Result<bool> {
        self.migrate_once().await?;
        match self.room_group(name).await? {
            Some(group) => {
                let owner = self.room_owner(&group);
                self.store.scoped_to(&owner).delete_group(&group.id).await
            }
            None => Ok(false),
        }
    }

    async fn list_room_messages(&self, room: &str, limit: usize) -> Result<Vec<ChatMessage>> {
        self.migrate_once().await?;
        let (group_id, store) = self.room_scope(room).await?;
        let rows = store
            .list_owner_messages(Some(&group_id), None, limit)
            .await?;
        Ok(rows
            .iter()
            .map(|row| Self::chat_message(row, Some(room)))
            .collect())
    }

    async fn get_message(&self, room: &str, message_id: &str) -> Result<Option<ChatMessage>> {
        self.migrate_once().await?;
        let (group_id, store) = self.room_scope(room).await?;
        let Some(row) = store.get_owner_message(message_id).await? else {
            return Ok(None);
        };
        if row.group_id.as_deref() != Some(group_id.as_str())
            && row.group_id.as_deref() != Some(room)
        {
            return Ok(None);
        }
        Ok(Some(Self::chat_message(&row, Some(room))))
    }

    async fn save_message(&self, message: &ChatMessage) -> Result<()> {
        self.migrate_once().await?;
        self.write_message_in(&self.store, message).await
    }

    async fn admit_room_bot_reply(
        &self,
        room: &str,
        source_message_id: &str,
        bot_target: &str,
        message: ChatMessage,
    ) -> Result<Option<ChatMessage>> {
        self.migrate_once().await?;
        let (group_id, store) = self.room_scope(room).await?;
        let admission = BotReplyAdmission::new(group_id, source_message_id, bot_target);
        let reply_store = store.clone();
        admit_reply_once(&store, &admission, move |reply_id| {
            let store = reply_store.clone();
            async move {
                let mut message = message;
                message.id = reply_id;
                self.write_message_in(&store, &message).await?;
                Ok(message)
            }
        })
        .await
    }

    async fn bot_reply_admitted(
        &self,
        room: &str,
        source_message_id: &str,
        bot_target: &str,
    ) -> Result<bool> {
        let (group_id, store) = self.room_scope(room).await?;
        let admission = BotReplyAdmission::new(group_id, source_message_id, bot_target);
        Ok(store
            .admission_get(&admission.ledger_key())
            .await?
            .is_some())
    }

    async fn delete_message(&self, room: &str, message_id: &str) -> Result<bool> {
        self.migrate_once().await?;
        let (group_id, store) = self.room_scope(room).await?;
        let Some(mut row) = store.get_owner_message(message_id).await? else {
            return Ok(false);
        };
        if row.group_id.as_deref() != Some(group_id.as_str())
            && row.group_id.as_deref() != Some(room)
        {
            return Ok(false);
        }
        let mut message = Self::chat_message(&row, Some(room));
        message.mark_deleted();
        row.content = message.content.clone();
        row.payload = serde_json::to_string(&message).unwrap_or_else(|_| "{}".into());
        row.pinned = message.pinned;
        store.replace_owner_message(&row).await?;
        Ok(true)
    }

    async fn list_dm_threads(&self, participant: &str) -> Result<Vec<DmThread>> {
        self.migrate_once().await?;
        let rows = self
            .store
            .list_owner_messages(None, Some(participant), Self::MAX_MESSAGES)
            .await?;
        let mut threads: std::collections::BTreeMap<String, Vec<ChatMessage>> =
            std::collections::BTreeMap::new();
        for row in &rows {
            if row.group_id.is_some() || row.to_bot.is_none() {
                continue;
            }
            let message = Self::chat_message(row, None);
            let peer = if message.sender == participant {
                match message.to.clone() {
                    Some(to) => to,
                    None => continue,
                }
            } else {
                message.sender.clone()
            };
            threads.entry(peer).or_default().push(message);
        }
        Ok(threads
            .into_iter()
            .map(|(peer, messages)| DmThread {
                id: format!("dm-{peer}"),
                peer,
                messages,
            })
            .collect())
    }

    async fn save_dm_message(&self, message: &ChatMessage) -> Result<()> {
        self.migrate_once().await?;
        let mut message = message.clone();
        if message.room_name.is_some() {
            message.room_name = None;
        }
        self.store
            .insert_owner_message(&Self::message_row(&message, None))
            .await?;
        Ok(())
    }

    async fn list_presence(&self, room: &str) -> Result<Vec<MemberPresence>> {
        let Some(group) = self.room_group(room).await? else {
            return Ok(Vec::new());
        };
        let store = self.store.scoped_to(&self.room_owner(&group));
        let members = store.list_group_members(&group.id).await?;
        let heartbeats = store.list_group_presence(&group.id).await?;
        // The newest rows only, ordered by the storage layer's descending
        // index query: any reply found here is genuinely the member's newest.
        // A member outside the window is not-reported, never shown with a
        // stale older reply (V-26).
        let rows = store
            .list_group_messages(&group.id, crate::domain::ROSTER_REPLY_WINDOW)
            .await?;
        let mut last_replies: std::collections::BTreeMap<String, crate::domain::MemberLastReply> =
            std::collections::BTreeMap::new();
        for row in rows.iter().filter(|row| row.kind == "bot_reply") {
            // Oldest-first page: a later row overwrites an earlier one.
            last_replies.insert(
                row.from_bot.clone(),
                crate::domain::MemberLastReply {
                    message_id: row.id.clone(),
                    content: row.content.clone(),
                    at: Self::timestamp(&row.created_at),
                },
            );
        }
        Ok(members
            .into_iter()
            .filter(|member| member.state == "active")
            .map(|member| {
                let mut presence = MemberPresence::new(member.bot_name.clone());
                if let Some(beat) = heartbeats
                    .iter()
                    .find(|beat| beat.bot_name == member.bot_name)
                {
                    presence.apply_heartbeat(
                        &beat.status,
                        beat.note.as_deref(),
                        Self::timestamp(&beat.last_seen_at),
                    );
                }
                presence.last_reply = last_replies.get(&member.bot_name).cloned();
                presence
            })
            .collect())
    }

    async fn log_activity(&self, activity: &RoomActivity) -> Result<()> {
        self.migrate_once().await?;
        self.write_activity_in(&self.store, activity).await
    }

    async fn list_activity(&self, room: &str, limit: usize) -> Result<Vec<RoomActivity>> {
        self.migrate_once().await?;
        let (group_id, store) = self.room_scope(room).await?;
        let rows = store.list_group_activity(&group_id, None, limit).await?;
        Ok(rows
            .into_iter()
            .map(|row| RoomActivity {
                id: row.id,
                room_name: room.to_owned(),
                activity_type: row.kind,
                actor: row.bot_name,
                summary: row.message.unwrap_or_default(),
                payload: serde_json::from_str(&row.payload)
                    .unwrap_or_else(|_| serde_json::json!({})),
                timestamp: Self::timestamp(&row.created_at),
            })
            .collect())
    }
}
