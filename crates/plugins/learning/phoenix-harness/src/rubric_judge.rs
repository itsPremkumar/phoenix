//! A judge that grades a deliverable against the criteria the task itself names.
//!
//! The reference method's judges are per-benchmark programs. When a benchmark ships none, the
//! task file can carry its own criteria and this judge asks a model to apply them, which is
//! the same shape as the reference's LAB judge: criteria live with the task, the judge runs
//! after selection, and a judge failure is `None` -- never a zero, and never cached as one.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::Message;
use phoenix_models::{ChatRequest, ModelRouter};
use serde::{Deserialize, Serialize};

use crate::spec::Score;

/// Grades one deliverable against named criteria. `None` means the judge failed.
#[async_trait]
pub trait TaskJudge: Send + Sync {
    /// Grade one deliverable. `None` is a judge failure, not a zero.
    async fn score(
        &self,
        task_prompt: &str,
        criteria: &[String],
        deliverable: &str,
    ) -> Option<Score>;
}

/// A judge that asks a model to apply the task's own criteria, one verdict per criterion.
pub struct ModelRubricJudge {
    router: ModelRouter,
    model: Option<String>,
}

impl ModelRubricJudge {
    /// Build the judge. The model is the router's default when none is given.
    pub fn new(router: ModelRouter, model: Option<String>) -> Self {
        Self { router, model }
    }

    fn model(&self) -> String {
        self.model
            .clone()
            .or_else(|| self.router.default_model().map(str::to_string))
            .unwrap_or_default()
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct CriterionVerdict {
    #[serde(default)]
    criterion: String,
    verdict: String,
    #[serde(default)]
    #[allow(dead_code)]
    reason: String,
}

#[derive(Debug, Deserialize)]
struct VerdictBody {
    #[serde(default)]
    results: Vec<CriterionVerdict>,
}

#[async_trait]
impl TaskJudge for ModelRubricJudge {
    async fn score(
        &self,
        task_prompt: &str,
        criteria: &[String],
        deliverable: &str,
    ) -> Option<Score> {
        if criteria.is_empty() {
            return None;
        }
        let model = self.model();
        if model.is_empty() {
            return None;
        }
        let numbered: Vec<String> = criteria
            .iter()
            .enumerate()
            .map(|(index, criterion)| format!("{}. {criterion}", index + 1))
            .collect();
        let mission = format!(
            "# YOUR JOB\n\nYou are judging one deliverable against named criteria. Apply each \
             criterion to the deliverable on its own merits and be strict: a criterion the \
             deliverable does not demonstrably satisfy is a FAIL.\n\n# THE TASK\n\n{task_prompt}\n\
             \n# THE CRITERIA\n\n{}\n\n# THE DELIVERABLE\n\n{deliverable}\n\n# OUTPUT FORMAT\n\n\
             Reply with ONE JSON object and nothing else:\n\n\
             {{\"results\": [{{\"criterion\": \"<the criterion, quoted>\", \"verdict\": \
             \"pass\"|\"fail\", \"reason\": \"<one line>\"}}, ...]}}\n\n\
             One entry per criterion, in order. A judge that cannot decide a criterion still \
             emits an entry, with a reason saying what was missing.",
            numbered.join("\n")
        );
        let request = ChatRequest::new(
            model,
            vec![
                Message::system(
                    "You are a strict, literal grader. You judge only what is written in the \
                     deliverable against the criteria given. Reply with exactly one JSON object.",
                ),
                Message::user(mission),
            ],
        );
        let response = self.router.complete_with(&request, None).await.ok()?;
        parse_verdicts(&response.content, criteria.len())
    }
}

/// Parse the verdict JSON out of a judge reply, leniently about the surrounding prose.
///
/// The count must match the criteria exactly: a judge that answered fewer or more entries has
/// not judged this deliverable, and a partial judgement must not be served as a score. An
/// empty criterion list has nothing to judge, so it is never a score either.
fn parse_verdicts(text: &str, n_criteria: usize) -> Option<Score> {
    if n_criteria == 0 {
        return None;
    }
    let body = extract_json_object(text)?;
    let parsed: VerdictBody = serde_json::from_str(body).ok()?;
    if parsed.results.len() != n_criteria {
        return None;
    }
    let passed = parsed
        .results
        .iter()
        .filter(|verdict| verdict.verdict.eq_ignore_ascii_case("pass"))
        .count() as u64;
    Some(Score {
        n_passed: Some(passed),
        n_criteria: Some(n_criteria as u64),
        all_pass: passed as usize == n_criteria,
        raw: serde_json::json!({
            "judge": "model_rubric",
            "results": parsed.results,
        }),
    })
}

/// The first balanced JSON object in a reply, tolerating fences and preamble.
fn extract_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, ch) in text[start..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '{' if !in_string => depth += 1,
            '}' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start..=start + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Convenience: an `Arc<dyn TaskJudge>`.
pub fn shared(judge: impl TaskJudge + 'static) -> Arc<dyn TaskJudge> {
    Arc::new(judge)
}

/// Serialize a judge's verdict for the audit trail.
pub fn verdict_record(task_id: &str, score: &Score) -> String {
    serde_json::json!({ "task_id": task_id, "score": score }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score_of(text: &str, n: usize) -> Option<Score> {
        parse_verdicts(text, n)
    }

    #[test]
    fn a_clean_verdict_parses() {
        let score = score_of(
            r#"{"results": [{"criterion": "a", "verdict": "pass", "reason": "x"},
                             {"criterion": "b", "verdict": "fail", "reason": "y"}]}"#,
            2,
        )
        .unwrap();
        assert_eq!(score.n_passed, Some(1));
        assert_eq!(score.n_criteria, Some(2));
        assert!(!score.all_pass);
        assert_eq!(score.raw["judge"], "model_rubric");
    }

    #[test]
    fn a_fenced_or_preamble_reply_parses() {
        let score = score_of(
            "Here is my judgement:\n```json\n{\"results\": [{\"criterion\": \"a\", \
             \"verdict\": \"PASS\", \"reason\": \"ok\"}]}\n```",
            1,
        )
        .unwrap();
        assert_eq!(score.n_passed, Some(1));
        assert!(score.all_pass);
    }

    #[test]
    fn a_partial_judgement_is_not_a_score() {
        assert!(score_of(r#"{"results": [{"criterion": "a", "verdict": "pass"}]}"#, 2).is_none());
        assert!(score_of("the judge could not decide", 1).is_none());
        assert!(score_of(r#"{"results": []}"#, 0).is_none());
    }

    #[test]
    fn braces_inside_strings_do_not_confuse_the_extractor() {
        let body = r#"{"results": [{"criterion": "a {nested} brace", "verdict": "pass",
                     "reason": "said {\"hello\"}"}]}"#;
        let score = score_of(body, 1).unwrap();
        assert_eq!(score.n_passed, Some(1));
    }
}
