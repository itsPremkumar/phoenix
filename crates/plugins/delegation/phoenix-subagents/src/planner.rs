//! The assignment planner: given tasks and available specialists, decide who
//! takes what.
//!
//! The default planner is the expert panel's philosophy, generalized: routing
//! is deterministic, explainable and refuse-happy. A task that matches no
//! specialist is routed to nobody, because a specialist who is chosen for no
//! reason is worse than no specialist — the caller sees the miss and names a
//! preset or role itself.
//!
//! [`SubagentPlanner`] is the port; [`KeywordPanelPlanner`] is the linked
//! default. A planner never grants permissions: it selects among candidates the
//! host already authorized.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// One task the planner may assign.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedTask {
    /// The task's position in the batch.
    pub index: usize,
    /// What the task must achieve.
    pub goal: String,
    /// An explicitly requested specialist, which wins over any scoring.
    #[serde(default)]
    pub requested_preset: Option<String>,
    #[serde(default)]
    pub requested_role: Option<String>,
}

/// One candidate specialist the planner may pick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    /// The preset id the candidate runs as.
    pub preset: String,
    /// The role the preset runs as.
    pub role: String,
    /// The domain the candidate works in, e.g. `"research"`.
    pub domain: String,
    /// The things the candidate is good at, e.g. `["citations", "sources"]`.
    pub strengths: Vec<String>,
    /// How urgently the candidate answers when it matches at all: a higher
    /// priority wins before any word score, so a task naming an audit reaches
    /// the security reviewer before a faster, weaker match.
    #[serde(default)]
    pub priority: u8,
}

/// One assignment decision, with the reasoning attached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    /// The task's index in the batch.
    pub index: usize,
    /// The preset chosen, or `None` when the planner routes to nobody.
    pub preset: Option<String>,
    /// The words that matched, for the explainable report.
    pub matched_words: Vec<String>,
    /// The score behind the choice (word overlap + priority), for the report.
    pub score: u64,
    /// Why the assignment was made (or not made), one human-readable line.
    pub reason: String,
}

/// The planner port. Implementations must be deterministic for a given input:
/// the same tasks and candidates always produce the same assignments.
#[async_trait]
pub trait SubagentPlanner: Send + Sync {
    /// Assign every task to at most one candidate. Assigning `preset: None`
    /// routes the task to nobody, which callers treat as a per-task refusal.
    fn assign(&self, tasks: &[PlannedTask], candidates: &[Candidate]) -> Vec<Assignment>;

    /// The planner's stable short name.
    fn planner_name(&self) -> &str {
        "planner"
    }
}

/// The deterministic keyword panel: a task goes to the candidate whose domain
/// and strengths name the most of the task's words, with priority breaking
/// ties in favour of the more urgent specialist. Words are lowercased; matches
/// are whole-word so `"code"` does not match `"codesmith"`.
pub struct KeywordPanelPlanner;

impl KeywordPanelPlanner {
    /// Filler words that never route a task on their own.
    const STOPWORDS: &[&str] = &[
        "the", "and", "for", "that", "with", "what", "was", "not", "are", "from", "this", "its",
        "has", "have", "into", "your", "you", "how", "about", "when", "which", "their", "them",
        "then", "than", "only", "also", "been", "were", "will", "would", "could", "should",
    ];

    /// The task's words, lowercased, deduplicated and stopword-free.
    fn task_words(goal: &str) -> Vec<String> {
        let mut words: Vec<String> = goal
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.len() >= 3)
            .map(|word| word.to_ascii_lowercase())
            .filter(|word| !Self::STOPWORDS.contains(&word.as_str()))
            .collect();
        words.sort();
        words.dedup();
        words
    }

    /// The words of `goal` that appear in `vocabulary` as whole words.
    fn matches(goal: &str, vocabulary: &str) -> Vec<String> {
        let vocab: Vec<String> = vocabulary
            .split(|c: char| !c.is_alphanumeric())
            .map(|word| word.to_ascii_lowercase())
            .collect();
        Self::task_words(goal)
            .into_iter()
            .filter(|word| vocab.contains(word))
            .collect()
    }

    /// The candidate's full vocabulary: domain plus strengths plus preset id.
    fn vocabulary(candidate: &Candidate) -> String {
        let mut parts = vec![candidate.domain.clone(), candidate.preset.clone()];
        parts.extend(candidate.strengths.iter().cloned());
        parts.join(" ")
    }
}

#[async_trait]
impl SubagentPlanner for KeywordPanelPlanner {
    fn assign(&self, tasks: &[PlannedTask], candidates: &[Candidate]) -> Vec<Assignment> {
        let mut assignments = Vec::with_capacity(tasks.len());
        for task in tasks {
            // An explicit request wins without scoring: the caller knew.
            if let Some(preset) = task
                .requested_preset
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                assignments.push(Assignment {
                    index: task.index,
                    preset: Some(preset.to_string()),
                    matched_words: Vec::new(),
                    score: u64::MAX,
                    reason: format!("requested explicitly as '{preset}'"),
                });
                continue;
            }
            let mut best: Option<(usize, u64, Vec<String>)> = None;
            for (position, candidate) in candidates.iter().enumerate() {
                let matched = Self::matches(&task.goal, &Self::vocabulary(candidate));
                if matched.is_empty() {
                    continue;
                }
                // Priority answers first; word overlap breaks ties.
                let score = u64::from(candidate.priority) * 1_000_000 + matched.len() as u64;
                let better = match &best {
                    None => true,
                    Some((_, best_score, _)) => score > *best_score,
                };
                if better {
                    best = Some((position, score, matched));
                }
            }
            match best {
                Some((position, score, matched_words)) => {
                    let candidate = &candidates[position];
                    assignments.push(Assignment {
                        index: task.index,
                        preset: Some(candidate.preset.clone()),
                        matched_words,
                        score,
                        reason: format!(
                            "matched the {} specialist on {}",
                            candidate.role,
                            if candidate.priority > 0 {
                                "priority and word overlap"
                            } else {
                                "word overlap"
                            }
                        ),
                    });
                }
                None => assignments.push(Assignment {
                    index: task.index,
                    preset: None,
                    matched_words: Vec::new(),
                    score: 0,
                    reason: "no specialist matched the task; the caller must name one".into(),
                }),
            }
        }
        assignments
    }

    fn planner_name(&self) -> &str {
        "keyword_panel"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        preset: &str,
        role: &str,
        domain: &str,
        strengths: &[&str],
        priority: u8,
    ) -> Candidate {
        Candidate {
            preset: preset.to_string(),
            role: role.to_string(),
            domain: domain.to_string(),
            strengths: strengths.iter().map(|s| s.to_string()).collect(),
            priority,
        }
    }

    fn task(index: usize, goal: &str) -> PlannedTask {
        PlannedTask {
            index,
            goal: goal.to_string(),
            requested_preset: None,
            requested_role: None,
        }
    }

    #[tokio::test]
    async fn scoring_picks_the_best_overlap_and_reports_the_words() {
        let planner = KeywordPanelPlanner;
        let candidates = vec![
            candidate(
                "coder",
                "coder",
                "implementation code files",
                &["diff", "refactor"],
                0,
            ),
            candidate(
                "deep-research",
                "researcher",
                "research evidence sources",
                &["citations", "sources"],
                0,
            ),
        ];
        let assignments = planner.assign(
            &[task(0, "Research the evidence for the citations rule")],
            &candidates,
        );
        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].preset.as_deref(), Some("deep-research"));
        assert!(
            assignments[0]
                .matched_words
                .contains(&"evidence".to_string()),
            "{:?}",
            assignments[0].matched_words
        );
        assert!(
            assignments[0].reason.contains("researcher"),
            "{:?}",
            assignments[0].reason
        );
    }

    #[tokio::test]
    async fn priority_wins_over_word_count() {
        let planner = KeywordPanelPlanner;
        let candidates = vec![
            candidate("fast-helper", "general", "code files diff", &[], 0),
            candidate("security-audit", "reviewer", "audit review", &[], 5),
        ];
        let assignments = planner.assign(&[task(0, "Audit the code")], &candidates);
        assert_eq!(assignments[0].preset.as_deref(), Some("security-audit"));
    }

    #[tokio::test]
    async fn an_unmatched_task_routes_to_nobody() {
        let planner = KeywordPanelPlanner;
        let assignments = planner.assign(
            &[task(0, "Quux the frobnicator")],
            &[candidate("coder", "coder", "code files", &["diff"], 0)],
        );
        assert_eq!(assignments[0].preset, None);
        assert!(assignments[0].reason.contains("no specialist matched"));
    }

    #[tokio::test]
    async fn an_explicit_request_wins_without_scoring() {
        let planner = KeywordPanelPlanner;
        let mut requested = task(0, "anything at all");
        requested.requested_preset = Some("planner".into());
        let assignments = planner.assign(
            &[requested],
            &[candidate("coder", "coder", "anything code", &[], 9)],
        );
        assert_eq!(assignments[0].preset.as_deref(), Some("planner"));
        assert_eq!(assignments[0].score, u64::MAX);
        assert!(assignments[0].reason.contains("requested explicitly"));
    }

    #[tokio::test]
    async fn assignments_are_deterministic() {
        let planner = KeywordPanelPlanner;
        let candidates = vec![
            candidate("a", "general", "alpha beta", &[], 1),
            candidate("b", "general", "alpha beta", &[], 1),
        ];
        let first = planner.assign(&[task(0, "alpha beta gamma")], &candidates);
        let second = planner.assign(&[task(0, "alpha beta gamma")], &candidates);
        assert_eq!(first, second, "the same input always assigns the same way");
    }
}
