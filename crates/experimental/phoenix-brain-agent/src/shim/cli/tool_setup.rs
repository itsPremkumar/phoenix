//! Headless tool setup — the preamble and tool-surface rules a spawned or
//! resumed subagent session starts with (#129).

/// The final-message law every headless session re-asserts on resume: the
/// enclosing loop reads only the final message, so the subagent must not
/// end its turn on a bare tool call or a partial answer.
pub const HEADLESS_PREAMBLE: &str = r#"
# Headless session

You are running without an interactive surface. Your FINAL message is the
only thing the enclosing loop reads: finish your turn with a complete,
self-contained answer. Never end on a bare tool call, a partial result, or
a question you could resolve yourself with the tools available.
"#;
