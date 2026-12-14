use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::Result;
use phoenix_storage_surrealdb::{
    AgentMessageRepository, AgentMessageRow, GroupActivityRow, GroupGraphRepository, GroupRow,
    Store,
};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::repository::MessagesPluginRepository;
use crate::domain::{
    BotReplyAdmission, ChatMessage, DmThread, GroupRoom, MemberPresence, RoomActivity, RoomMode,
    RoomStatus,
};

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
                    self.write_room_in(store, &room).await?;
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

    async fn write_room_in(&self, store: &Store, room: &GroupRoom) -> Result<GroupRow> {
        let owner = store.owner_id();
        let existing = Self::room_group_in(store, &room.name).await?;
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
        for member in current {
            if !room.members.contains(&member.bot_name) {
                store.remove_group_member(&group.id, &member.bot_name).await?;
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

    /// Writes the one reply admitted for `admission`, if the ledger has not
    /// already admitted it. The caller holds the in-process claim for
    /// `ledger_key`.
    async fn admit_claimed_reply(
        &self,
        store: &Store,
        admission: &BotReplyAdmission,
        ledger_key: &str,
        message: &mut ChatMessage,
    ) -> Result<Option<ChatMessage>> {
        if store.kv_get(ledger_key).await?.is_some() {
            return Ok(None);
        }
        message.id = admission.reply_id();
        // Persist the key before the reply, as the brief requires. A crash
        // between the two steps leaves the admission claimed but unanswered:
        // the retry is refused instead of duplicating the reply, and the
        // deterministic reply id means a manual replay writes the same row.
        store.kv_set(ledger_key, &message.id).await?;
        if let Err(error) = self.write_message_in(store, message).await {
            // Only the claim holder can have written this key; delete it only
            // while it still holds this reply's id.
            if store.kv_get(ledger_key).await?.as_deref() == Some(message.id.as_str()) {
                store.kv_del(ledger_key).await?;
            }
            return Err(error);
        }
        Ok(Some(message.clone()))
    }
}

/// In-process claims for reply admissions.
///
/// The durable ledger is read and then written, so two concurrent admissions
/// could both pass the read. This exclusive claim closes that race inside the
/// server process - the only process that runs the reply paths. The durable
/// ledger plus the deterministic reply id then make replays idempotent across
/// restarts.
fn admission_claims() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static CLAIMS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    CLAIMS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// Claims `key`. False when another task in this process already holds it.
fn claim_admission(key: &str) -> bool {
    let mut claims = admission_claims()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    claims.insert(key.to_owned())
}

fn release_admission(key: &str) {
    let mut claims = admission_claims()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    claims.remove(key);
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

    async fn save_room(&self, room: &GroupRoom) -> Result<()> {
        self.migrate_once().await?;
        self.write_room_in(&self.store, room).await?;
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
        mut message: ChatMessage,
    ) -> Result<Option<ChatMessage>> {
        self.migrate_once().await?;
        let (group_id, store) = self.room_scope(room).await?;
        let admission = BotReplyAdmission::new(group_id, source_message_id, bot_target);
        let ledger_key = admission.ledger_key();
        // The ledger read in `admit_claimed_reply` is not atomic, so the
        // in-process claim is what makes check-and-write exclusive.
        if !claim_admission(&ledger_key) {
            return Ok(None);
        }
        let admitted = self
            .admit_claimed_reply(&store, &admission, &ledger_key, &mut message)
            .await;
        release_admission(&ledger_key);
        admitted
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
        self.write_activity_in(&self.store, activity).await
    }

    async fn list_activity(&self, room: &str, limit: usize) -> Result<Vec<RoomActivity>> {
        self.migrate_once().await?;
        let (group_id, store) = self.room_scope(room).await?;
        let rows = store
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
