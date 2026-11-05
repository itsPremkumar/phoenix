//! Auto-Merge Eligibility and Branch Validation Engine.

use serde::{Deserialize, Serialize};

/// PR metadata required to evaluate auto-merge rules.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullRequestMetadata {
    pub number: u64,
    pub html_url: String,
    pub head_ref: String,
    pub head_sha: String,
    pub author: String,
    pub additions: u64,
    pub deletions: u64,
    pub ci_all_passing: bool,
    pub approved_by_human: bool,
    pub is_draft: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoMergeVerdict {
    Eligible,
    Ineligible(String),
}

pub struct AutoMergeValidator {
    max_line_changes: u64,
    agent_author: String,
}

impl AutoMergeValidator {
    pub fn new(agent_author: impl Into<String>, max_line_changes: u64) -> Self {
        Self {
            agent_author: agent_author.into(),
            max_line_changes,
        }
    }

    /// Evaluates whether a PR is authorized for automated merging.
    pub fn evaluate(&self, pr: &PullRequestMetadata, ticket_short_slug: &str) -> AutoMergeVerdict {
        if pr.is_draft {
            return AutoMergeVerdict::Ineligible("PR is marked as draft".into());
        }

        if !self.agent_author.is_empty() && pr.author != self.agent_author {
            return AutoMergeVerdict::Ineligible(format!(
                "PR author '{}' does not match configured agent identity '{}'",
                pr.author, self.agent_author
            ));
        }

        // Branch must match ticket slug: e.g. superagent/<ticket-slug>
        if !pr.head_ref.ends_with(ticket_short_slug) {
            return AutoMergeVerdict::Ineligible(format!(
                "PR branch '{}' does not match ticket short slug '{}'",
                pr.head_ref, ticket_short_slug
            ));
        }

        // Line threshold check (additions + deletions <= 200 lines)
        let total_changes = pr.additions + pr.deletions;
        if total_changes > self.max_line_changes {
            return AutoMergeVerdict::Ineligible(format!(
                "PR total changes ({} lines) exceeds maximum threshold of {} lines",
                total_changes, self.max_line_changes
            ));
        }

        // CI checks must all be passing
        if !pr.ci_all_passing {
            return AutoMergeVerdict::Ineligible(
                "One or more CI checks are failing or pending".into(),
            );
        }

        // Must have human approval
        if !pr.approved_by_human {
            return AutoMergeVerdict::Ineligible(
                "Missing required human review approval on head commit".into(),
            );
        }

        AutoMergeVerdict::Eligible
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_automerge_rules() {
        let validator = AutoMergeValidator::new("superagent-bot", 200);

        let pr = PullRequestMetadata {
            number: 42,
            html_url: "https://github.com/org/repo/pull/42".into(),
            head_ref: "superagent/fix-bug".into(),
            head_sha: "abcdef1".into(),
            author: "superagent-bot".into(),
            additions: 50,
            deletions: 30,
            ci_all_passing: true,
            approved_by_human: true,
            is_draft: false,
        };

        assert_eq!(
            validator.evaluate(&pr, "fix-bug"),
            AutoMergeVerdict::Eligible
        );

        // Exceed line changes (> 200)
        let mut pr_too_large = pr.clone();
        pr_too_large.additions = 250;
        assert!(matches!(
            validator.evaluate(&pr_too_large, "fix-bug"),
            AutoMergeVerdict::Ineligible(_)
        ));

        // Failing CI
        let mut pr_failing_ci = pr.clone();
        pr_failing_ci.ci_all_passing = false;
        assert!(matches!(
            validator.evaluate(&pr_failing_ci, "fix-bug"),
            AutoMergeVerdict::Ineligible(_)
        ));
    }
}
