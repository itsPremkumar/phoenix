// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\agent_state\sensory.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_ring_drops_the_oldest_entry_when_full() {
        let mut buffer = SensoryBuffer::new(2);
        buffer.push("one", "text", "s", 1_000, 0.5);
        buffer.push("two", "text", "s", 2_000, 0.5);
        buffer.push("three", "text", "s", 3_000, 0.5);
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.dropped(), 1);
        let texts: Vec<&str> = buffer.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, vec!["two", "three"]);
    }

    #[test]
    fn attend_prefers_term_overlap_and_recency() {
        let mut buffer = SensoryBuffer::new(8);
        let now = 100_000;
        buffer.push("rocksdb compaction finished", "tool_output", "t", now - 60_000, 0.2);
        buffer.push("unrelated chatter", "system", "s", now - 1_000, 0.5);
        buffer.push("rocksdb write amp noted", "tool_output", "t", now - 2_000, 0.5);
        let hits = buffer.attend(&["rocksdb".to_string()], 2, now);
        assert_eq!(hits.len(), 2);
        assert!(hits[0].text.contains("write amp"), "recent matching entry first");
        assert!(hits.iter().all(|e| e.text.contains("rocksdb")));
    }

    #[test]
    fn old_entries_lose_to_fresh_ones_without_terms() {
        let mut buffer = SensoryBuffer::new(8);
        let now = 1_000_000;
        buffer.push("stale", "text", "s", now - 120_000, 0.5);
        buffer.push("fresh", "text", "s", now - 1_000, 0.5);
        let hits = buffer.attend(&[], 1, now);
        assert_eq!(hits[0].text, "fresh");
    }

    #[test]
    fn promote_removes_what_it_returns() {
        let mut buffer = SensoryBuffer::new(8);
        let now = 10_000;
        buffer.push("target alpha", "text", "s", now - 100, 0.9);
        buffer.push("noise", "text", "s", now - 50, 0.1);
        let promoted = buffer.promote(&["alpha".to_string()], 1, now);
        assert_eq!(promoted.len(), 1);
        assert_eq!(promoted[0].text, "target alpha");
        assert_eq!(buffer.len(), 1);
        assert_eq!(buffer.entries[0].text, "noise");
    }

    #[test]
    fn render_fits_the_budget() {
        let entries = vec![
            SensoryEntry {
                text: "short".into(),
                modality: "text".into(),
                received_at_ms: 0,
                attention: 0.5,
                source: "s".into(),
            },
            SensoryEntry {
                text: "longer entry".into(),
                modality: "text".into(),
                received_at_ms: 1,
                attention: 0.5,
                source: "s".into(),
            },
        ];
        let text = render(&entries, 10);
        assert!(text.contains("short"));
        assert!(!text.contains("longer"));
    }
