//! Automation rules.
//!
//! A rule is data: one trigger and a list of actions. The engine matches an
//! event and renders the actions; the workspace applies them. Nothing here
//! performs I/O, so a rule can be reviewed, exported and tested without running
//! a company.

use serde::{Deserialize, Serialize};

/// What starts a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Trigger {
    /// A card entered this status.
    CardMovedTo {
        /// Status label.
        status: String,
    },
    /// A group session concluded.
    SessionConcluded,
    /// A message was posted in this room.
    MessageInRoom {
        /// Room name.
        room: String,
    },
    /// a bot went over capacity.
    BotOverloaded,
}

/// What a rule does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    /// Post a message into a room.
    PostMessage {
        /// Room name.
        room: String,
        /// Template text.
        text: String,
    },
    /// Create a card on the board.
    CreateCard {
        /// Template title.
        title: String,
        /// Status label.
        status: String,
    },
}

/// One rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRule {
    /// Stable id.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Whether it fires.
    pub enabled: bool,
    /// What starts it.
    pub trigger: Trigger,
    /// What it does, in order.
    pub actions: Vec<Action>,
}

/// One thing that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A card moved.
    CardMoved {
        /// Card id.
        card: String,
        /// Target status.
        status: String,
        /// Who or what moved it.
        actor: String,
    },
    /// A session concluded.
    SessionConcluded {
        /// Room.
        room: String,
        /// Decision text.
        decision: String,
        /// Actor.
        actor: String,
    },
    /// A message was posted.
    MessagePosted {
        /// Room.
        room: String,
        /// Author.
        author: String,
    },
    /// A bot is over capacity.
    BotOverloaded {
        /// Bot id.
        bot: String,
        /// Active cards.
        active: usize,
    },
}

/// Values available to a template.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventContext {
    /// Card id, when the event has one.
    pub card: Option<String>,
    /// Room.
    pub room: Option<String>,
    /// Decision text.
    pub decision: Option<String>,
    /// Bot id.
    pub bot: Option<String>,
    /// Actor.
    pub actor: Option<String>,
}

impl Trigger {
    /// Whether this trigger fires for one event.
    pub fn matches(&self, event: &Event) -> bool {
        match (self, event) {
            (Self::CardMovedTo { status }, Event::CardMoved { status: actual, .. }) => {
                status == actual
            }
            (Self::SessionConcluded, Event::SessionConcluded { .. }) => true,
            (Self::MessageInRoom { room }, Event::MessagePosted { room: actual, .. }) => {
                room == actual
            }
            (Self::BotOverloaded, Event::BotOverloaded { .. }) => true,
            _ => false,
        }
    }
}

/// Replace the supported placeholders in one template.
pub fn render(template: &str, context: &EventContext) -> String {
    let mut text = template.to_string();
    for (key, value) in [
        ("card", context.card.as_deref()),
        ("room", context.room.as_deref()),
        ("decision", context.decision.as_deref()),
        ("bot", context.bot.as_deref()),
        ("actor", context.actor.as_deref()),
    ] {
        let placeholder = format!("{{{{{key}}}}}");
        text = text.replace(&placeholder, value.unwrap_or(""));
    }
    text
}

/// Renders the rules that match one event.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRuleSet {
    /// Rules in evaluation order.
    #[serde(default)]
    pub rules: Vec<AutomationRule>,
}

impl AutomationRuleSet {
    /// A rule set with the three shipped rules.
    pub fn shipped() -> Self {
        Self {
            rules: vec![
                AutomationRule {
                    id: "review-handoff".into(),
                    name: "Review handoff".into(),
                    enabled: true,
                    trigger: Trigger::CardMovedTo {
                        status: "review".into(),
                    },
                    actions: vec![Action::PostMessage {
                        room: "delivery".into(),
                        text: "Card {{card}} moved to review by {{actor}}.".into(),
                    }],
                },
                AutomationRule {
                    id: "decision-follow-up".into(),
                    name: "Decision becomes a card".into(),
                    enabled: true,
                    trigger: Trigger::SessionConcluded,
                    actions: vec![Action::CreateCard {
                        title: "Follow up: {{decision}}".into(),
                        status: "todo".into(),
                    }],
                },
                AutomationRule {
                    id: "done-announcement".into(),
                    name: "Done announcement".into(),
                    enabled: true,
                    trigger: Trigger::CardMovedTo {
                        status: "done".into(),
                    },
                    actions: vec![Action::PostMessage {
                        room: "general".into(),
                        text: "Card {{card}} is done.".into(),
                    }],
                },
            ],
        }
    }

    /// Add a rule. Duplicate ids are refused.
    pub fn add(&mut self, rule: AutomationRule) -> Result<(), String> {
        if rule.actions.is_empty() {
            return Err(format!("rule {} has no actions", rule.id));
        }
        if self.rules.iter().any(|existing| existing.id == rule.id) {
            return Err(format!("rule {} already exists", rule.id));
        }
        self.rules.push(rule);
        Ok(())
    }

    /// Remove one rule.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.rules.len();
        self.rules.retain(|rule| rule.id != id);
        self.rules.len() != before
    }

    /// Enable or disable one rule.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let rule = self
            .rules
            .iter_mut()
            .find(|rule| rule.id == id)
            .ok_or_else(|| format!("rule {id} is unknown"))?;
        rule.enabled = enabled;
        Ok(())
    }

    /// Render every matching enabled rule into actions.
    pub fn evaluate(&self, event: &Event, context: &EventContext) -> Vec<Action> {
        let mut actions = Vec::new();
        for rule in self.rules.iter().filter(|rule| rule.enabled) {
            if !rule.trigger.matches(event) {
                continue;
            }
            for action in &rule.actions {
                actions.push(match action {
                    Action::PostMessage { room, text } => Action::PostMessage {
                        room: room.clone(),
                        text: render(text, context),
                    },
                    Action::CreateCard { title, status } => Action::CreateCard {
                        title: render(title, context),
                        status: status.clone(),
                    },
                });
            }
        }
        actions
    }
}
