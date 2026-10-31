// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-usage-types\src\lib.rs
// original inline module name: model_usage_tests

    use super::*;
    #[test]
    fn observations_are_monotonic_until_a_new_tracking_epoch() {
        let mut usage = ModelUsage {
            count: 4,
            last_used_unix_secs: Some(50),
            tracking_started_unix_secs: Some(10),
            selection_count: 9,
            last_selected_unix_secs: Some(8),
        };
        usage.merge_observation(&ModelUsage {
            count: 2,
            last_used_unix_secs: Some(30),
            tracking_started_unix_secs: Some(10),
            ..Default::default()
        });
        assert_eq!(usage.count, 4);
        assert_eq!(usage.last_used_unix_secs, Some(50));
        usage.merge_observation(&ModelUsage {
            count: 1,
            last_used_unix_secs: Some(60),
            tracking_started_unix_secs: Some(55),
            ..Default::default()
        });
        assert_eq!(usage.count, 1);
        assert_eq!(usage.selection_count, 9);
        usage.merge_observation(&ModelUsage {
            count: 100,
            tracking_started_unix_secs: Some(10),
            ..Default::default()
        });
        assert_eq!(usage.count, 1);
        assert_eq!(usage.last_used_unix_secs, Some(60));
    }

    #[test]
    fn usage_order_prefers_turns_then_recency_then_historical_selections() {
        let popular = ModelUsage {
            count: 2,
            last_used_unix_secs: Some(10),
            ..Default::default()
        };
        let recent = ModelUsage {
            count: 1,
            last_used_unix_secs: Some(20),
            ..Default::default()
        };
        let legacy = ModelUsage {
            selection_count: 100,
            last_selected_unix_secs: Some(30),
            ..Default::default()
        };
        let unused = ModelUsage::default();
        let mut entries = vec![
            None,
            Some(&unused),
            Some(&legacy),
            Some(&recent),
            Some(&popular),
        ];
        entries.sort_by(|a, b| compare_model_usage(*a, *b));
        assert_eq!(
            entries,
            vec![
                Some(&popular),
                Some(&recent),
                Some(&legacy),
                Some(&unused),
                None
            ]
        );
        assert!(compare_model_usage(Some(&popular), Some(&popular)).is_eq());
        let newer = ModelUsage {
            last_used_unix_secs: Some(11),
            ..popular.clone()
        };
        assert!(compare_model_usage(Some(&newer), Some(&popular)).is_lt());
    }

    #[test]
    fn usage_dto_defaults_missing_metadata_without_inventing_history() {
        let usage: ModelUsage = serde_json::from_str("{}").unwrap();
        assert_eq!(usage, ModelUsage::default());
        assert_eq!(usage.tracking_started_unix_secs, None);
    }
