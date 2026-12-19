use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

use crate::domain::{ChatMessage, DmThread, GroupRoom, MemberPresence, RoomActivity};

#[async_trait]
pub trait MessagesPluginRepository: Send + Sync {
    /// Return a view of this repository scoped to one owner.
    ///
    /// HTTP handlers resolve the caller's owner from the authenticated
    /// `Principal` and must call every room operation through the scoped view,
    /// so a tenant can never read or write another owner's room.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn MessagesPluginRepository>;

    async fn list_rooms(&self) -> Result<Vec<GroupRoom>>;
    async fn get_room(&self, name: &str) -> Result<Option<GroupRoom>>;
    /// Insert a new room for this owner.
    ///
    /// Fails with `Conflict` when a room with that name already exists. A
    /// create never updates the existing room: neither its status nor its
    /// membership may change because a duplicate create arrived.
    async fn create_room(&self, room: &GroupRoom) -> Result<()>;
    async fn delete_room(&self, name: &str) -> Result<bool>;

    async fn list_room_messages(&self, room: &str, limit: usize) -> Result<Vec<ChatMessage>>;
    async fn get_message(&self, room: &str, message_id: &str) -> Result<Option<ChatMessage>>;
    async fn save_message(&self, message: &ChatMessage) -> Result<()>;
    async fn delete_message(&self, room: &str, message_id: &str) -> Result<bool>;

    /// Persist one bot reply for `(room, source message, bot target)` at most
    /// once. Returns the stored reply on the first admission and `None` when
    /// the same admission is replayed.
    ///
    /// The ledger key is written before the reply message: a crash in between
    /// loses one reply (retryable) but can never produce a duplicate. The
    /// reply id is derived from the admission, so even a lost claim race
    /// upserts the same row.
    async fn admit_room_bot_reply(
        &self,
        room: &str,
        source_message_id: &str,
        bot_target: &str,
        message: ChatMessage,
    ) -> Result<Option<ChatMessage>>;

    /// Whether a reply for `(room, source message, bot target)` was already
    /// admitted. A retried or reconnected mention checks this before starting
    /// another run.
    async fn bot_reply_admitted(
        &self,
        room: &str,
        source_message_id: &str,
        bot_target: &str,
    ) -> Result<bool>;

    async fn list_dm_threads(&self, participant: &str) -> Result<Vec<DmThread>>;
    async fn save_dm_message(&self, message: &ChatMessage) -> Result<()>;

    async fn list_presence(&self, room: &str) -> Result<Vec<MemberPresence>>;
    async fn log_activity(&self, activity: &RoomActivity) -> Result<()>;
    async fn list_activity(&self, room: &str, limit: usize) -> Result<Vec<RoomActivity>>;
}
