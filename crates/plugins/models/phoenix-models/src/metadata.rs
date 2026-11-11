//! Model metadata.
//!
//! Two numbers matter for a correct turn: how large the model's context window is, and what
//! a token costs. Without them the agent compacts on a guess, and a run's cost is unknown.
//!
//! Phoenix never *infers* a capability from a model's name — that is the rule the capability
//! table already follows. But a context window and a price are facts about a published
//! model, and a curated table of them is exactly the same kind of verified knowledge. What
//! Phoenix will not do is guess: a model that is not in the table has an unknown window, not
//! an assumed one.

use serde::{Deserialize, Serialize};

/// What is known about one model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ModelMetadata {
    /// The model's context window, in tokens.
    pub context_window: u32,
    /// The largest answer the model produces, in tokens.
    pub max_output_tokens: u32,
    /// The price of a million input tokens.
    pub input_per_million: f64,
    /// The price of a million output tokens.
    pub output_per_million: f64,
    /// The price of a million cached input tokens, when the provider discounts them.
    pub cached_input_per_million: Option<f64>,
}

/// A row of the curated table.
struct Row {
    provider: &'static str,
    upstream: &'static str,
    context_window: u32,
    max_output_tokens: u32,
    input_per_million: f64,
    output_per_million: f64,
    cached_input_per_million: Option<f64>,
}

/// The curated table.
///
/// Only models whose context window and pricing are published are listed. A model that is
/// not here has an *unknown* window, and the agent falls back to its configured value.
fn table() -> Vec<Row> {
    vec![
        Row {
            provider: "openai",
            upstream: "gpt-4o",
            context_window: 128_000,
            max_output_tokens: 16_384,
            input_per_million: 2.50,
            output_per_million: 10.00,
            cached_input_per_million: Some(1.25),
        },
        Row {
            provider: "openai",
            upstream: "gpt-4o-mini",
            context_window: 128_000,
            max_output_tokens: 16_384,
            input_per_million: 0.15,
            output_per_million: 0.60,
            cached_input_per_million: Some(0.075),
        },
        Row {
            provider: "openai",
            upstream: "gpt-4.1",
            context_window: 1_047_576,
            max_output_tokens: 32_768,
            input_per_million: 2.00,
            output_per_million: 8.00,
            cached_input_per_million: Some(0.50),
        },
        Row {
            provider: "openai",
            upstream: "gpt-4.1-mini",
            context_window: 1_047_576,
            max_output_tokens: 32_768,
            input_per_million: 0.40,
            output_per_million: 1.60,
            cached_input_per_million: Some(0.10),
        },
        Row {
            provider: "openai",
            upstream: "o3",
            context_window: 200_000,
            max_output_tokens: 100_000,
            input_per_million: 2.00,
            output_per_million: 8.00,
            cached_input_per_million: Some(0.50),
        },
        Row {
            provider: "anthropic",
            upstream: "claude-sonnet-4-5",
            context_window: 200_000,
            max_output_tokens: 64_000,
            input_per_million: 3.00,
            output_per_million: 15.00,
            cached_input_per_million: Some(0.30),
        },
        Row {
            provider: "anthropic",
            upstream: "claude-opus-4-1",
            context_window: 200_000,
            max_output_tokens: 32_000,
            input_per_million: 15.00,
            output_per_million: 75.00,
            cached_input_per_million: Some(1.50),
        },
        Row {
            provider: "anthropic",
            upstream: "claude-3-5-haiku",
            context_window: 200_000,
            max_output_tokens: 8_192,
            input_per_million: 0.80,
            output_per_million: 4.00,
            cached_input_per_million: Some(0.08),
        },
        Row {
            provider: "google",
            upstream: "gemini-2.0-flash",
            context_window: 1_048_576,
            max_output_tokens: 8_192,
            input_per_million: 0.10,
            output_per_million: 0.40,
            cached_input_per_million: Some(0.025),
        },
        Row {
            provider: "google",
            upstream: "gemini-2.5-pro",
            context_window: 1_048_576,
            max_output_tokens: 65_536,
            input_per_million: 1.25,
            output_per_million: 10.00,
            cached_input_per_million: Some(0.31),
        },
        Row {
            provider: "deepseek",
            upstream: "deepseek-chat",
            context_window: 128_000,
            max_output_tokens: 8_192,
            input_per_million: 0.27,
            output_per_million: 1.10,
            cached_input_per_million: Some(0.07),
        },
        Row {
            provider: "deepseek",
            upstream: "deepseek-reasoner",
            context_window: 128_000,
            max_output_tokens: 65_536,
            input_per_million: 0.55,
            output_per_million: 2.19,
            cached_input_per_million: Some(0.14),
        },
        Row {
            provider: "ollama",
            upstream: "llama3.1",
            context_window: 131_072,
            max_output_tokens: 8_192,
            input_per_million: 0.0,
            output_per_million: 0.0,
            cached_input_per_million: None,
        },
        Row {
            provider: "ollama",
            upstream: "gpt-oss:20b",
            context_window: 131_072,
            max_output_tokens: 32_768,
            input_per_million: 0.0,
            output_per_million: 0.0,
            cached_input_per_million: None,
        },
    ]
}

/// The metadata of one model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lookup {
    /// The model is in the table.
    Known(ModelMetadata),
    /// The model is not in the table.
    Unknown,
}

impl Lookup {
    /// The metadata, when it is known.
    pub fn metadata(&self) -> Option<ModelMetadata> {
        match self {
            Lookup::Known(metadata) => Some(*metadata),
            Lookup::Unknown => None,
        }
    }
}

/// Look up a model's metadata by its provider and upstream name.
///
/// The provider is matched first. A model that is listed under several providers is
/// resolved by the provider, so the same upstream name on two providers can have two
/// different windows.
pub fn lookup(provider: &str, upstream: &str) -> Lookup {
    let provider = provider.trim().to_lowercase();
    let upstream = upstream.trim().to_lowercase();
    for row in table() {
        if row.provider == provider && row.upstream == upstream {
            return Lookup::Known(ModelMetadata {
                context_window: row.context_window,
                max_output_tokens: row.max_output_tokens,
                input_per_million: row.input_per_million,
                output_per_million: row.output_per_million,
                cached_input_per_million: row.cached_input_per_million,
            });
        }
    }
    Lookup::Unknown
}

/// Look up a model by its upstream name alone.
///
/// A name can belong to more than one provider, so the first match is returned and the
/// caller is told which provider it came from.
pub fn lookup_by_name(upstream: &str) -> Option<(String, ModelMetadata)> {
    let upstream = upstream.trim().to_lowercase();
    for row in table() {
        if row.upstream == upstream {
            return Some((
                row.provider.to_string(),
                ModelMetadata {
                    context_window: row.context_window,
                    max_output_tokens: row.max_output_tokens,
                    input_per_million: row.input_per_million,
                    output_per_million: row.output_per_million,
                    cached_input_per_million: row.cached_input_per_million,
                },
            ));
        }
    }
    None
}

/// Estimate a token count from a character count.
///
/// The ratio is the one the reference uses. It is an estimate, and it is used only to decide
/// when to compact — never to bill. Delegates to the workspace-canonical
/// [`phoenix_agent_types::usage::estimate_tokens_from_chars`].
pub fn estimate_tokens(chars: usize) -> usize {
    phoenix_agent_types::usage::estimate_tokens_from_chars(chars)
}

/// Estimate a character count from a token count.
pub fn estimate_chars(tokens: usize) -> usize {
    tokens.saturating_mul(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_model_is_found() {
        let metadata = lookup("openai", "gpt-4o").metadata().unwrap();
        assert_eq!(metadata.context_window, 128_000);
        assert_eq!(metadata.input_per_million, 2.50);
    }

    #[test]
    fn an_unknown_model_is_unknown_rather_than_guessed() {
        assert_eq!(lookup("openai", "gpt-9-ultra"), Lookup::Unknown);
        assert!(lookup("nobody", "nothing").metadata().is_none());
    }

    #[test]
    fn the_provider_disambiguates_the_same_upstream_name() {
        // A model listed under two providers resolves by the provider.
        assert!(lookup("openai", "gpt-4o").metadata().is_some());
        assert!(lookup("someone-else", "gpt-4o").metadata().is_none());
    }

    #[test]
    fn a_model_is_found_by_its_name_alone() {
        let (provider, metadata) = lookup_by_name("claude-sonnet-4-5").unwrap();
        assert_eq!(provider, "anthropic");
        assert_eq!(metadata.context_window, 200_000);
    }

    #[test]
    fn a_local_model_has_no_price() {
        let metadata = lookup("ollama", "llama3.1").metadata().unwrap();
        assert_eq!(metadata.input_per_million, 0.0);
    }

    #[test]
    fn the_token_estimate_is_about_four_characters_each() {
        assert_eq!(estimate_tokens(400), 100);
        assert_eq!(estimate_chars(100), 400);
    }

    #[test]
    fn the_table_has_no_duplicate_provider_and_model_pairs() {
        let mut seen = std::collections::BTreeSet::new();
        for row in table() {
            assert!(
                seen.insert((row.provider, row.upstream)),
                "the table lists `{}` twice",
                row.upstream
            );
        }
    }

    #[test]
    fn every_row_has_a_sane_context_window() {
        for row in table() {
            assert!(row.context_window >= 8_192, "{}", row.upstream);
            assert!(row.max_output_tokens > 0, "{}", row.upstream);
        }
    }
}
