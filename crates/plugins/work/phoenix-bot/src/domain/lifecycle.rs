//! The bot's lifecycle: how it is created, what happened to it, and how it is
//! configured.
//!
//! These used to be the host's business. They are the bot's business, so they
//! live here, and the host asks for them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::bot::BotProfile;

/// A request to create a bot.
///
/// The request is a struct rather than a dozen arguments, because the thing
/// being created has a dozen parts and a reader should be able to see them
/// all at once.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewBot {
    /// The bot's stable name.
    pub name: String,
    /// A human-readable label.
    pub display_name: Option<String>,
    /// The specialist role.
    pub role: String,
    /// The bot's soul. When it is absent the role's preset soul is used.
    pub soul: Option<String>,
    /// The model the bot runs on.
    pub model: Option<String>,
    /// The department the bot belongs to.
    pub department: Option<String>,
    /// The capabilities the bot asks for.
    pub capabilities: Vec<String>,
    /// The toolsets the bot asks for.
    pub toolsets: Vec<String>,
    /// The skills the bot asks for.
    pub skills: Vec<String>,
    /// The bot's resource budget.
    pub budget: Option<phoenix_core::Budget>,
    /// How many tasks the bot may hold at once.
    pub max_concurrency: u32,
    /// The bot's metadata.
    pub metadata: Option<serde_json::Value>,
    /// Who asked for the bot.
    pub actor: String,
}

impl NewBot {
    /// The request, checked for the things that would make a bot unusable.
    ///
    /// A bot with no name cannot be addressed. A bot with no role has no
    /// preset, and so no soul and no toolsets until someone says what it is.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a bot must have a name".into());
        }
        if self.role.trim().is_empty() {
            return Err("a bot must have a role".into());
        }
        if self.actor.trim().is_empty() {
            return Err("a bot must have an actor".into());
        }
        if let Some(budget) = self.budget.as_ref() {
            if budget.is_unlimited() {
                return Err("a bot budget must set at least one limit".into());
            }
        }
        Ok(())
    }
}

/// One thing that happened to a bot.
///
/// The bot's history is the record of what was done to it and by whom, and it
/// is durable: a bot that was paused and resumed has to be able to show it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotEvent {
    /// The event's id.
    pub id: String,
    /// What kind of thing happened.
    pub kind: String,
    /// The state the bot was in before.
    pub from_state: Option<String>,
    /// The state the bot is in now.
    pub to_state: Option<String>,
    /// Who did it.
    pub actor: Option<String>,
    /// Why.
    pub message: Option<String>,
    /// The event's payload.
    pub payload: serde_json::Value,
    /// When it happened.
    pub created_at: DateTime<Utc>,
}

/// The operator's model configuration for one bot.
///
/// This is the block that says which model the bot runs on, what it falls back
/// to, and how it samples. It is the operator's, not the bot's — but it is
/// *about* a bot, so it belongs with the bot.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BotModelConfig {
    /// The bot the configuration is for.
    pub bot_name: String,
    /// The primary model.
    pub model: String,
    /// The provider the model is served by.
    pub provider: Option<String>,
    /// The rest of the configuration: fallbacks, counsel, mixture, sampling.
    pub params: serde_json::Value,
}

impl BotModelConfig {
    /// Whether the configuration says anything at all.
    pub fn is_empty(&self) -> bool {
        self.model.trim().is_empty() && self.params.is_null()
    }
}

/// The bot's view of itself, as the fleet panel shows it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotSummary {
    /// The bot's profile.
    pub profile: BotProfile,
    /// The model the bot will run on, and where that answer came from.
    pub model: Option<String>,
    /// The source of the model answer.
    pub model_source: String,
    /// The scope the bot's own memories live in.
    pub memory_scope: String,
    /// Whether the bot can be given work right now.
    pub dispatchable: bool,
}
