use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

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
    Other,
}

impl SessionCategory {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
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

    #[must_use]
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

    fn signals(self) -> &'static [&'static str] {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionClassification {
    pub category: SessionCategory,
    pub confidence: f64,
    pub matched: Vec<String>,
    pub alternative: Option<SessionCategory>,
}

fn count_as_f64(count: usize) -> f64 {
    // `f64::from(u32)` is exact; counts above u32::MAX saturate, which no real
    // session text reaches.
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

fn count_signals(haystack: &str, signals: &[&str]) -> (usize, Vec<String>) {
    let mut matched = Vec::new();
    for signal in signals {
        if haystack.contains(signal) {
            matched.push((*signal).to_string());
        }
    }
    (matched.len(), matched)
}

#[must_use]
pub fn classify(text: &str) -> SessionClassification {
    let haystack = text.to_lowercase();
    let mut candidates: Vec<(SessionCategory, usize, f64, Vec<String>)> = Vec::new();
    for category in SessionCategory::all() {
        if *category == SessionCategory::Other {
            continue;
        }
        let (hits, matched) = count_signals(&haystack, category.signals());
        if hits == 0 {
            continue;
        }
        let confidence =
            (count_as_f64(hits) / (count_as_f64(haystack.len()) / 400.0).max(1.0)).min(1.0);
        candidates.push((*category, hits, confidence, matched));
    }
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.1));

    let Some((category, _, confidence, matched)) = candidates.first().cloned() else {
        return SessionClassification {
            category: SessionCategory::Other,
            confidence: 0.0,
            matched: Vec::new(),
            alternative: None,
        };
    };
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsagePeriod {
    Today,
    Week,
    Month,
    AllTime,
}

impl UsagePeriod {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "today" | "day" => UsagePeriod::Today,
            "week" => UsagePeriod::Week,
            "month" => UsagePeriod::Month,
            "all" | "all_time" | "all-time" => UsagePeriod::AllTime,
            _ => return None,
        })
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            UsagePeriod::Today => "today",
            UsagePeriod::Week => "week",
            UsagePeriod::Month => "month",
            UsagePeriod::AllTime => "all",
        }
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn start(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            UsagePeriod::Today => Some(now - Duration::hours(24)),
            UsagePeriod::Week => Some(now - Duration::days(7)),
            UsagePeriod::Month => Some(now - Duration::days(30)),
            UsagePeriod::AllTime => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelUsage {
    pub model: String,
    pub provider: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub cost_micros: i64,
    pub cache_efficiency: f64,
    pub average_latency_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategoryUsage {
    pub category: SessionCategory,
    pub sessions: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_micros: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageDashboard {
    pub period: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub cost_micros: i64,
    pub cache_efficiency: f64,
    pub models: Vec<ModelUsage>,
    pub categories: Vec<CategoryUsage>,
    pub daily: Vec<DailyUsage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyUsage {
    pub day: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_micros: i64,
}

#[must_use]
pub fn cache_efficiency(input_tokens: i64, cached_input_tokens: i64) -> f64 {
    if input_tokens <= 0 {
        return 0.0;
    }
    #[expect(
        clippy::cast_precision_loss,
        clippy::as_conversions,
        reason = "token counts have no exact integer-to-f64 conversion; the ratio is clamped to 0..=1"
    )]
    let share = cached_input_tokens as f64 / input_tokens as f64;
    share.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bug_session_is_classified_as_a_bug_fix() {
        let classification = classify("there is a crash in the parser, the error is a panic");
        assert_eq!(classification.category, SessionCategory::BugFix);
        assert!(classification.confidence > 0.0);
        assert_ne!(classification.matched.len(), 0);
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
