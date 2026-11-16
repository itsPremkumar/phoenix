use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Observed,
    Estimated,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenAccount {
    pub tokens: u64,
    pub source: Source,
}

impl TokenAccount {
    pub fn observed(tokens: u64) -> Self {
        Self {
            tokens,
            source: Source::Observed,
        }
    }

    pub fn estimated(tokens: u64) -> Self {
        Self {
            tokens,
            source: Source::Estimated,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub model: String,
    pub provider: String,
    pub input: TokenAccount,
    pub output: TokenAccount,
    pub cached: TokenAccount,
    pub reasoning: TokenAccount,
}

impl TokenUsage {
    pub fn total(&self) -> u64 {
        self.input.tokens + self.output.tokens
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenReport {
    pub runs: Vec<TokenUsage>,
    pub problems: Vec<String>,
}

impl TokenReport {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }

    pub fn total_input(&self) -> u64 {
        self.runs.iter().map(|run| run.input.tokens).sum()
    }

    pub fn total_output(&self) -> u64 {
        self.runs.iter().map(|run| run.output.tokens).sum()
    }
}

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
