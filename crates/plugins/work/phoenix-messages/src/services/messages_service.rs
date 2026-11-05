//! Business service for Messages and Multi-Agent Chat.

use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::domain::{
    ChatMessage, DmThread, ForwardedFrom, GroupRoom, MemberPresence, RoomActivity,
};
use crate::storage::MessagesPluginRepository;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostMessageParams {
    pub sender: String,
    pub content: String,
    pub intent: Option<String>,
    pub reply_to: Option<String>,
}

pub type MentionHandler = Arc<dyn Fn(&str, &str, &str, &str) + Send + Sync>;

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
        self.repository.save_room(&room).await?;

        let act = RoomActivity::new(
            name,
            "room_created",
            "operator",
            format!("Room #{name} created"),
        );
        let _ = self.repository.log_activity(&act).await;

        Ok(room)
    }

    pub async fn delete_room(&self, name: &str) -> Result<bool> {
        self.repository.delete_room(name).await
    }

    pub async fn list_messages(&self, room: &str, limit: usize) -> Result<Vec<ChatMessage>> {
        self.repository.list_room_messages(room, limit).await
    }

    pub async fn post_message(&self, room: &str, params: PostMessageParams) -> Result<ChatMessage> {
        self.get_room(room).await?;
        let id = format!("msg-{}", uuid::Uuid::new_v4());
        let intent = params.intent.unwrap_or_else(|| "discussion".into());
        let mut msg = ChatMessage::new(&id, &params.sender, &params.content, intent).in_room(room);
        if let Some(reply) = params.reply_to {
            msg = msg.with_reply_to(reply);
        }

        self.repository.save_message(&msg).await?;

        let act = RoomActivity::new(
            room,
            "message_posted",
            &params.sender,
            format!("{} posted to #{room}", params.sender),
        );
        let _ = self.repository.log_activity(&act).await;

        if let Some(handler) = &self.mention_handler {
            for word in params.content.split_whitespace() {
                if let Some(mention) = word.strip_prefix('@') {
                    let clean = mention
                        .trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
                    if !clean.is_empty() {
                        handler(room, &params.sender, clean, &params.content);
                    }
                }
            }
        }

        Ok(msg)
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
        let _ = self.repository.log_activity(&act).await;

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
