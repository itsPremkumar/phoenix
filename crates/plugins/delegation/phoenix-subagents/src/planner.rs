use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedTask {
    pub index: usize,
    pub goal: String,
    #[serde(default)]
    pub requested_preset: Option<String>,
    #[serde(default)]
    pub requested_role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub preset: String,
    pub role: String,
    pub domain: String,
    pub strengths: Vec<String>,
    #[serde(default)]
    pub priority: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub index: usize,
    pub preset: Option<String>,
    pub matched_words: Vec<String>,
    pub score: u64,
    pub reason: String,
}

#[async_trait]
pub trait SubagentPlanner: Send + Sync {
    fn assign(&self, tasks: &[PlannedTask], candidates: &[Candidate]) -> Vec<Assignment>;

    fn planner_name(&self) -> &str {
        "planner"
    }
}

pub struct KeywordPanelPlanner;

impl KeywordPanelPlanner {
    const STOPWORDS: &[&str] = &[
        "the", "and", "for", "that", "with", "what", "was", "not", "are", "from", "this", "its",
        "has", "have", "into", "your", "you", "how", "about", "when", "which", "their", "them",
        "then", "than", "only", "also", "been", "were", "will", "would", "could", "should",
    ];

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
