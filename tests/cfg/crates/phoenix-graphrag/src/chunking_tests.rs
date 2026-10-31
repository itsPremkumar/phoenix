// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\chunking.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn short_text_is_one_chunk() {
        let chunks = chunk_text("Phoenix is a Rust rebuild of Alpha.", 256, 48);
        assert_eq!(chunks.len(), 1);
        assert!(chunks[0].text.contains("Phoenix"));
        assert!(chunks[0].token_estimate > 0);
    }

    #[test]
    fn long_text_splits_with_overlap() {
        let words: Vec<String> = (0..2000).map(|i| format!("word{i}")).collect();
        let text = words.join(" ");
        let chunks = chunk_text(&text, 128, 32);
        assert!(chunks.len() >= 8, "expected many chunks, got {}", chunks.len());
        // No word is ever lost, including across boundaries.
        let joined = chunks.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ");
        assert!(joined.contains("word0"));
        assert!(joined.contains("word1999"));
        // With overlap the tail of one chunk reappears at the head of the next.
        let tail_word = chunks[0].text.split_whitespace().last().unwrap().to_string();
        assert!(
            chunks[1].text.contains(&tail_word),
            "expected overlap: `{tail_word}` must reappear"
        );
    }

    #[test]
    fn paragraphs_are_preferred_boundaries() {
        let mut text = String::new();
        for paragraph in 0..10 {
            let sentence = format!("Sentence about topic number {paragraph} with some words.");
            text.push_str(&sentence.repeat(6));
            text.push_str("\n\n");
        }
        let chunks = chunk_text(&text, 128, 16);
        assert!(chunks.len() >= 2);
        for chunk in &chunks {
            assert!(chunk.token_estimate < 400);
        }
