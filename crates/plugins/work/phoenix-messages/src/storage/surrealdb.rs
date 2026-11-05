//! SurrealDB storage adapter for Messages and Group Rooms.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::Store;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::MessagesPluginRepository;
use crate::domain::{ChatMessage, DmThread, GroupRoom, MemberPresence, RoomActivity};

pub struct SurrealMessagesStore {
    #[allow(dead_code)]
    store: Store,
    rooms: Arc<RwLock<Vec<GroupRoom>>>,
    messages: Arc<RwLock<Vec<ChatMessage>>>,
    dm_messages: Arc<RwLock<Vec<ChatMessage>>>,
    activities: Arc<RwLock<Vec<RoomActivity>>>,
}

impl SurrealMessagesStore {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            rooms: Arc::new(RwLock::new(Vec::new())),
            messages: Arc::new(RwLock::new(Vec::new())),
            dm_messages: Arc::new(RwLock::new(Vec::new())),
            activities: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Seed the standard starter group rooms shown in Alpha (e.g. merge-src, merge-dst, general).
    pub async fn ensure_seed_rooms(&self) -> Result<()> {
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
        let mut rooms = self.rooms.write().await;
        if let Some(idx) = rooms.iter().position(|r| r.name == room.name) {
            rooms[idx] = room.clone();
        } else {
            rooms.push(room.clone());
        }
        Ok(())
    }

    async fn delete_room(&self, name: &str) -> Result<bool> {
        let mut rooms = self.rooms.write().await;
        let prev_len = rooms.len();
        rooms.retain(|r| r.name != name);
        Ok(rooms.len() < prev_len)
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
        let msgs = self.messages.read().await;
        Ok(msgs
            .iter()
            .find(|m| m.room_name.as_deref() == Some(room) && m.id == message_id)
            .cloned())
    }

    async fn save_message(&self, message: &ChatMessage) -> Result<()> {
        let mut msgs = self.messages.write().await;
        if let Some(idx) = msgs.iter().position(|m| m.id == message.id) {
            msgs[idx] = message.clone();
        } else {
            msgs.push(message.clone());
        }
        Ok(())
    }

    async fn delete_message(&self, room: &str, message_id: &str) -> Result<bool> {
        let mut msgs = self.messages.write().await;
        if let Some(msg) = msgs
            .iter_mut()
            .find(|m| m.room_name.as_deref() == Some(room) && m.id == message_id)
        {
            msg.mark_deleted();
            Ok(true)
        } else {
            Ok(false)
        }
    }

    async fn list_dm_threads(&self, participant: &str) -> Result<Vec<DmThread>> {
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
        let mut dms = self.dm_messages.write().await;
        dms.push(message.clone());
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
        let mut acts = self.activities.write().await;
        acts.insert(0, activity.clone());
        if acts.len() > 1000 {
            acts.truncate(1000);
        }
        Ok(())
    }

    async fn list_activity(&self, room: &str, limit: usize) -> Result<Vec<RoomActivity>> {
        let acts = self.activities.read().await;
        Ok(acts
            .iter()
            .filter(|a| a.room_name == room)
            .take(limit)
            .cloned()
            .collect())
    }
}
