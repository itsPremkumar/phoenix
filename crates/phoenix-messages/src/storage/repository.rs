//! Messages storage interface.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::domain::{ChatMessage, DmThread, GroupRoom, MemberPresence, RoomActivity};

#[async_trait]
pub trait MessagesPluginRepository: Send + Sync {
    // Rooms
    async fn list_rooms(&self) -> Result<Vec<GroupRoom>>;
    async fn get_room(&self, name: &str) -> Result<Option<GroupRoom>>;
    async fn save_room(&self, room: &GroupRoom) -> Result<()>;
    async fn delete_room(&self, name: &str) -> Result<bool>;

    // Room messages
    async fn list_room_messages(&self, room: &str, limit: usize) -> Result<Vec<ChatMessage>>;
    async fn get_message(&self, room: &str, message_id: &str) -> Result<Option<ChatMessage>>;
    async fn save_message(&self, message: &ChatMessage) -> Result<()>;
    async fn delete_message(&self, room: &str, message_id: &str) -> Result<bool>;

    // Direct Messages
    async fn list_dm_threads(&self, participant: &str) -> Result<Vec<DmThread>>;
    async fn save_dm_message(&self, message: &ChatMessage) -> Result<()>;

    // Presence & Activity
    async fn list_presence(&self, room: &str) -> Result<Vec<MemberPresence>>;
    async fn log_activity(&self, activity: &RoomActivity) -> Result<()>;
    async fn list_activity(&self, room: &str, limit: usize) -> Result<Vec<RoomActivity>>;
}
