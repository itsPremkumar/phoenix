//! SurrealDB storage adapter for Messages and Group Rooms.
//!
//! Rooms are `phoenix_group` rows and messages are `agent_message` rows. The
//! plugin used to keep rooms, messages, direct messages and activity in four
//! JSON blobs in the key/value area, beside the tables the rest of the product
//! reads. The blobs are migrated once into the group graph and the one message
//! table, and are left in place so a downgrade still sees them.
//!
//! A room message carries the whole [`ChatMessage`] in the message payload, so
//! reactions, edits and forwards live with the message; its addressee is the
//! room's group. A direct message is the same row without a group and with a
//! recipient.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::Result;
use phoenix_storage_surrealdb::{
    AgentMessageRepository, AgentMessageRow, GroupActivityRow, GroupGraphRepository, GroupRow,
    Store,
};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};

use super::repository::MessagesPluginRepository;
use crate::domain::{ChatMessage, DmThread, GroupRoom, MemberPresence, RoomActivity, RoomMode, RoomStatus};

pub struct SurrealMessagesStore {
    store: Store,
    migrated: AtomicBool,
    migration_lock: tokio::sync::Mutex<()>,
}

impl SurrealMessagesStore {
    const ROOMS_KEY: &'static str = "plugin.messages.rooms.v1";
    const MESSAGES_KEY: &'static str = "plugin.messages.messages.v1";
    const DM_KEY: &'static str = "plugin.messages.dms.v1";
    const ACTIVITY_KEY: &'static str = "plugin.messages.activity.v1";
    /// The marker that says the blobs above have been copied into the tables.
    const MIGRATED_KEY: &'static str = "plugin.messages.migrated.v2";
    /// How many rows a conversation query may scan. The service bounds the
    /// limits it accepts; this bounds the migration-era transcripts.
    const MAX_MESSAGES: usize = 5_000;

    pub fn new(store: Store) -> Self {
        Self {
            store,
            migrated: AtomicBool::new(false),
            migration_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Copy the plugin's old key/value blobs into the tables, once.
    ///
    /// The writes are upserts keyed by message id, so a failed run is safe to
    /// repeat, and the marker is written only after every blob has been read.
    async fn migrate_once(&self) -> Result<()> {
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.migration_lock.lock().await;
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        if self.store.kv_get(Self::MIGRATED_KEY).await?.is_some() {
            self.migrated.store(true, Ordering::Release);
            return Ok(());
        }
        if let Some(raw) = self.store.kv_get(Self::ROOMS_KEY).await? {
            if let Ok(rooms) = serde_json::from_str::<Vec<GroupRoom>>(&raw) {
                for room in rooms {
                    self.write_room(&room).await?;
                }
            }
        }
        if let Some(raw) = self.store.kv_get(Self::MESSAGES_KEY).await? {
            if let Ok(messages) = serde_json::from_str::<Vec<ChatMessage>>(&raw) {
                for message in messages {
                    self.write_message(&message).await?;
                }
            }
        }
        if let Some(raw) = self.store.kv_get(Self::DM_KEY).await? {
            if let Ok(messages) = serde_json::from_str::<Vec<ChatMessage>>(&raw) {
                for message in messages {
                    self.write_message(&message).await?;
                }
            }
        }
        if let Some(raw) = self.store.kv_get(Self::ACTIVITY_KEY).await? {
            if let Ok(activities) = serde_json::from_str::<Vec<RoomActivity>>(&raw) {
                for activity in activities {
                    self.write_activity(&activity).await?;
                }
            }
        }
        self.store.kv_set(Self::MIGRATED_KEY, "1").await?;
        self.migrated.store(true, Ordering::Release);
        Ok(())
    }

    /// The group a room name resolves to, if the room exists.
    ///
    /// A room is a group. The room the operator owns wins; a room no owner
    /// claims is found by name, the same rule the host's group surface uses.
    /// One room name is one group, so the conversation and the room it lives
    /// in can never drift apart.
    async fn room_group(&self, name: &str) -> Result<Option<GroupRow>> {
        if let Some(group) = self
            .store
            .get_group_by_name_for_owner(name, self.store.owner_id())
            .await?
        {
            return Ok(Some(group));
        }
        Ok(self.store.get_group_by_name(name).await?)
    }

    /// The owner a room's transcript belongs to.
    ///
    /// The transcript follows the room: a room that belongs to a principal
    /// keeps its messages under that principal, and a room that belongs to
    /// nobody keeps them under the local operator. The group graph resolves
    /// the same owner, so both writers see one transcript.
    fn room_owner(&self, group: &GroupRow) -> String {
        group
            .owner_id
            .clone()
            .unwrap_or_else(|| self.store.owner_id().to_owned())
    }

    /// The group id a room's messages are addressed to, and the store bound to
    /// the owner that room belongs to.
    ///
    /// A message may have been written before its room row existed; the name
    /// itself is then the stable address, and the message is not lost.
    async fn room_scope(&self, name: &str) -> Result<(String, Store)> {
        match self.room_group(name).await? {
            Some(group) => {
                let owner = self.room_owner(&group);
                Ok((group.id.clone(), self.store.scoped_to(&owner)))
            }
            None => Ok((name.to_owned(), self.store.clone())),
        }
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

    /// Keep the group chat's policy keys and add the plugin's own.
    fn policy_document(mode: RoomMode, category: Option<&str>, existing: Option<&str>) -> String {
        let mut policy = existing.map(Self::policy_value).unwrap_or_else(|| json!({}));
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
        let members = self
            .store
            .list_group_members(&group.id)
            .await?
            .into_iter()
            .filter(|member| member.state == "active")
            .map(|member| member.bot_name)
            .collect();
        Ok(GroupRoom {
            name: group.name.clone(),
            members,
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

    /// Create or update the group behind a room and sync its members.
    async fn write_room(&self, room: &GroupRoom) -> Result<GroupRow> {
        let owner = self.store.owner_id();
        // The room is found the same way it is read, so a room the host's group
        // surface created is updated here and never duplicated.
        let existing = self.room_group(&room.name).await?;
        let policy = Self::policy_document(
            room.mode.clone(),
            room.category.as_deref(),
            existing.as_ref().map(|group| group.policy.as_str()),
        );
        let parent_id = match room.parent_room.as_deref() {
            Some(name) if name != room.name => self
                .room_group(name)
                .await?
                .map(|parent| parent.id),
            _ => existing.as_ref().and_then(|group| group.parent_id.clone()),
        };
        let mut group = match existing {
            Some(mut group) => {
                self.store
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
                self.store.insert_group(&group).await?;
                group
            }
        };
        if group.parent_id != parent_id {
            self.store
                .move_group(&group.id, parent_id.as_deref())
                .await?;
            group.parent_id = parent_id;
        }

        let current = self.store.list_group_members(&group.id).await?;
        for member in &room.members {
            if !current.iter().any(|row| &row.bot_name == member) {
                self.store
                    .add_group_member(&group.id, member, None)
                    .await?;
            }
        }
        for member in current {
            if !room.members.contains(&member.bot_name) {
                self.store
                    .remove_group_member(&group.id, &member.bot_name)
                    .await?;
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

    /// Read a message back as the plugin's vocabulary.
    ///
    /// A row written by the group chat tool carries no `ChatMessage` payload;
    /// its columns are enough to reconstruct the conversation entry, so both
    /// writers share one transcript without either losing its own view.
    ///
    /// The room a message belongs to is the room the reader asked for: the
    /// group id is an address, not a name.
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

    async fn write_message(&self, message: &ChatMessage) -> Result<()> {
        let (group_id, store) = match message.room_name.as_deref() {
            Some(room) => {
                let (group_id, store) = self.room_scope(room).await?;
                (Some(group_id), store)
            }
            None => (None, self.store.clone()),
        };
        store
            .insert_owner_message(&Self::message_row(message, group_id.as_deref()))
            .await?;
        Ok(())
    }

    async fn write_activity(&self, activity: &RoomActivity) -> Result<()> {
        let (group_id, _) = self.room_scope(&activity.room_name).await?;
        let row = GroupActivityRow {
            id: activity.id.clone(),
            group_id,
            bot_name: activity.actor.clone(),
            kind: activity.activity_type.clone(),
            message: Some(activity.summary.clone()),
            payload: serde_json::to_string(&activity.payload).unwrap_or_else(|_| "{}".into()),
            created_at: activity.timestamp.to_rfc3339(),
        };
        self.store.insert_group_activity(&row).await
    }

    /// Seed the standard starter group rooms shown in Alpha (e.g. merge-src, merge-dst, general).
    pub async fn ensure_seed_rooms(&self) -> Result<()> {
        self.migrate_once().await?;
        let groups = self
            .store
            .list_groups_for_owner(self.store.owner_id(), 1)
            .await?;
        if !groups.is_empty() {
            return Ok(());
        }
        let rooms = [
            GroupRoom::new("merge-src", vec!["phoenix".into(), "coder".into()]),
            GroupRoom::new("merge-dst", vec!["phoenix".into(), "reviewer".into()]),
            GroupRoom::new(
                "general",
                vec![
                    "phoenix".into(),
                    "coder".into(),
                    "researcher".into(),
                    "reviewer".into(),
                ],
            ),
        ];
        for room in &rooms {
            self.write_room(room).await?;
        }

        let mut welcome = ChatMessage::new(
            "msg-init-1",
            "phoenix",
            "Welcome to the #merge-src room. Source workspace branches are ready for inspection.",
            "discussion",
        )
        .in_room("merge-src");
        welcome.read = Some(true);
        let mut review = ChatMessage::new(
            "msg-init-2",
            "coder",
            "Reviewing latest patch sets and dependency trees.",
            "action",
        )
        .in_room("merge-src");
        review.read = Some(true);
        let mut target = ChatMessage::new(
            "msg-init-3",
            "phoenix",
            "Target merge destination channel initialized. All verified changes land here.",
            "update",
        )
        .in_room("merge-dst");
        target.read = Some(true);
        for message in [welcome, review, target] {
            self.write_message(&message).await?;
        }
        Ok(())
    }
}

#[async_trait]
impl MessagesPluginRepository for SurrealMessagesStore {
    async fn list_rooms(&self) -> Result<Vec<GroupRoom>> {
        self.ensure_seed_rooms().await?;
        let mut groups = self
            .store
            .list_groups_for_owner(self.store.owner_id(), 10_000)
            .await?;
        // A room no owner claims is still a room the operator can see: the
        // host's group surface creates them that way.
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
        self.ensure_seed_rooms().await?;
        match self.room_group(name).await? {
            Some(group) => Ok(Some(self.room_from_group(&group).await?)),
            None => Ok(None),
        }
    }

    async fn save_room(&self, room: &GroupRoom) -> Result<()> {
        self.migrate_once().await?;
        self.write_room(room).await?;
        Ok(())
    }

    async fn delete_room(&self, name: &str) -> Result<bool> {
        self.migrate_once().await?;
        // The room is the group, and the group's transcript is addressed to it.
        // Deleting the room therefore deletes the transcript with it, which is
        // what the group graph has always done to a deleted room.
        match self.room_group(name).await? {
            Some(group) => self.store.delete_group(&group.id).await,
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
        self.write_message(message).await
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
            // A swarm post is addressed to a swarm, not a person, and must not
            // become a direct-message thread.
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
            // A direct message has no room; keep the one address a DM can have.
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
        let members = self.store.list_group_members(&group.id).await?;
        Ok(members
            .into_iter()
            .filter(|member| member.state == "active")
            .map(|member| {
                let mut presence = MemberPresence::new(member.bot_name);
                presence.status = crate::domain::PresenceState::Active;
                presence
            })
            .collect())
    }

    async fn log_activity(&self, activity: &RoomActivity) -> Result<()> {
        self.migrate_once().await?;
        self.write_activity(activity).await
    }

    async fn list_activity(&self, room: &str, limit: usize) -> Result<Vec<RoomActivity>> {
        self.migrate_once().await?;
        let (group_id, _) = self.room_scope(room).await?;
        let rows = self
            .store
            .list_group_activity(&group_id, None, limit)
            .await?;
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
