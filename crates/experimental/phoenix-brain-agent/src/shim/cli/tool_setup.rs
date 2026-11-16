pub const HEADLESS_PREAMBLE: &str = r#"
# Headless session

You are running without an interactive surface. Your FINAL message is the
only thing the enclosing loop reads: finish your turn with a complete,
self-contained answer. Never end on a bare tool call, a partial result, or
a question you could resolve yourself with the tools available.
"#;
