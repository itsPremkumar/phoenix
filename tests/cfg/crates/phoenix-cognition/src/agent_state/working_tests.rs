// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\agent_state\working.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn estimate_tokens_is_roughly_four_bytes() {
        assert_eq!(estimate_tokens(""), 1);
        assert_eq!(estimate_tokens("abcd"), 2);
        assert_eq!(estimate_tokens("a".repeat(400).as_str()), 101);
    }

    #[test]
    fn push_evicts_oldest_unpinned_when_over_budget() {
        let mut set = WorkingSet::new("agent", "task");
        let evicted = set.push("first", &"x".repeat(200), false, 1024);
        assert!(evicted.is_empty());
        let evicted = set.push("second", &"y".repeat(200), false, 1024);
        assert!(evicted.is_empty());
        // This one crosses the budget; the oldest unpinned ("first") is evicted.
        let evicted = set.push("third", &"z".repeat(200), false, 1024);
        assert_eq!(evicted.len(), 1);
        assert_eq!(evicted[0].key, "first");
        let keys: Vec<&str> = set
            .pages
            .iter()
            .flat_map(|p| p.iter())
            .map(|e| e.key.as_str())
            .collect();
        assert_eq!(keys, vec!["second", "third"]);
    }

    #[test]
    fn pinned_entries_survive_the_budget() {
        let mut set = WorkingSet::new("agent", "task");
        set.push("invariant", "never delete the migration", true, 128);
        let evicted = set.push("noise", &"n".repeat(400), false, 128);
        // The noise itself may be evicted immediately, but the pin survives.
        let keys: Vec<&str> = set
            .pages
            .iter()
            .flat_map(|p| p.iter())
            .map(|e| e.key.as_str())
            .collect();
        assert!(keys.contains(&"invariant"));
        assert!(set.pinned_tokens > 0);
        assert!(!evicted.iter().any(|e| e.key == "invariant"));
    }

    #[test]
    fn render_marks_pins_and_fits_the_budget() {
        let mut set = WorkingSet::new("agent", "task");
        set.push("pin", "hold this", true, 4096);
        set.push("note", &"body ", false, 4096);
        let text = set.render(4096);
        assert!(text.contains("- [pinned] pin: hold this"));
        assert!(text.contains("- [note] note: body"));
        let trimmed = set.render(20);
        assert!(trimmed.len() <= 20);
    }

    #[test]
    fn total_tokens_sums_across_pages() {
        let mut set = WorkingSet::new("agent", "task");
        set.push("a", "12345678", false, 1_000_000); // 3 tokens
        set.pages.push(Vec::new());
        set.push("b", "12345678", false, 1_000_000); // 3 tokens
        assert_eq!(set.total_tokens(), 6);
    }
