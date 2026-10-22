//! The platform adapter interface.
//!
//! A *platform* is somewhere the agent can be reached: Telegram, Discord, a webhook, a
//! terminal. The adapter is the thing that knows how to talk to one.
//!
//! The interface is deliberately small. Everything a platform does that is not "send a
//! message" is an *interaction* — a question, an approval, a choice — and all of them are
//! expressed in the same three shapes, so the agent handles one thing rather than
//! twenty-eight.
//!
//! ```text
//! trait PlatformAdapter {
//!     fn connect(&self) -> Result<()>;
//!     fn disconnect(&self) -> Result<()>;
//!     fn send(&self, chat_id: &str, message: &OutboundMessage) -> Result<SendResult>;
//!     fn send_interaction(&self, chat_id: &str, interaction: &Interaction) -> Result<SendResult>;
//!     fn chat_info(&self, chat_id: &str) -> Result<ChatInfo>;
//! }
//! ```
//!
//! A platform that cannot do an interaction says so rather than pretending: the agent then
//! falls back to plain text, which is worse but not a lie.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A platform failure.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlatformError {
    #[error("the platform is not available: {0}")]
    Unavailable(String),
    #[error("the platform is not connected")]
    NotConnected,
    #[error("the chat `{0}` is unknown")]
    UnknownChat(String),
    #[error("the platform refused the message: {0}")]
    Refused(String),
    #[error("the platform does not support {0}")]
    Unsupported(&'static str),
    #[error("the platform failed: {0}")]
    Failed(String),
}

/// A message the agent sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboundMessage {
    /// The message's text.
    pub text: String,
    /// A reply to this message id, when the platform threads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// The message is a status note rather than an answer.
    #[serde(default)]
    pub ephemeral: bool,
}

impl OutboundMessage {
    /// A plain message.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            reply_to: None,
            ephemeral: false,
        }
    }

    /// A status note: the platform may show it briefly or not at all.
    pub fn ephemeral(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            reply_to: None,
            ephemeral: true,
        }
    }
}

/// The result of sending a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendResult {
    /// The platform's id for the sent message.
    pub message_id: String,
    /// The message was delivered.
    pub delivered: bool,
}

/// A question the agent asks the user.
///
/// Every interaction is one of three shapes, so the agent's handling of them is one code
/// path rather than one per platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Interaction {
    /// A question with optional choices.
    Question {
        /// The question's text.
        text: String,
        /// The choices, when the answer is one of a few.
        #[serde(default)]
        options: Vec<String>,
    },
    /// An approval request.
    Approval {
        /// What is being approved.
        text: String,
        /// The identifier the answer refers to.
        call_id: String,
    },
    /// A choice between a few options.
    Choice {
        /// The question's text.
        text: String,
        /// The options.
        options: Vec<String>,
    },
}

impl Interaction {
    /// The interaction's text.
    pub fn text(&self) -> &str {
        match self {
            Interaction::Question { text, .. }
            | Interaction::Approval { text, .. }
            | Interaction::Choice { text, .. } => text,
        }
    }

    /// The options, when the interaction has any.
    pub fn options(&self) -> &[String] {
        match self {
            Interaction::Question { options, .. } | Interaction::Choice { options, .. } => options,
            Interaction::Approval { .. } => &[],
        }
    }
}

/// Who the agent is talking to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatInfo {
    /// The platform's id for the chat.
    pub chat_id: String,
    /// The chat's name.
    pub name: String,
    /// The chat's kind: `direct`, `group` or `channel`.
    pub chat_type: String,
    /// The platform's user id, when the platform has one.
    pub user_id: Option<String>,
}

/// A platform the agent can be reached on.
pub trait PlatformAdapter: Send + Sync {
    /// The platform's name.
    fn name(&self) -> &str;

    /// Connect to the platform.
    fn connect(&self) -> Result<(), PlatformError>;

    /// Disconnect from the platform.
    fn disconnect(&self) -> Result<(), PlatformError>;

    /// Send a message.
    fn send(&self, chat_id: &str, message: &OutboundMessage) -> Result<SendResult, PlatformError>;

    /// Send an interaction.
    ///
    /// A platform that cannot render an interaction says so; the agent then falls back to
    /// plain text, which says the same thing in a worse shape.
    fn send_interaction(
        &self,
        _chat_id: &str,
        _interaction: &Interaction,
    ) -> Result<SendResult, PlatformError> {
        Err(PlatformError::Unsupported("interactions"))
    }

    /// Who the agent is talking to.
    fn chat_info(&self, chat_id: &str) -> Result<ChatInfo, PlatformError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// An adapter that records what it was asked to do.
    struct RecordingAdapter {
        sent: Mutex<Vec<(String, OutboundMessage)>>,
        interactions: Mutex<Vec<(String, Interaction)>>,
        connected: Mutex<bool>,
        supports_interactions: bool,
    }

    impl RecordingAdapter {
        fn new(supports_interactions: bool) -> Self {
            Self {
                sent: Mutex::new(Vec::new()),
                interactions: Mutex::new(Vec::new()),
                connected: Mutex::new(false),
                supports_interactions,
            }
        }
    }

    impl PlatformAdapter for RecordingAdapter {
        fn name(&self) -> &str {
            "recording"
        }

        fn connect(&self) -> Result<(), PlatformError> {
            *self.connected.lock().unwrap() = true;
            Ok(())
        }

        fn disconnect(&self) -> Result<(), PlatformError> {
            *self.connected.lock().unwrap() = false;
            Ok(())
        }

        fn send(
            &self,
            chat_id: &str,
            message: &OutboundMessage,
        ) -> Result<SendResult, PlatformError> {
            if !*self.connected.lock().unwrap() {
                return Err(PlatformError::NotConnected);
            }
            self.sent
                .lock()
                .unwrap()
                .push((chat_id.to_string(), message.clone()));
            Ok(SendResult {
                message_id: "m-1".into(),
                delivered: true,
            })
        }

        fn send_interaction(
            &self,
            chat_id: &str,
            interaction: &Interaction,
        ) -> Result<SendResult, PlatformError> {
            if !self.supports_interactions {
                return Err(PlatformError::Unsupported("interactions"));
            }
            self.interactions
                .lock()
                .unwrap()
                .push((chat_id.to_string(), interaction.clone()));
            Ok(SendResult {
                message_id: "i-1".into(),
                delivered: true,
            })
        }

        fn chat_info(&self, chat_id: &str) -> Result<ChatInfo, PlatformError> {
            if chat_id == "unknown" {
                return Err(PlatformError::UnknownChat(chat_id.to_string()));
            }
            Ok(ChatInfo {
                chat_id: chat_id.to_string(),
                name: "A chat".into(),
                chat_type: "direct".into(),
                user_id: Some("u-1".into()),
            })
        }
    }

    #[test]
    fn a_message_is_delivered_to_a_connected_platform() {
        let adapter = RecordingAdapter::new(true);
        adapter.connect().unwrap();
        let result = adapter
            .send("chat-1", &OutboundMessage::text("hello"))
            .unwrap();
        assert!(result.delivered);
        assert_eq!(adapter.sent.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_disconnected_platform_refuses_a_message() {
        let adapter = RecordingAdapter::new(true);
        let error = adapter
            .send("chat-1", &OutboundMessage::text("hello"))
            .unwrap_err();
        assert_eq!(error, PlatformError::NotConnected);
    }

    #[test]
    fn an_interaction_is_sent_when_the_platform_supports_it() {
        let adapter = RecordingAdapter::new(true);
        adapter.connect().unwrap();
        let interaction = Interaction::Question {
            text: "Which database?".into(),
            options: vec!["postgres".into()],
        };
        adapter.send_interaction("chat-1", &interaction).unwrap();
        assert_eq!(adapter.interactions.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_platform_that_cannot_render_an_interaction_says_so() {
        let adapter = RecordingAdapter::new(false);
        adapter.connect().unwrap();
        let error = adapter
            .send_interaction(
                "chat-1",
                &Interaction::Question {
                    text: "Which?".into(),
                    options: Vec::new(),
                },
            )
            .unwrap_err();
        assert_eq!(error, PlatformError::Unsupported("interactions"));
    }

    #[test]
    fn the_interaction_shapes_expose_their_text_and_options() {
        let question = Interaction::Question {
            text: "Which database?".into(),
            options: vec!["postgres".into(), "sqlite".into()],
        };
        assert_eq!(question.text(), "Which database?");
        assert_eq!(question.options().len(), 2);

        let approval = Interaction::Approval {
            text: "Allow this command?".into(),
            call_id: "call-1".into(),
        };
        assert_eq!(approval.text(), "Allow this command?");
        assert!(approval.options().is_empty());
    }

    #[test]
    fn an_unknown_chat_is_reported() {
        let adapter = RecordingAdapter::new(true);
        assert_eq!(
            adapter.chat_info("unknown").unwrap_err(),
            PlatformError::UnknownChat("unknown".into())
        );
    }
}
