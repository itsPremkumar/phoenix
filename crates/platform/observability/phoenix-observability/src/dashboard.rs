//! The usage dashboard.
//!
//! The runtime knows how many tokens every request cost and which model served it. What
//! it did not know was **what the tokens were spent on** — a session that cost a hundred
//! dollars is either a hard problem or a runaway loop, and the difference is visible in
//! the *kind* of work the session did.
//!
//! # The categorisation
//!
//! Every session is classified into one of ten kinds, from the words in its turns:
//!
//! | Kind | The words that suggest it |
//! |------|--------------------------|
//! | `development` | implement, add, build, write, refactor, fix |
//! | `bug_fix` | bug, error, crash, fail, regression, broken |
//! | `feature` | feature, support, implement, add, extend |
//! | `refactoring` | refactor, clean up, simplify, rename, extract |
//! | `testing` | test, spec, coverage, assert, fixture |
//! | `documentation` | document, readme, docstring, comment, explain |
//! | `ci_deploy` | deploy, release, pipeline, build, docker, publish |
//! | `performance` | performance, slow, optimise, speed, latency |
//! | `security` | security, vulnerability, exploit, permission, secret |
//! | `research` | investigate, compare, find out, explain, which |
//!
//! The classification is a **heuristic**, and the dashboard says so: it is a hint for
//! where to look, not a measurement. A session that did two things is classified by the
//! strongest signal, and the scores are reported so a reader can see how close the call
//! was.
//!
//! # The cache efficiency
//!
//! The dashboard reports the share of each model's tokens that came from the prompt
//! cache. A model with a high share is cheap; a model with none is paying full price for
//! a stable prefix.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// The kinds a session is classified into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionCategory {
    Development,
    BugFix,
    Feature,
    Refactoring,
    Testing,
    Documentation,
    CiDeploy,
    Performance,
    Security,
    Research,
    /// The session did not match any kind.
    Other,
}

impl SessionCategory {
    /// The category's name.
    pub fn as_str(&self) -> &'static str {
        match self {
            SessionCategory::Development => "development",
            SessionCategory::BugFix => "bug_fix",
            SessionCategory::Feature => "feature",
            SessionCategory::Refactoring => "refactoring",
            SessionCategory::Testing => "testing",
            SessionCategory::Documentation => "documentation",
            SessionCategory::CiDeploy => "ci_deploy",
            SessionCategory::Performance => "performance",
            SessionCategory::Security => "security",
            SessionCategory::Research => "research",
            SessionCategory::Other => "other",
        }
    }

    /// Every category, in the order the dashboard shows them.
    pub fn all() -> &'static [SessionCategory] {
        &[
            SessionCategory::Development,
            SessionCategory::BugFix,
            SessionCategory::Feature,
            SessionCategory::Refactoring,
            SessionCategory::Testing,
            SessionCategory::Documentation,
            SessionCategory::CiDeploy,
            SessionCategory::Performance,
            SessionCategory::Security,
            SessionCategory::Research,
            SessionCategory::Other,
        ]
    }

    /// The words that suggest the category.
    fn signals(&self) -> &'static [&'static str] {
        match self {
            SessionCategory::Development => &[
                "implement",
                "add",
                "build",
                "write",
                "create",
                "code",
                "function",
                "class",
            ],
            SessionCategory::BugFix => &[
                "bug",
                "error",
                "crash",
                "fail",
                "failing",
                "regression",
                "broken",
                "panic",
                "exception",
                "stack trace",
                "does not work",
                "not working",
            ],
            SessionCategory::Feature => &[
                "feature",
                "support for",
                "extend",
                "enhancement",
                "allow the",
                "add the ability",
            ],
            SessionCategory::Refactoring => &[
                "refactor",
                "clean up",
                "cleanup",
                "simplify",
                "rename",
                "extract",
                "deduplicate",
                "tidy",
            ],
            SessionCategory::Testing => &[
                "test",
                "tests",
                "spec",
                "coverage",
                "assert",
                "fixture",
                "mock",
                "integration",
                "unit test",
            ],
            SessionCategory::Documentation => &[
                "document",
                "documentation",
                "readme",
                "docstring",
                "comment",
                "changelog",
                "explain how",
            ],
            SessionCategory::CiDeploy => &[
                "deploy",
                "deployment",
                "release",
                "pipeline",
                "ci",
                "docker",
                "publish",
                "rollout",
                "kubernetes",
            ],
            SessionCategory::Performance => &[
                "performance",
                "slow",
                "optimise",
                "optimize",
                "speed up",
                "latency",
                "throughput",
                "memory usage",
            ],
            SessionCategory::Security => &[
                "security",
                "vulnerability",
                "exploit",
                "permission",
                "secret",
                "credential",
                "injection",
                "sanitise",
                "sanitize",
            ],
            SessionCategory::Research => &[
                "investigate",
                "compare",
                "find out",
                "why does",
                "which one",
                "research",
                "explore",
                "understand",
            ],
            SessionCategory::Other => &[],
        }
    }
}

/// The classification of one session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionClassification {
    pub category: SessionCategory,
    /// How strongly the text matched the category, between 0 and 1.
    pub confidence: f64,
    /// The words that drove the classification.
    pub matched: Vec<String>,
    /// The runner-up, when the call was close.
    pub alternative: Option<SessionCategory>,
}

/// The words of one kind, in a lower-cased haystack.
fn count_signals(haystack: &str, signals: &[&str]) -> (usize, Vec<String>) {
    let mut matched = Vec::new();
    for signal in signals {
        if haystack.contains(signal) {
            matched.push((*signal).to_string());
        }
    }
    (matched.len(), matched)
}

/// Classify a session from the text of its turns.
///
/// The strongest signal wins. When two categories are equally strong, the tie is broken
/// by the order the categories are declared in, so the result is deterministic.
pub fn classify(text: &str) -> SessionClassification {
    let haystack = text.to_lowercase();
    // The candidates, strongest first. The order the categories are declared in breaks a
    // tie, so the result is deterministic.
    let mut candidates: Vec<(SessionCategory, usize, f64, Vec<String>)> = Vec::new();
    for category in SessionCategory::all() {
        if *category == SessionCategory::Other {
            continue;
        }
        let (hits, matched) = count_signals(&haystack, category.signals());
        if hits == 0 {
            continue;
        }
        // The confidence falls as the text gets longer: a single word in a long session
        // is weaker evidence than a single word in a short one.
        let confidence = (hits as f64 / (haystack.len() as f64 / 400.0).max(1.0)).min(1.0);
        candidates.push((*category, hits, confidence, matched));
    }
    candidates.sort_by(|left, right| right.1.cmp(&left.1));

    let Some((category, _, confidence, matched)) = candidates.first().cloned() else {
        return SessionClassification {
            category: SessionCategory::Other,
            confidence: 0.0,
            matched: Vec::new(),
            alternative: None,
        };
    };
    // The alternative is the runner-up, when the call was close.
    let alternative = candidates
        .get(1)
        .filter(|(_, _, alternative_confidence, _)| *alternative_confidence >= confidence * 0.8)
        .map(|(category, _, _, _)| *category);
    SessionClassification {
        category,
        confidence,
        matched,
        alternative,
    }
}

/// The period a report covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsagePeriod {
    Today,
    Week,
    Month,
    AllTime,
}

impl UsagePeriod {
    /// The period, from its name.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "today" | "day" => UsagePeriod::Today,
            "week" => UsagePeriod::Week,
            "month" => UsagePeriod::Month,
            "all" | "all_time" | "all-time" => UsagePeriod::AllTime,
            _ => return None,
        })
    }

    /// The period's name.
    pub fn as_str(&self) -> &'static str {
        match self {
            UsagePeriod::Today => "today",
            UsagePeriod::Week => "week",
            UsagePeriod::Month => "month",
            UsagePeriod::AllTime => "all",
        }
    }

    /// The start of the period, relative to now.
    pub fn start(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            UsagePeriod::Today => Some(now - Duration::hours(24)),
            UsagePeriod::Week => Some(now - Duration::days(7)),
            UsagePeriod::Month => Some(now - Duration::days(30)),
            UsagePeriod::AllTime => None,
        }
    }
}

/// One row of the dashboard: the usage of one model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelUsage {
    pub model: String,
    pub provider: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub cost_micros: i64,
    /// The share of the input tokens that came from the prompt cache, between 0 and 1.
    pub cache_efficiency: f64,
    /// The average latency of the model's requests, in milliseconds.
    pub average_latency_ms: i64,
}

/// One row of the dashboard: the usage of one category of work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategoryUsage {
    pub category: SessionCategory,
    pub sessions: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_micros: i64,
}

/// The whole dashboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageDashboard {
    pub period: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub cost_micros: i64,
    /// The share of the input tokens that came from the prompt cache.
    pub cache_efficiency: f64,
    /// The usage per model.
    pub models: Vec<ModelUsage>,
    /// The usage per category of work.
    pub categories: Vec<CategoryUsage>,
    /// The daily activity, oldest first.
    pub daily: Vec<DailyUsage>,
}

/// One day of activity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyUsage {
    /// The day, as `YYYY-MM-DD`.
    pub day: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_micros: i64,
}

/// The share of the tokens that came from the cache.
pub fn cache_efficiency(input_tokens: i64, cached_input_tokens: i64) -> f64 {
    if input_tokens <= 0 {
        return 0.0;
    }
    (cached_input_tokens as f64 / input_tokens as f64).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bug_session_is_classified_as_a_bug_fix() {
        let classification = classify("there is a crash in the parser, the error is a panic");
        assert_eq!(classification.category, SessionCategory::BugFix);
        assert!(classification.confidence > 0.0);
        assert!(!classification.matched.is_empty());
    }

    #[test]
    fn a_test_session_is_classified_as_testing() {
        let classification = classify("add a unit test for the parser and check the coverage");
        assert_eq!(classification.category, SessionCategory::Testing);
    }

    #[test]
    fn a_session_with_no_signal_is_other() {
        let classification = classify("hello");
        assert_eq!(classification.category, SessionCategory::Other);
        assert_eq!(classification.confidence, 0.0);
    }

    #[test]
    fn the_classification_is_deterministic() {
        let text = "fix the bug and add a test";
        assert_eq!(classify(text), classify(text));
    }

    #[test]
    fn the_periods_parse_and_have_a_start() {
        assert_eq!(UsagePeriod::parse("week"), Some(UsagePeriod::Week));
        assert_eq!(UsagePeriod::parse("nonsense"), None);
        let now = Utc::now();
        assert!(UsagePeriod::AllTime.start(now).is_none());
        assert!(UsagePeriod::Today.start(now).is_some());
    }

    #[test]
    fn the_cache_efficiency_is_a_share() {
        assert!((cache_efficiency(100, 25) - 0.25).abs() < f64::EPSILON);
        assert_eq!(cache_efficiency(0, 0), 0.0);
        assert_eq!(cache_efficiency(100, 200), 1.0);
    }
}
