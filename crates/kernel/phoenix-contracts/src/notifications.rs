use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PRIORITY_ORDER: [&str; 4] = ["low", "normal", "high", "urgent"];

pub const NOTIFICATION_TYPES: [&str; 6] =
    ["message", "mention", "activity", "claim", "run", "system"];

fn priority_default(priority: &str) -> bool {
    !matches!(priority, "low")
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NotificationRecord {
    pub notification_id: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NotificationPreferences {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub sound_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub types: Option<BTreeMap<String, bool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priorities: Option<BTreeMap<String, bool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours_start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours_end: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest_interval_minutes: Option<i64>,
    /// An explicit mute for this scope. It layers: a bot's mute never becomes
    /// the owner's, and the owner's mute is never lifted by a bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    /// The quietest priority this scope still wants. Anything ranked below it
    /// is suppressed. Unknown priority names rank as `normal`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority_floor: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NotificationList {
    pub notifications: Vec<NotificationRecord>,
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub valid_types: Vec<String>,
    #[serde(default)]
    pub valid_priorities: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UnreadCount {
    #[serde(default)]
    pub unread_count: Option<u64>,
    #[serde(default)]
    pub badge: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct MarkedRead {
    #[serde(default)]
    pub marked_read: u64,
}

#[must_use]
pub fn priority_rank(priority: Option<&str>) -> usize {
    let name = priority.unwrap_or("normal");
    PRIORITY_ORDER
        .iter()
        .position(|candidate| *candidate == name)
        .unwrap_or_else(|| {
            PRIORITY_ORDER
                .iter()
                .position(|c| *c == "normal")
                .unwrap_or(1)
        })
}

#[must_use]
pub fn allows(
    preferences: Option<&NotificationPreferences>,
    notification: &NotificationRecord,
) -> bool {
    let Some(preferences) = preferences else {
        return true;
    };
    if !preferences.enabled || preferences.muted == Some(true) {
        return false;
    }
    let priority = notification.priority.as_deref().unwrap_or("normal");
    if preferences
        .priority_floor
        .as_deref()
        .is_some_and(|floor| priority_rank(Some(priority)) < priority_rank(Some(floor)))
    {
        return false;
    }
    let priority_verdict = preferences
        .priorities
        .as_ref()
        .and_then(|map| map.get(priority).copied())
        .unwrap_or_else(|| priority_default(priority));
    if !priority_verdict {
        return false;
    }
    let type_verdict = preferences
        .types
        .as_ref()
        .and_then(|map| map.get(notification.kind.as_str()).copied())
        .unwrap_or(true);
    type_verdict
}

#[must_use]
pub fn unread_badge(count: Option<u64>) -> String {
    match count {
        Some(n) if n > 0 && n <= 99 => n.to_string(),
        Some(n) if n > 99 => "99+".to_string(),
        _ => String::new(),
    }
}

#[must_use]
pub fn sort_newest_first(list: Vec<NotificationRecord>) -> Vec<NotificationRecord> {
    let mut dated: Vec<(i64, usize, NotificationRecord)> = Vec::with_capacity(list.len());
    let mut undated: Vec<(usize, NotificationRecord)> = Vec::new();
    for (index, notification) in list.into_iter().enumerate() {
        match parse_instant(notification.created_at.as_deref()) {
            Some(at) => dated.push((at, index, notification)),
            None => undated.push((index, notification)),
        }
    }
    dated.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    let mut sorted: Vec<NotificationRecord> = dated.into_iter().map(|(_, _, n)| n).collect();
    undated.sort_by_key(|(index, _)| *index);
    sorted.extend(undated.into_iter().map(|(_, n)| n));
    sorted
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotificationFilter {
    pub unread_only: bool,
    pub kinds: Vec<String>,
    pub min_priority: Option<String>,
}

#[must_use]
pub fn filter_notifications(
    list: Vec<NotificationRecord>,
    filter: &NotificationFilter,
) -> Vec<NotificationRecord> {
    let floor = filter
        .min_priority
        .as_deref()
        .map_or(0, |priority| priority_rank(Some(priority)));
    let has_floor = filter.min_priority.is_some();
    list.into_iter()
        .filter(|notification| {
            if filter.unread_only && notification.read == Some(true) {
                return false;
            }
            if !filter.kinds.is_empty() && !filter.kinds.contains(&notification.kind) {
                return false;
            }
            if has_floor && priority_rank(notification.priority.as_deref()) < floor {
                return false;
            }
            true
        })
        .collect()
}

fn parse_instant(value: Option<&str>) -> Option<i64> {
    let raw = value?.trim();
    if raw.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|at| at.timestamp_millis())
}

#[must_use]
pub fn record_from_row(
    id: &str,
    kind: &str,
    title: &str,
    body: Option<&str>,
    subject: &str,
    state: &str,
    read_at: Option<&str>,
    created_at: &str,
) -> NotificationRecord {
    let subject: Value = serde_json::from_str(subject).unwrap_or(Value::Null);
    let text = |key: &str| -> Option<String> {
        subject
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    let boolean = |key: &str| -> Option<bool> { subject.get(key).and_then(Value::as_bool) };
    NotificationRecord {
        notification_id: id.to_string(),
        kind: kind.to_string(),
        title: title.to_string(),
        body: body.map(ToString::to_string),
        room_id: text("room_id"),
        message_id: text("message_id"),
        sender: text("sender"),
        priority: text("priority"),
        created_at: Some(created_at.to_string()),
        read: Some(state == "read"),
        read_at: read_at.map(ToString::to_string),
        action_url: text("action_url"),
        icon: text("icon"),
        sound: boolean("sound"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(
        id: &str,
        kind: &str,
        priority: Option<&str>,
        read: Option<bool>,
    ) -> NotificationRecord {
        NotificationRecord {
            notification_id: id.to_string(),
            kind: kind.to_string(),
            title: id.to_string(),
            priority: priority.map(ToString::to_string),
            read,
            ..NotificationRecord::default()
        }
    }

    #[test]
    fn the_ladder_is_declared_loudest_last_and_the_rank_follows_it() {
        assert_eq!(PRIORITY_ORDER, ["low", "normal", "high", "urgent"]);
        assert_eq!(priority_rank(Some("low")), 0);
        assert_eq!(priority_rank(Some("normal")), 1);
        assert_eq!(priority_rank(Some("high")), 2);
        assert_eq!(priority_rank(Some("urgent")), 3);
    }

    #[test]
    fn an_unknown_priority_is_normal_not_the_quietest_thing_on_the_ladder() {
        assert_eq!(
            priority_rank(Some("cataclysmic")),
            priority_rank(Some("normal"))
        );
        assert_eq!(priority_rank(None), priority_rank(Some("normal")));
    }

    #[test]
    fn no_preference_read_yet_is_the_default_posture_not_silence() {
        assert!(allows(None, &record("n1", "message", None, None)));
    }

    #[test]
    fn a_disabled_preference_refuses_everything() {
        let preferences = NotificationPreferences {
            enabled: false,
            ..NotificationPreferences::default()
        };
        assert!(!allows(
            Some(&preferences),
            &record("n1", "message", None, None)
        ));
    }

    #[test]
    fn an_absent_key_inherits_the_default_rather_than_being_muted() {
        let preferences = NotificationPreferences {
            enabled: true,
            sound_enabled: true,
            types: Some(BTreeMap::from([("message".to_string(), false)])),
            ..NotificationPreferences::default()
        };
        assert!(!allows(
            Some(&preferences),
            &record("n1", "message", None, None)
        ));
        assert!(allows(
            Some(&preferences),
            &record("n2", "activity", None, None)
        ));
        assert!(!allows(
            Some(&preferences),
            &record("n3", "activity", Some("low"), None)
        ));
        assert!(allows(
            Some(&preferences),
            &record("n4", "activity", Some("high"), None)
        ));
    }

    #[test]
    fn a_type_the_preference_never_mentions_is_still_allowed() {
        let preferences = NotificationPreferences {
            enabled: true,
            sound_enabled: true,
            types: Some(BTreeMap::new()),
            ..NotificationPreferences::default()
        };
        assert!(allows(Some(&preferences), &record("n1", "run", None, None)));
    }

    #[test]
    fn the_priority_gate_runs_first_so_a_muted_priority_stays_muted_by_type_too() {
        let preferences = NotificationPreferences {
            enabled: true,
            sound_enabled: true,
            priorities: Some(BTreeMap::from([("high".to_string(), false)])),
            types: Some(BTreeMap::from([("high".to_string(), true)])),
            ..NotificationPreferences::default()
        };
        assert!(!allows(
            Some(&preferences),
            &record("n1", "high", Some("high"), None)
        ));
    }

    #[test]
    fn zero_renders_no_dot_at_all_and_the_readable_range_caps_at_99_plus() {
        assert_eq!(unread_badge(Some(0)), "");
        assert_eq!(unread_badge(None), "");
        assert_eq!(unread_badge(Some(1)), "1");
        assert_eq!(unread_badge(Some(99)), "99");
        assert_eq!(unread_badge(Some(100)), "99+");
        assert_eq!(unread_badge(Some(1000)), "99+");
    }

    #[test]
    fn the_unread_count_carries_its_badge() {
        let count = UnreadCount {
            unread_count: Some(120),
            badge: unread_badge(Some(120)),
        };
        assert_eq!(count.badge, "99+");
    }

    fn at(id: &str, created: &str) -> NotificationRecord {
        NotificationRecord {
            notification_id: id.to_string(),
            kind: "message".to_string(),
            created_at: Some(created.to_string()),
            ..NotificationRecord::default()
        }
    }

    #[test]
    fn newest_first_with_undated_records_keeping_their_incoming_position() {
        let list = vec![
            at("old", "2026-01-01T00:00:00Z"),
            at("undated", ""),
            at("new", "2026-02-01T00:00:00Z"),
            at("undated-2", "not-a-time"),
        ];
        let sorted = sort_newest_first(list);
        let ids: Vec<&str> = sorted.iter().map(|n| n.notification_id.as_str()).collect();
        assert_eq!(ids, ["new", "old", "undated", "undated-2"]);
    }

    #[test]
    fn an_all_undated_list_keeps_its_original_order_and_never_throws() {
        let list = vec![at("a", ""), at("b", "nope"), at("c", "")];
        let sorted = sort_newest_first(list);
        let ids: Vec<&str> = sorted.iter().map(|n| n.notification_id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn equal_timestamps_fall_back_to_incoming_order() {
        let list = vec![
            at("a", "2026-01-01T00:00:00Z"),
            at("b", "2026-01-01T00:00:00Z"),
        ];
        let sorted = sort_newest_first(list);
        let ids: Vec<&str> = sorted.iter().map(|n| n.notification_id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn filtering_hides_without_deleting_and_leaves_the_source_untouched() {
        let source = vec![
            record("unread", "message", Some("high"), Some(false)),
            record("read", "message", Some("low"), Some(true)),
        ];
        let filtered = filter_notifications(
            source.clone(),
            &NotificationFilter {
                unread_only: true,
                ..NotificationFilter::default()
            },
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].notification_id, "unread");
        assert_eq!(source.len(), 2);
    }

    #[test]
    fn an_empty_type_filter_and_no_filter_show_everything() {
        let source = vec![
            record("a", "message", None, None),
            record("b", "activity", None, None),
        ];
        let all = filter_notifications(source.clone(), &NotificationFilter::default());
        assert_eq!(all.len(), 2);
        let by_kind = filter_notifications(
            source,
            &NotificationFilter {
                kinds: Vec::new(),
                ..NotificationFilter::default()
            },
        );
        assert_eq!(by_kind.len(), 2);
    }

    #[test]
    fn a_minimum_priority_hides_the_quieter_records() {
        let source = vec![
            record("low", "message", Some("low"), None),
            record("high", "message", Some("high"), None),
        ];
        let filtered = filter_notifications(
            source,
            &NotificationFilter {
                min_priority: Some("high".to_string()),
                ..NotificationFilter::default()
            },
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].notification_id, "high");
    }

    #[test]
    fn a_row_reads_out_the_fields_the_contract_names() {
        let record = record_from_row(
            "ntf_1",
            "mention",
            "You were mentioned",
            Some("in the room"),
            r#"{"room_id":"room-1","message_id":"msg-1","sender":"alpha","priority":"high","action_url":"/x","icon":"i","sound":false}"#,
            "unread",
            None,
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(record.notification_id, "ntf_1");
        assert_eq!(record.kind, "mention");
        assert_eq!(record.body.as_deref(), Some("in the room"));
        assert_eq!(record.room_id.as_deref(), Some("room-1"));
        assert_eq!(record.message_id.as_deref(), Some("msg-1"));
        assert_eq!(record.sender.as_deref(), Some("alpha"));
        assert_eq!(record.priority.as_deref(), Some("high"));
        assert_eq!(record.action_url.as_deref(), Some("/x"));
        assert_eq!(record.icon.as_deref(), Some("i"));
        assert_eq!(record.sound, Some(false));
        assert_eq!(record.read, Some(false));
    }

    #[test]
    fn a_subject_that_carries_no_fields_leaves_them_absent() {
        let record = record_from_row(
            "ntf_2",
            "system",
            "Something happened",
            None,
            "{}",
            "read",
            Some("2026-01-02T00:00:00Z"),
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(record.room_id, None);
        assert_eq!(record.priority, None);
        assert_eq!(record.sound, None);
        assert_eq!(record.read, Some(true));
        assert_eq!(record.read_at.as_deref(), Some("2026-01-02T00:00:00Z"));
    }

    #[test]
    fn a_subject_that_is_not_a_document_leaves_the_fields_absent() {
        let record = record_from_row(
            "ntf_3", "system", "t", None, "not json", "unread", None, "t",
        );
        assert_eq!(record.room_id, None);
        assert_eq!(record.priority, None);
    }

    #[test]
    fn a_muted_scope_refuses_everything_even_while_enabled() {
        let preferences = NotificationPreferences {
            enabled: true,
            muted: Some(true),
            ..NotificationPreferences::default()
        };
        assert!(!allows(
            Some(&preferences),
            &record("n1", "message", Some("urgent"), None)
        ));
    }

    #[test]
    fn the_priority_floor_hides_quieter_notifications_and_keeps_the_loud_ones() {
        let preferences = NotificationPreferences {
            enabled: true,
            priority_floor: Some("high".to_string()),
            ..NotificationPreferences::default()
        };
        assert!(!allows(
            Some(&preferences),
            &record("n1", "message", Some("normal"), None)
        ));
        assert!(!allows(
            Some(&preferences),
            &record("n2", "message", Some("low"), None)
        ));
        assert!(allows(
            Some(&preferences),
            &record("n3", "message", Some("high"), None)
        ));
        assert!(allows(
            Some(&preferences),
            &record("n4", "message", Some("urgent"), None)
        ));
    }

    #[test]
    fn the_extended_fields_are_additive_for_older_payloads() {
        let old: NotificationPreferences =
            serde_json::from_str(r#"{"enabled":true,"sound_enabled":false}"#)
                .expect("older payloads parse");
        assert_eq!(old.muted, None);
        assert_eq!(old.priority_floor, None);

        let extended = NotificationPreferences {
            enabled: true,
            muted: Some(true),
            priority_floor: Some("high".to_string()),
            ..NotificationPreferences::default()
        };
        let value = serde_json::to_value(&extended).expect("serializes");
        assert_eq!(value["muted"], serde_json::json!(true));
        assert_eq!(value["priority_floor"], serde_json::json!("high"));

        let untouched = NotificationPreferences::default();
        let value = serde_json::to_value(&untouched).expect("serializes");
        assert!(value.get("muted").is_none());
        assert!(value.get("priority_floor").is_none());
    }
}
