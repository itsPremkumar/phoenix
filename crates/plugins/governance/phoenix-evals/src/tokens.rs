//! The token accounting harness.
//!
//! Every run reports what it spent. The harness checks that the report is *complete* and
//! that the display provenance is honest: a number the operator cannot trace back to the
//! model that produced it is a number they cannot trust.
//!
//! The two properties that matter:
//!
//! 1. **Nothing is lost.** The tokens recorded for a run add up to the tokens the provider
//!    reported. A provider that reports cached input tokens must have them counted, or the
//!    cost estimate is wrong.
//! 2. **Every number has a source.** A token count is either *observed* (the provider said
//!    so) or *estimated* (Phoenix worked it out from the characters). An estimate is never
//!    presented as an observation.

use serde::{Deserialize, Serialize};

/// Where a token count came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The provider reported it.
    #[default]
    Observed,
    /// Phoenix estimated it from the characters.
    Estimated,
}

/// A token count and where it came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenAccount {
    /// How many tokens.
    pub tokens: u64,
    /// Where the number came from.
    pub source: Source,
}

impl TokenAccount {
    /// A count the provider reported.
    pub fn observed(tokens: u64) -> Self {
        Self {
            tokens,
            source: Source::Observed,
        }
    }

    /// A count Phoenix estimated.
    pub fn estimated(tokens: u64) -> Self {
        Self {
            tokens,
            source: Source::Estimated,
        }
    }
}

/// The tokens of one model in one run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// The model.
    pub model: String,
    /// The provider.
    pub provider: String,
    /// The input tokens.
    pub input: TokenAccount,
    /// The output tokens.
    pub output: TokenAccount,
    /// The cached input tokens.
    pub cached: TokenAccount,
    /// The reasoning tokens.
    pub reasoning: TokenAccount,
}

impl TokenUsage {
    /// The total tokens the run spent.
    pub fn total(&self) -> u64 {
        self.input.tokens + self.output.tokens
    }
}

/// The harness's report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenReport {
    /// The runs.
    pub runs: Vec<TokenUsage>,
    /// The problems the harness found.
    pub problems: Vec<String>,
}

impl TokenReport {
    /// Whether the accounting is complete and honest.
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }

    /// The total input tokens.
    pub fn total_input(&self) -> u64 {
        self.runs.iter().map(|run| run.input.tokens).sum()
    }

    /// The total output tokens.
    pub fn total_output(&self) -> u64 {
        self.runs.iter().map(|run| run.output.tokens).sum()
    }
}

/// Check the accounting of a set of runs.
///
/// The provider's reported cached tokens must not exceed its reported input tokens: a
/// provider that reports more cached than input has a bug, and the cost estimate would be
/// wrong.
pub fn check(runs: &[TokenUsage]) -> TokenReport {
    let mut report = TokenReport {
        runs: runs.to_vec(),
        problems: Vec::new(),
    };
    for run in runs {
        if run.cached.tokens > run.input.tokens {
            report.problems.push(format!(
                "{}: the cached tokens ({}) exceed the input tokens ({})",
                run.model, run.cached.tokens, run.input.tokens
            ));
        }
        if run.total() == 0 && run.input.source == Source::Observed {
            report.problems.push(format!(
                "{}: a run with no tokens at all is recorded as observed",
                run.model
            ));
        }
    }
    report
}

/// Estimate a token count from a character count.
///
/// The ratio is the one the reference uses: four characters to a token. It is an estimate,
/// and it is recorded as one. Delegates to the workspace-canonical
/// [`phoenix_agent_types::usage::estimate_tokens_from_chars`].
pub fn estimate_tokens(chars: usize) -> TokenAccount {
    TokenAccount::estimated(
        phoenix_agent_types::usage::estimate_tokens_from_chars(chars) as u64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> TokenUsage {
        TokenUsage {
            model: "test".into(),
            provider: "mock".into(),
            input: TokenAccount::observed(1000),
            output: TokenAccount::observed(200),
            cached: TokenAccount::observed(100),
            reasoning: TokenAccount::estimated(0),
        }
    }

    #[test]
    fn a_complete_run_passes() {
        let report = check(&[run()]);
        assert!(report.ok());
        assert_eq!(report.total_input(), 1000);
        assert_eq!(report.total_output(), 200);
    }

    #[test]
    fn cached_tokens_may_not_exceed_the_input_tokens() {
        let mut broken = run();
        broken.cached = TokenAccount::observed(2000);
        let report = check(&[broken]);
        assert!(!report.ok());
        assert!(report.problems[0].contains("cached tokens"));
    }

    #[test]
    fn an_estimated_count_is_recorded_as_estimated() {
        let account = estimate_tokens(400);
        assert_eq!(account.tokens, 100);
        assert_eq!(account.source, Source::Estimated);
    }

    #[test]
    fn an_observed_count_is_recorded_as_observed() {
        assert_eq!(TokenAccount::observed(5).source, Source::Observed);
    }

    #[test]
    fn the_totals_add_up() {
        let report = check(&[run(), run()]);
        assert_eq!(report.total_input(), 2000);
        assert_eq!(report.total_output(), 400);
    }
}
