// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\memo.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn estimates_are_memoized_and_identical_after_eviction() {
        let mut memo = TokenMemo::new();
        let text = "a fairly long piece of conversation text".repeat(10);
        let first = memo.get_or_estimate(&text, 2);
        assert_eq!(
            first.text_tokens,
            crate::metadata::estimate_tokens(text.chars().count()) as u64
        );
        assert_eq!(first.images, 2);
        assert_eq!(memo.len(), 1);
        // A second lookup is the same value (a hit).
        assert_eq!(memo.get_or_estimate(&text, 2), first);
        assert_eq!(memo.len(), 1);
        // The image count is part of the key.
        let other = memo.get_or_estimate(&text, 3);
        assert_eq!(other.images, 3);
        assert_eq!(memo.len(), 2);
        // Forgetting the text drops both rows.
        let dropped = memo.forget([&text]);
        assert_eq!(dropped, 2);
        assert!(memo.is_empty());
        // The same estimate recomputes after the forget — eviction never
        // changes a value.
        assert_eq!(memo.get_or_estimate(&text, 2), first);
    }

    #[test]
    fn the_cap_evicts_the_oldest_row() {
        let mut memo = TokenMemo::new();
        let first = "first text".to_string();
        memo.get_or_estimate(&first, 0);
        for index in 0..TOKENS_CACHE_MAX {
            memo.get_or_estimate(&format!("message body {index}"), 0);
        }
        assert_eq!(memo.len(), TOKENS_CACHE_MAX);
        // `first` was the oldest: it is gone.
        let before = memo.len();
        memo.get_or_estimate(&first, 0);
        assert_eq!(memo.len(), before, "a re-insert replaces an evicted row");
        assert_eq!(memo.len(), TOKENS_CACHE_MAX);
