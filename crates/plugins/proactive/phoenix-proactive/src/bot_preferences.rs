//! Per-bot notification preferences layered over the owner defaults.

use std::collections::BTreeMap;

use chrono::{NaiveTime, Timelike};
use phoenix_contracts::notifications::{
    allows, priority_rank, NotificationPreferences, NotificationRecord,
};
use serde::{Deserialize, Serialize};

use crate::policy::{in_quiet_window, parse_hhmm};

/// Longest accepted bot id, matching the owner scope limit the proactive
/// repository enforces for durable keys.
pub const MAX_BOT_ID_LEN: usize = 256;

/// Why a bot's notification preferences could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BotPreferenceError {
    #[error("invalid bot id {bot_id:?}: {reason}")]
    InvalidBotId {
        bot_id: String,
        reason: &'static str,
    },
    #[error("no notification preferences are set for bot {bot_id:?}")]
    UnknownBot { bot_id: String },
}

/// Owner notification defaults plus per-bot overrides keyed by bot id.
///
/// Resolving a bot layers that bot's preferences over the owner defaults. It
/// never falls back: a bot that was never registered is a typed error, so one
/// bot's mute or quiet hours can never be applied to the owner or to another
/// bot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BotNotificationPreferences {
    #[serde(default)]
    owner: NotificationPreferences,
    #[serde(default)]
    bots: BTreeMap<String, NotificationPreferences>,
}

impl BotNotificationPreferences {
    pub fn new(owner: NotificationPreferences) -> Self {
        Self {
            owner,
            bots: BTreeMap::new(),
        }
    }

    pub fn owner(&self) -> &NotificationPreferences {
        &self.owner
    }

    pub fn set_owner(&mut self, owner: NotificationPreferences) {
        self.owner = owner;
    }

    /// Register or replace one bot's preferences.
    ///
    /// The record is that bot's complete preference set: its `enabled` and
    /// `sound_enabled` switches narrow the owner's, and unset optional fields
    /// inherit from the owner when the bot is resolved.
    pub fn set_bot(
        &mut self,
        bot_id: &str,
        preferences: NotificationPreferences,
    ) -> Result<(), BotPreferenceError> {
        let bot_id = validate_bot_id(bot_id)?;
        self.bots.insert(bot_id.to_string(), preferences);
        Ok(())
    }

    /// The effective preferences for `bot_id`: its own over the owner's.
    pub fn resolve(&self, bot_id: &str) -> Result<NotificationPreferences, BotPreferenceError> {
        let bot_id = validate_bot_id(bot_id)?;
        let bot = self
            .bots
            .get(bot_id)
            .ok_or_else(|| BotPreferenceError::UnknownBot {
                bot_id: bot_id.to_string(),
            })?;
        Ok(overlay(&self.owner, bot))
    }

    /// Whether `bot_id` may be notified of `notification` at wall clock `at`.
    ///
    /// Quiet hours suppress anything quieter than `urgent`, mirroring the
    /// proactive gate. An unknown or invalid bot is an error, not a silent
    /// owner-defaults decision.
    pub fn permits(
        &self,
        bot_id: &str,
        notification: &NotificationRecord,
        at: NaiveTime,
    ) -> Result<bool, BotPreferenceError> {
        let preferences = self.resolve(bot_id)?;
        if !allows(Some(&preferences), notification) {
            return Ok(false);
        }
        let minute_of_day = at.hour() * 60 + at.minute();
        let quiet = preferences
            .quiet_hours_start
            .as_deref()
            .zip(preferences.quiet_hours_end.as_deref())
            .and_then(|(start, end)| Some((parse_hhmm(start)?, parse_hhmm(end)?)))
            .is_some_and(|(start, end)| in_quiet_window(start, end, minute_of_day));
        if quiet && priority_rank(notification.priority.as_deref()) < priority_rank(Some("urgent"))
        {
            return Ok(false);
        }
        Ok(true)
    }
}

fn validate_bot_id(bot_id: &str) -> Result<&str, BotPreferenceError> {
    let trimmed = bot_id.trim();
    let reason = if trimmed.is_empty() {
        Some("bot id is empty")
    } else if trimmed.len() > MAX_BOT_ID_LEN {
        Some("bot id is too long")
    } else if trimmed.chars().any(char::is_control) {
        Some("bot id contains control characters")
    } else {
        None
    };
    match reason {
        Some(reason) => Err(BotPreferenceError::InvalidBotId {
            bot_id: bot_id.to_string(),
            reason,
        }),
        None => Ok(trimmed),
    }
}

/// Layer one bot's preferences over the owner defaults.
///
/// The owner's master switches are a ceiling. A mute is sticky: a bot can mute
/// itself but never unmute the owner. The louder priority floor wins. Quiet
/// hours and switch maps are merged field by field with the bot winning.
fn overlay(
    owner: &NotificationPreferences,
    bot: &NotificationPreferences,
) -> NotificationPreferences {
    NotificationPreferences {
        enabled: owner.enabled && bot.enabled,
        sound_enabled: owner.sound_enabled && bot.sound_enabled,
        desktop_enabled: bot.desktop_enabled.or(owner.desktop_enabled),
        types: merge_switches(&owner.types, &bot.types),
        priorities: merge_switches(&owner.priorities, &bot.priorities),
        quiet_hours_start: bot
            .quiet_hours_start
            .clone()
            .or_else(|| owner.quiet_hours_start.clone()),
        quiet_hours_end: bot
            .quiet_hours_end
            .clone()
            .or_else(|| owner.quiet_hours_end.clone()),
        digest_mode: bot.digest_mode.or(owner.digest_mode),
        digest_interval_minutes: bot
            .digest_interval_minutes
            .or(owner.digest_interval_minutes),
        muted: match (owner.muted, bot.muted) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), None) | (None, Some(false)) => Some(false),
            _ => None,
        },
        priority_floor: louder_floor(
            owner.priority_floor.as_deref(),
            bot.priority_floor.as_deref(),
        ),
    }
}

fn merge_switches(
    owner: &Option<BTreeMap<String, bool>>,
    bot: &Option<BTreeMap<String, bool>>,
) -> Option<BTreeMap<String, bool>> {
    match (owner, bot) {
        (None, None) => None,
        (Some(owner), None) => Some(owner.clone()),
        (None, Some(bot)) => Some(bot.clone()),
        (Some(owner), Some(bot)) => {
            let mut merged = owner.clone();
            merged.extend(bot.iter().map(|(key, value)| (key.clone(), *value)));
            Some(merged)
        }
    }
}

fn louder_floor(owner: Option<&str>, bot: Option<&str>) -> Option<String> {
    match (owner, bot) {
        (None, None) => None,
        (Some(floor), None) | (None, Some(floor)) => Some(floor.to_string()),
        (Some(owner), Some(bot)) => {
            if priority_rank(Some(bot)) > priority_rank(Some(owner)) {
                Some(bot.to_string())
            } else {
                Some(owner.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use chrono::NaiveTime;
    use phoenix_contracts::notifications::{allows, NotificationPreferences, NotificationRecord};

    fn preferences(enabled: bool) -> NotificationPreferences {
        NotificationPreferences {
            enabled,
            ..NotificationPreferences::default()
        }
    }

    fn record(kind: &str, priority: &str) -> NotificationRecord {
        NotificationRecord {
            notification_id: format!("{kind}-{priority}"),
            kind: kind.to_string(),
            priority: Some(priority.to_string()),
            ..NotificationRecord::default()
        }
    }

    fn at(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).expect("a valid wall clock time")
    }

    fn book() -> BotNotificationPreferences {
        BotNotificationPreferences::new(preferences(true))
    }

    #[test]
    fn a_bot_inherits_the_owner_defaults_for_fields_it_does_not_override() {
        let mut book = BotNotificationPreferences::new(NotificationPreferences {
            enabled: true,
            types: Some(BTreeMap::from([("activity".to_string(), false)])),
            priority_floor: Some("low".to_string()),
            ..NotificationPreferences::default()
        });
        book.set_bot(
            "bot-a",
            NotificationPreferences {
                enabled: true,
                quiet_hours_start: Some("22:00".to_string()),
                quiet_hours_end: Some("08:00".to_string()),
                ..NotificationPreferences::default()
            },
        )
        .expect("a valid bot registers");
        let resolved = book.resolve("bot-a").expect("a registered bot resolves");
        assert_eq!(resolved.types, book.owner().types);
        assert_eq!(resolved.priority_floor.as_deref(), Some("low"));
        assert_eq!(resolved.quiet_hours_start.as_deref(), Some("22:00"));
        assert!(!allows(Some(&resolved), &record("activity", "normal")));
    }

    #[test]
    fn a_muted_bot_does_not_mute_another_bot() {
        let mut book = book();
        book.set_bot(
            "bot-a",
            NotificationPreferences {
                enabled: true,
                muted: Some(true),
                ..NotificationPreferences::default()
            },
        )
        .expect("a valid bot registers");
        book.set_bot("bot-b", preferences(true))
            .expect("a valid bot registers");
        assert!(!book
            .permits("bot-a", &record("message", "urgent"), at(12, 0))
            .expect("bot-a resolves"));
        assert!(book
            .permits("bot-b", &record("message", "urgent"), at(12, 0))
            .expect("bot-b resolves"));
        assert_eq!(book.resolve("bot-b").expect("bot-b resolves").muted, None);
    }

    #[test]
    fn one_bot_s_quiet_hours_do_not_suppress_another_bot() {
        let mut book = book();
        book.set_bot(
            "bot-a",
            NotificationPreferences {
                enabled: true,
                quiet_hours_start: Some("22:00".to_string()),
                quiet_hours_end: Some("08:00".to_string()),
                ..NotificationPreferences::default()
            },
        )
        .expect("a valid bot registers");
        book.set_bot("bot-b", preferences(true))
            .expect("a valid bot registers");
        let night = at(23, 0);
        assert!(!book
            .permits("bot-a", &record("message", "normal"), night)
            .expect("bot-a resolves"));
        assert!(book
            .permits("bot-b", &record("message", "normal"), night)
            .expect("bot-b resolves"));
        assert!(book
            .permits("bot-a", &record("message", "urgent"), night)
            .expect("an urgent notification bypasses quiet hours"));
    }

    #[test]
    fn the_priority_floor_of_one_bot_does_not_hide_another_bot_s_priorities() {
        let mut book = book();
        book.set_bot(
            "bot-a",
            NotificationPreferences {
                enabled: true,
                priority_floor: Some("high".to_string()),
                ..NotificationPreferences::default()
            },
        )
        .expect("a valid bot registers");
        book.set_bot("bot-b", preferences(true))
            .expect("a valid bot registers");
        assert!(!book
            .permits("bot-a", &record("message", "normal"), at(12, 0))
            .expect("bot-a resolves"));
        assert!(book
            .permits("bot-b", &record("message", "normal"), at(12, 0))
            .expect("bot-b resolves"));
    }

    #[test]
    fn an_unknown_bot_is_a_typed_error_never_the_owner_defaults() {
        let book = book();
        assert_eq!(
            book.resolve("ghost"),
            Err(BotPreferenceError::UnknownBot {
                bot_id: "ghost".to_string()
            })
        );
        assert_eq!(
            book.permits("ghost", &record("message", "urgent"), at(12, 0)),
            Err(BotPreferenceError::UnknownBot {
                bot_id: "ghost".to_string()
            })
        );
    }

    #[test]
    fn an_invalid_bot_id_is_refused_at_write_and_at_read() {
        let mut book = book();
        assert!(matches!(
            book.set_bot("   ", preferences(true)),
            Err(BotPreferenceError::InvalidBotId { .. })
        ));
        assert!(matches!(
            book.resolve("bad\nid"),
            Err(BotPreferenceError::InvalidBotId { .. })
        ));
        assert!(matches!(
            book.permits("", &record("message", "normal"), at(12, 0)),
            Err(BotPreferenceError::InvalidBotId { .. })
        ));
        let too_long = "x".repeat(MAX_BOT_ID_LEN + 1);
        assert!(matches!(
            book.set_bot(&too_long, preferences(true)),
            Err(BotPreferenceError::InvalidBotId { .. })
        ));
    }

    #[test]
    fn the_owner_master_switch_is_a_ceiling_a_bot_cannot_widen() {
        let mut book = BotNotificationPreferences::new(preferences(false));
        book.set_bot("bot-a", preferences(true))
            .expect("a valid bot registers");
        let resolved = book.resolve("bot-a").expect("bot-a resolves");
        assert!(!resolved.enabled);
        assert!(!book
            .permits("bot-a", &record("message", "urgent"), at(12, 0))
            .expect("bot-a resolves"));
    }

    #[test]
    fn a_bot_cannot_unmute_the_owner() {
        let mut book = BotNotificationPreferences::new(NotificationPreferences {
            enabled: true,
            muted: Some(true),
            ..NotificationPreferences::default()
        });
        book.set_bot(
            "bot-a",
            NotificationPreferences {
                enabled: true,
                muted: Some(false),
                ..NotificationPreferences::default()
            },
        )
        .expect("a valid bot registers");
        assert_eq!(
            book.resolve("bot-a").expect("bot-a resolves").muted,
            Some(true)
        );
    }

    #[test]
    fn a_bot_layer_replaces_quiet_hours_as_a_pair_and_merges_switch_maps() {
        let mut book = BotNotificationPreferences::new(NotificationPreferences {
            enabled: true,
            quiet_hours_start: Some("09:00".to_string()),
            quiet_hours_end: Some("17:00".to_string()),
            types: Some(BTreeMap::from([
                ("message".to_string(), false),
                ("activity".to_string(), true),
            ])),
            ..NotificationPreferences::default()
        });
        book.set_bot(
            "bot-a",
            NotificationPreferences {
                enabled: true,
                quiet_hours_start: Some("22:00".to_string()),
                types: Some(BTreeMap::from([("message".to_string(), true)])),
                ..NotificationPreferences::default()
            },
        )
        .expect("a valid bot registers");
        let resolved = book.resolve("bot-a").expect("bot-a resolves");
        assert_eq!(resolved.quiet_hours_start.as_deref(), Some("22:00"));
        assert_eq!(resolved.quiet_hours_end.as_deref(), Some("17:00"));
        assert_eq!(
            resolved.types,
            Some(BTreeMap::from([
                ("message".to_string(), true),
                ("activity".to_string(), true),
            ]))
        );
    }

    #[test]
    fn resolving_does_not_mutate_the_book_and_the_book_round_trips() {
        let mut book = book();
        book.set_bot("bot-a", preferences(true))
            .expect("a valid bot registers");
        let before = book.clone();
        assert!(book.resolve("bot-a").is_ok());
        assert_eq!(book, before);
        let json = serde_json::to_value(&book).expect("the book serializes");
        let restored: BotNotificationPreferences =
            serde_json::from_value(json).expect("the book parses back");
        assert_eq!(restored, book);
        assert!(restored
            .permits("bot-a", &record("message", "normal"), at(12, 0))
            .expect("bot-a resolves"));
    }
}
