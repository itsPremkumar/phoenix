// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-contracts\src\notifications.rs
// original inline module name: tests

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
            priority: priority.map(|value| value.to_string()),
            read,
            ..NotificationRecord::default()
        }
    }

    // ── The ladder ────────────────────────────────────────────────────────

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

    // ── The preference gate ───────────────────────────────────────────────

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
        // The kind that was muted stays muted.
        assert!(!allows(
            Some(&preferences),
            &record("n1", "message", None, None)
        ));
        // A kind that was never mentioned is still allowed.
        assert!(allows(
            Some(&preferences),
            &record("n2", "activity", None, None)
        ));
        // `low` is off by default even though it was never mentioned.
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

    // ── The badge ─────────────────────────────────────────────────────────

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

    // ── The order ─────────────────────────────────────────────────────────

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

    // ── The filter ────────────────────────────────────────────────────────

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
        // The source is untouched: a hidden notification is still in history.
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

    // ── The row ───────────────────────────────────────────────────────────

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
