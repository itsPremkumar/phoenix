// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evals\src\compress.rs
// original inline module name: tests

    use super::*;

    fn turns(count: usize) -> Vec<Turn> {
        (0..count)
            .map(|index| Turn::new("human", format!("turn {index}")))
            .collect()
    }

    #[test]
    fn a_short_trajectory_is_left_alone() {
        let config = CompressConfig::default();
        let compressed = compress(&turns(4), &config, plain_summary);
        assert_eq!(compressed.head.len(), 4);
        assert!(compressed.summary.is_none());
        assert!(compressed.tail.is_empty());
    }

    #[test]
    fn a_long_trajectory_keeps_its_head_and_tail() {
        let config = CompressConfig::default();
        let compressed = compress(&turns(30), &config, plain_summary);
        assert_eq!(compressed.head.len(), config.head_turns);
        assert_eq!(compressed.tail.len(), config.tail_turns);
        assert!(compressed.summary.is_some());
        assert_eq!(compressed.summarised_turns, 30 - 10);
    }

    #[test]
    fn the_summary_is_bounded() {
        let config = CompressConfig {
            max_summary_chars: 100,
            ..Default::default()
        };
        let long: Vec<Turn> = (0..30)
            .map(|index| Turn::new("human", "x".repeat(500)))
            .collect();
        let compressed = compress(&long, &config, plain_summary);
        assert!(compressed.summary.unwrap().chars().count() <= 100);
    }

    #[test]
    fn a_tool_result_stays_with_its_call() {
        let config = CompressConfig {
            head_turns: 2,
            tail_turns: 2,
            ..Default::default()
        };
        let mut trajectory = vec![Turn::new("system", "system"), Turn::new("human", "do it")];
        let mut call = Turn::new("assistant", "calling");
        call.tool_call = Some("call-1".into());
        trajectory.push(call);
        let mut result = Turn::new("tool", "the output");
        result.tool_call_id = Some("call-1".into());
        trajectory.push(result);
        trajectory.push(Turn::new("assistant", "done"));
        trajectory.push(Turn::new("human", "next"));

        let compressed = compress(&trajectory, &config, plain_summary);
        // The result is in the middle with its call, not alone at the start of the tail.
        let tail_ids: Vec<_> = compressed
            .tail
            .iter()
            .filter_map(|turn| turn.tool_call_id.clone())
            .collect();
        assert!(
            !tail_ids.contains(&"call-1".to_string()),
            "the tool result was separated from its call"
        );
    }

    #[test]
    fn the_compressed_trajectory_converts_back_to_turns() {
        let config = CompressConfig::default();
        let compressed = compress(&turns(30), &config, plain_summary);
        let round_trip = compressed.to_turns();
        assert_eq!(round_trip.len(), config.head_turns + 1 + config.tail_turns);
    }

    #[test]
    fn the_plain_summary_records_who_said_what() {
        let summary = plain_summary(&[Turn::new("human", "hello"), Turn::new("assistant", "hi")]);
        assert!(summary.contains("human: hello"));
        assert!(summary.contains("assistant: hi"));
    }
