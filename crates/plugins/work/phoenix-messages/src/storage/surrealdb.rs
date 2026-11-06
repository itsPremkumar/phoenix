//! SurrealDB storage adapter for Messages and Group Rooms.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::Store;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::MessagesPluginRepository;
use crate::domain::{ChatMessage, DmThread, GroupRoom, MemberPresence, RoomActivity};

pub struct SurrealMessagesStore {
    store: Store,
    rooms: Arc<RwLock<Vec<GroupRoom>>>,
    messages: Arc<RwLock<Vec<ChatMessage>>>,
    dm_messages: Arc<RwLock<Vec<ChatMessage>>>,
    activities: Arc<RwLock<Vec<RoomActivity>>>,
    hydrated: std::sync::atomic::AtomicBool,
    hydrate_lock: tokio::sync::Mutex<()>,
}

impl SurrealMessagesStore {
    const ROOMS_KEY: &'static str = "plugin.messages.rooms.v1";
    const MESSAGES_KEY: &'static str = "plugin.messages.messages.v1";
    const DM_KEY: &'static str = "plugin.messages.dms.v1";
    const ACTIVITY_KEY: &'static str = "plugin.messages.activity.v1";

    pub fn new(store: Store) -> Self {
        Self {
            store,
            rooms: Arc::new(RwLock::new(Vec::new())),
            messages: Arc::new(RwLock::new(Vec::new())),
            dm_messages: Arc::new(RwLock::new(Vec::new())),
            activities: Arc::new(RwLock::new(Vec::new())),
            hydrated: std::sync::atomic::AtomicBool::new(false),
            hydrate_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Load the persisted collections once. The vectors are a cache; the
    /// primary store is the source of truth.
    pub async fn hydrate(&self) -> Result<()> {
        use std::sync::atomic::Ordering;
        if self.hydrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.hydrate_lock.lock().await;
        if self.hydrated.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::ROOMS_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<GroupRoom>>(&raw) {
                *self.rooms.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::MESSAGES_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<ChatMessage>>(&raw) {
                *self.messages.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::DM_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<ChatMessage>>(&raw) {
                *self.dm_messages.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::ACTIVITY_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<RoomActivity>>(&raw) {
                *self.activities.write().await = parsed;
            }
        }
        self.hydrated.store(true, Ordering::Release);
        Ok(())
    }

    async fn flush_rooms(&self, rooms: &[GroupRoom]) {
        if let Ok(serialized) = serde_json::to_string(rooms) {
            let _ = self.store.kv_set(Self::ROOMS_KEY, &serialized).await;
        }
    }

    async fn flush_messages(&self, messages: &[ChatMessage]) {
        if let Ok(serialized) = serde_json::to_string(messages) {
            let _ = self.store.kv_set(Self::MESSAGES_KEY, &serialized).await;
        }
    }

    async fn flush_dms(&self, messages: &[ChatMessage]) {
        if let Ok(serialized) = serde_json::to_string(messages) {
            let _ = self.store.kv_set(Self::DM_KEY, &serialized).await;
        }
    }

    async fn flush_activity(&self, activity: &[RoomActivity]) {
        if let Ok(serialized) = serde_json::to_string(activity) {
            let _ = self.store.kv_set(Self::ACTIVITY_KEY, &serialized).await;
        }
    }

    /// Seed the standard starter group rooms shown in Alpha (e.g. merge-src, merge-dst, general).
    pub async fn ensure_seed_rooms(&self) -> Result<()> {
        self.hydrate().await?;
        let mut rooms = self.rooms.write().await;
        if rooms.is_empty() {
            let r1 = GroupRoom::new("merge-src", vec!["phoenix".into(), "coder".into()]);
            let r2 = GroupRoom::new("merge-dst", vec!["phoenix".into(), "reviewer".into()]);
            let r3 = GroupRoom::new(
                "general",
                vec![
                    "phoenix".into(),
                    "coder".into(),
                    "researcher".into(),
                    "reviewer".into(),
                ],
            );

            rooms.extend([r1, r2, r3]);

            let mut msgs = self.messages.write().await;
            let mut m1 = ChatMessage::new(
                "msg-init-1",
                "phoenix",
                "Welcome to the #merge-src room. Source workspace branches are ready for inspection.",
                "discussion",
            ).in_room("merge-src");
            m1.read = Some(true);

            let mut m2 = ChatMessage::new(
                "msg-init-2",
                "coder",
                "Reviewing latest patch sets and dependency trees.",
                "action",
            )
            .in_room("merge-src");
            m2.read = Some(true);

            let mut m3 = ChatMessage::new(
                "msg-init-3",
                "phoenix",
                "Target merge destination channel initialized. All verified changes land here.",
                "update",
            )
            .in_room("merge-dst");
            m3.read = Some(true);

            msgs.extend([m1, m2, m3]);
        }
        Ok(())
    }
}

#[async_trait]
impl MessagesPluginRepository for SurrealMessagesStore {
    async fn list_rooms(&self) -> Result<Vec<GroupRoom>> {
        self.ensure_seed_rooms().await?;
        let rooms = self.rooms.read().await;
        Ok(rooms.clone())
    }

    async fn get_room(&self, name: &str) -> Result<Option<GroupRoom>> {
        self.ensure_seed_rooms().await?;
        let rooms = self.rooms.read().await;
        Ok(rooms.iter().find(|r| r.name == name).cloned())
    }

    async fn save_room(&self, room: &GroupRoom) -> Result<()> {
        self.hydrate().await?;
        let snapshot = {
            let mut rooms = self.rooms.write().await;
            if let Some(idx) = rooms.iter().position(|r| r.name == room.name) {
                rooms[idx] = room.clone();
            } else {
                rooms.push(room.clone());
            }
            rooms.clone()
        };
        self.flush_rooms(&snapshot).await;
        Ok(())
    }

    async fn delete_room(&self, name: &str) -> Result<bool> {
        self.hydrate().await?;
        let (removed, snapshot) = {
            let mut rooms = self.rooms.write().await;
            let prev_len = rooms.len();
            rooms.retain(|r| r.name != name);
            (rooms.len() < prev_len, rooms.clone())
        };
        self.flush_rooms(&snapshot).await;
        Ok(removed)
    }

    async fn list_room_messages(&self, room: &str, limit: usize) -> Result<Vec<ChatMessage>> {
        self.ensure_seed_rooms().await?;
        let msgs = self.messages.read().await;
        Ok(msgs
            .iter()
            .filter(|m| m.room_name.as_deref() == Some(room))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn get_message(&self, room: &str, message_id: &str) -> Result<Option<ChatMessage>> {
        self.hydrate().await?;
        let msgs = self.messages.read().await;
        Ok(msgs
            .iter()
            .find(|m| m.room_name.as_deref() == Some(room) && m.id == message_id)
            .cloned())
    }

    async fn save_message(&self, message: &ChatMessage) -> Result<()> {
        self.hydrate().await?;
        let snapshot = {
            let mut msgs = self.messages.write().await;
            if let Some(idx) = msgs.iter().position(|m| m.id == message.id) {
                msgs[idx] = message.clone();
            } else {
                msgs.push(message.clone());
            }
            msgs.clone()
        };
        self.flush_messages(&snapshot).await;
        Ok(())
    }

    async fn delete_message(&self, room: &str, message_id: &str) -> Result<bool> {
        self.hydrate().await?;
        let (found, snapshot) = {
            let mut msgs = self.messages.write().await;
            let found = if let Some(msg) = msgs
                .iter_mut()
                .find(|m| m.room_name.as_deref() == Some(room) && m.id == message_id)
            {
                msg.mark_deleted();
                true
            } else {
                false
            };
            (found, msgs.clone())
        };
        if found {
            self.flush_messages(&snapshot).await;
        }
        Ok(found)
    }

    async fn list_dm_threads(&self, participant: &str) -> Result<Vec<DmThread>> {
        self.hydrate().await?;
        let dms = self.dm_messages.read().await;
        let mut peers = std::collections::BTreeSet::new();
        for msg in dms.iter() {
            if msg.sender == participant {
                if let Some(ref to) = msg.to {
                    peers.insert(to.clone());
                }
            } else if msg.to.as_deref() == Some(participant) {
                peers.insert(msg.sender.clone());
            }
        }

        let mut threads = Vec::new();
        for peer in peers {
            let thread_msgs: Vec<ChatMessage> = dms
                .iter()
                .filter(|m| {
                    (m.sender == participant && m.to.as_deref() == Some(&peer))
                        || (m.sender == peer && m.to.as_deref() == Some(participant))
                })
                .cloned()
                .collect();
            threads.push(DmThread {
                id: format!("dm-{}", peer),
                peer,
                messages: thread_msgs,
            });
        }
        Ok(threads)
    }

    async fn save_dm_message(&self, message: &ChatMessage) -> Result<()> {
        self.hydrate().await?;
        let snapshot = {
            let mut dms = self.dm_messages.write().await;
            dms.push(message.clone());
            dms.clone()
        };
        self.flush_dms(&snapshot).await;
        Ok(())
    }

    async fn list_presence(&self, room: &str) -> Result<Vec<MemberPresence>> {
        let room_opt = self.get_room(room).await?;
        let members = room_opt.map(|r| r.members).unwrap_or_default();
        Ok(members
            .into_iter()
            .map(|bot| MemberPresence::new(bot))
            .collect())
    }

    async fn log_activity(&self, activity: &RoomActivity) -> Result<()> {
        self.hydrate().await?;
        let snapshot = {
            let mut acts = self.activities.write().await;
            acts.insert(0, activity.clone());
            if acts.len() > 1000 {
                acts.truncate(1000);
            }
            acts.clone()
        };
        self.flush_activity(&snapshot).await;
        Ok(())
    }

    async fn list_activity(&self, room: &str, limit: usize) -> Result<Vec<RoomActivity>> {
        self.hydrate().await?;
        let acts = self.activities.read().await;
        Ok(acts
            .iter()
            .filter(|a| a.room_name == room)
            .take(limit)
            .cloned()
            .collect())
    }
}
