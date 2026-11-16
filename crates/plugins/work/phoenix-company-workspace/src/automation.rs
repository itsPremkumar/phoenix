use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Trigger {
    CardMovedTo {
        status: String,
    },
    SessionConcluded,
    MessageInRoom {
        room: String,
    },
    BotOverloaded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    PostMessage {
        room: String,
        text: String,
    },
    CreateCard {
        title: String,
        status: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger: Trigger,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    CardMoved {
        card: String,
        status: String,
        actor: String,
    },
    SessionConcluded {
        room: String,
        decision: String,
        actor: String,
    },
    MessagePosted {
        room: String,
        author: String,
    },
    BotOverloaded {
        bot: String,
        active: usize,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventContext {
    pub card: Option<String>,
    pub room: Option<String>,
    pub decision: Option<String>,
    pub bot: Option<String>,
    pub actor: Option<String>,
}

impl Trigger {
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRuleSet {
    #[serde(default)]
    pub rules: Vec<AutomationRule>,
}

impl AutomationRuleSet {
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

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.rules.len();
        self.rules.retain(|rule| rule.id != id);
        self.rules.len() != before
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let rule = self
            .rules
            .iter_mut()
            .find(|rule| rule.id == id)
            .ok_or_else(|| format!("rule {id} is unknown"))?;
        rule.enabled = enabled;
        Ok(())
    }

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
