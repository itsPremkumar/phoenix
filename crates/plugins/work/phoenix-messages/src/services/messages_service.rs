use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::domain::{
    ChatMessage, DmThread, ForwardedFrom, GroupRoom, MemberPresence, MentionPlan, RoomActivity,
    RoomStatus, RoomTranscript, SystemNotice, MAX_SHARE_ALL_TARGETS,
};
use crate::storage::MessagesPluginRepository;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostMessageParams {
    pub sender: String,
    pub content: String,
    pub intent: Option<String>,
    pub reply_to: Option<String>,
    /// Optional client retry key. The same key in the same room from the same
    /// sender addresses the same source message, so a retried request cannot
    /// start a second run.
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

pub type MentionHandler = Arc<dyn Fn(MentionDispatch) + Send + Sync>;

/// Everything a mention handler needs to answer one mention.
///
/// `repository` is already scoped to the room owner, so a reply admitted
/// through it lands in the right tenant ledger.
#[derive(Clone)]
pub struct MentionDispatch {
    pub repository: Arc<dyn MessagesPluginRepository>,
    pub room: String,
    pub sender: String,
    pub bot: String,
    pub content: String,
    /// Id of the message that carried the mention; part of the reply
    /// admission key.
    pub message_id: String,
}

pub struct MessagesService {
    repository: Arc<dyn MessagesPluginRepository>,
    mention_handler: Option<MentionHandler>,
}

impl MessagesService {
    pub fn new(repository: Arc<dyn MessagesPluginRepository>) -> Self {
        Self {
            repository,
            mention_handler: None,
        }
    }

    pub fn with_mention_handler(mut self, handler: MentionHandler) -> Self {
        self.mention_handler = Some(handler);
        self
    }

    /// A view of this service bound to one owner's repository.
    pub fn scoped_to(&self, owner_id: &str) -> Arc<Self> {
        Arc::new(Self {
            repository: self.repository.scoped_to(owner_id),
            mention_handler: self.mention_handler.clone(),
        })
    }

    pub async fn list_rooms(&self) -> Result<Vec<GroupRoom>> {
        self.repository.list_rooms().await
    }

    pub async fn get_room(&self, name: &str) -> Result<GroupRoom> {
        self.repository
            .get_room(name)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "GroupRoom".into(),
                id: name.to_string(),
            })
    }

    pub async fn create_room(&self, name: &str, members: Vec<String>) -> Result<GroupRoom> {
        let room = GroupRoom::new(name, members);
        // Insert-only: a duplicate name conflicts instead of rewriting the
        // existing room's status or membership.
        self.repository.create_room(&room).await?;

        let act = RoomActivity::new(
            name,
            "room_created",
            "operator",
            format!("Room #{name} created"),
        );
        if let Err(error) = self.repository.log_activity(&act).await {
            tracing::warn!(%error, room = name, "failed to record room creation activity");
        }

        Ok(room)
    }

    pub async fn delete_room(&self, name: &str) -> Result<bool> {
        self.repository.delete_room(name).await
    }

    pub async fn list_messages(&self, room: &str, limit: usize) -> Result<Vec<ChatMessage>> {
        Ok(self.room_transcript(room, limit).await?.messages)
    }

    /// The room read split into chat messages and compact system notices.
    pub async fn room_transcript(&self, room: &str, limit: usize) -> Result<RoomTranscript> {
        let rows = self.repository.list_room_messages(room, limit).await?;
        Ok(RoomTranscript::partition(rows))
    }

    /// The room's system notices (ACKs, pause notices, turn failures).
    pub async fn list_notices(&self, room: &str, limit: usize) -> Result<Vec<SystemNotice>> {
        Ok(self.room_transcript(room, limit).await?.notices)
    }

    /// Resolution preview for a message's mentions: who would answer, which
    /// roles resolve (and to whom), and what named nobody.
    pub async fn preview_mentions(
        &self,
        room: &str,
        sender: &str,
        content: &str,
    ) -> Result<MentionPlan> {
        let room_view = self.get_room(room).await?;
        Ok(MentionPlan::resolve(
            &room_view.members,
            &room_view.roles,
            sender,
            content,
            MAX_SHARE_ALL_TARGETS,
        ))
    }

    pub async fn post_message(&self, room: &str, params: PostMessageParams) -> Result<ChatMessage> {
        let room_view = self.get_room(room).await?;
        // A retry key addresses one source message: the id is derived, so a
        // repeated request upserts the same row instead of minting a new one.
        let id = match params
            .idempotency_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
        {
            Some(key) => source_message_id(room, &params.sender, key),
            None => format!("msg-{}", uuid::Uuid::new_v4()),
        };
        let intent = params
            .intent
            .clone()
            .unwrap_or_else(|| "discussion".into());
        let mut msg = ChatMessage::new(&id, &params.sender, &params.content, intent).in_room(room);
        if let Some(reply) = params.reply_to.clone() {
            msg = msg.with_reply_to(reply);
        }

        self.repository.save_message(&msg).await?;

        let act = RoomActivity::new(
            room,
            "message_posted",
            &params.sender,
            format!("{} posted to #{room}", params.sender),
        );
        if let Err(error) = self.repository.log_activity(&act).await {
            tracing::warn!(%error, room, "failed to record message activity");
        }

        if let Some(handler) = &self.mention_handler {
            let plan = MentionPlan::resolve(
                &room_view.members,
                &room_view.roles,
                &params.sender,
                &params.content,
                MAX_SHARE_ALL_TARGETS,
            );
            if room_view.status == RoomStatus::Active {
                self.dispatch_mentions(handler, room, &params, &msg.id, &plan.targets)
                    .await?;
            } else if !plan.targets.is_empty() {
                self.post_pause_notice(room, &msg.id, &room_view.status)
                    .await?;
            }
        }

        Ok(msg)
    }

    /// Invoke the mention handler once per resolved target.
    ///
    /// A target whose reply admission already holds a durable claim is a
    /// replayed mention (retry or reconnect): it is not run again.
    async fn dispatch_mentions(
        &self,
        handler: &MentionHandler,
        room: &str,
        params: &PostMessageParams,
        message_id: &str,
        targets: &[String],
    ) -> Result<()> {
        for bot in targets {
            if self
                .repository
                .bot_reply_admitted(room, message_id, bot)
                .await?
            {
                tracing::debug!(
                    room,
                    bot = %bot,
                    source = %message_id,
                    "the mention was already answered; not starting a second run"
                );
                continue;
            }
            handler(MentionDispatch {
                repository: self.repository.clone(),
                room: room.to_string(),
                sender: params.sender.clone(),
                bot: bot.clone(),
                content: params.content.clone(),
                message_id: message_id.to_string(),
            });
        }
        Ok(())
    }

    /// Say out loud that a non-active room takes no bot work. The notice id is
    /// derived from the source message, so a replay upserts one notice.
    async fn post_pause_notice(
        &self,
        room: &str,
        source_id: &str,
        status: &RoomStatus,
    ) -> Result<()> {
        let notice = ChatMessage::new(
            format!("notice-paused-{source_id}"),
            "system",
            format!(
                "No bot work will run in #{room}: the room is {}.",
                status.as_str()
            ),
            "system_notice",
        )
        .in_room(room);
        self.repository.save_message(&notice).await
    }

    pub async fn edit_message(
        &self,
        room: &str,
        message_id: &str,
        new_content: &str,
    ) -> Result<ChatMessage> {
        let mut msg = self
            .repository
            .get_message(room, message_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "ChatMessage".into(),
                id: message_id.to_string(),
            })?;

        msg.edit(new_content);
        self.repository.save_message(&msg).await?;
        Ok(msg)
    }

    pub async fn delete_message(&self, room: &str, message_id: &str) -> Result<bool> {
        self.repository.delete_message(room, message_id).await
    }

    pub async fn react_to_message(
        &self,
        room: &str,
        message_id: &str,
        actor: &str,
        emoji: &str,
    ) -> Result<ChatMessage> {
        let mut msg = self
            .repository
            .get_message(room, message_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "ChatMessage".into(),
                id: message_id.to_string(),
            })?;

        msg.toggle_reaction(actor, emoji);
        self.repository.save_message(&msg).await?;
        Ok(msg)
    }

    pub async fn forward_message(
        &self,
        source_room: &str,
        message_id: &str,
        target_room: &str,
        sender: &str,
        override_content: Option<String>,
    ) -> Result<ChatMessage> {
        let source_msg = self
            .repository
            .get_message(source_room, message_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "ChatMessage".into(),
                id: message_id.to_string(),
            })?;

        let new_id = format!("msg-{}", uuid::Uuid::new_v4());
        let content = override_content.unwrap_or(source_msg.content);
        let mut new_msg =
            ChatMessage::new(&new_id, sender, content, "forward").in_room(target_room);
        new_msg.forwarded_from = Some(ForwardedFrom {
            room: source_room.to_string(),
            sender: source_msg.sender,
        });

        self.repository.save_message(&new_msg).await?;

        let act = RoomActivity::new(
            target_room,
            "message_forwarded",
            sender,
            format!("Forwarded message from #{source_room} to #{target_room}"),
        );
        if let Err(error) = self.repository.log_activity(&act).await {
            tracing::warn!(%error, room = target_room, "failed to record forwarded message activity");
        }

        Ok(new_msg)
    }

    pub async fn pin_message(
        &self,
        room: &str,
        message_id: &str,
        pinned: bool,
    ) -> Result<ChatMessage> {
        let mut msg = self
            .repository
            .get_message(room, message_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "ChatMessage".into(),
                id: message_id.to_string(),
            })?;

        msg.pinned = pinned;
        self.repository.save_message(&msg).await?;
        Ok(msg)
    }

    pub async fn list_dm_threads(&self, participant: &str) -> Result<Vec<DmThread>> {
        self.repository.list_dm_threads(participant).await
    }

    pub async fn post_dm(
        &self,
        sender: &str,
        recipient: &str,
        content: &str,
    ) -> Result<ChatMessage> {
        let id = format!("dm-msg-{}", uuid::Uuid::new_v4());
        let mut msg = ChatMessage::new(&id, sender, content, "direct").to_recipient(recipient);
        msg.read = Some(false);

        self.repository.save_dm_message(&msg).await?;
        Ok(msg)
    }

    pub async fn list_presence(&self, room: &str) -> Result<Vec<MemberPresence>> {
        self.repository.list_presence(room).await
    }

    pub async fn list_activity(&self, room: &str, limit: usize) -> Result<Vec<RoomActivity>> {
        self.repository.list_activity(room, limit).await
    }
}

/// Deterministic source message id for one `(room, sender, retry key)`: a
/// retried request addresses the row it already wrote.
fn source_message_id(room: &str, sender: &str, key: &str) -> String {
    let seed = format!(
        "messages:source:{}:{}:{}",
        room.trim(),
        sender.trim(),
        key.trim()
    );
    let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, seed.as_bytes());
    format!("msg-{}", id.simple())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retry_key_addresses_one_source_message() {
        let first = source_message_id("general", "operator", "retry-1");
        assert_eq!(first, source_message_id("general", "operator", "retry-1"));
        assert_eq!(first, source_message_id(" general ", " operator ", " retry-1 "));
        assert_ne!(first, source_message_id("general", "operator", "retry-2"));
        assert_ne!(first, source_message_id("other", "operator", "retry-1"));
        assert_ne!(first, source_message_id("general", "alice", "retry-1"));
        assert!(first.starts_with("msg-"));
    }
}
