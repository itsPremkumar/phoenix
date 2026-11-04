//! Fitness scoring: how a candidate is measured.
//!
//! The reference implementation scores with an LLM judge over three dimensions
//! (correctness, procedure following, conciseness) plus a length penalty, and combines them
//! into a weighted composite. It also ships a fast keyword-overlap heuristic used while the
//! optimiser is searching.
//!
//! Both are reproduced here. The heuristic is deterministic, which matters: a reproducible
//! benchmark cannot depend on a model call for every score.

use async_trait::async_trait;
use phoenix_core::Message;
use phoenix_models::{ChatRequest, ModelRouter};
use serde::{Deserialize, Serialize};

use crate::error::{EvolutionError, Result};

/// A multi-dimensional fitness score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FitnessScore {
    /// Did the output address the task? 0..1.
    pub correctness: f64,
    /// Did it follow the expected procedure? 0..1.
    pub procedure_following: f64,
    /// Was it appropriately concise? 0..1.
    pub conciseness: f64,
    /// A penalty for verbosity, 0..1 (0 means no penalty).
    pub length_penalty: f64,
    /// Textual feedback a reflection can act on.
    #[serde(default)]
    pub feedback: String,
}

impl Default for FitnessScore {
    fn default() -> Self {
        Self {
            correctness: 0.0,
            procedure_following: 0.0,
            conciseness: 0.0,
            length_penalty: 0.0,
            feedback: String::new(),
        }
    }
}

impl FitnessScore {
    /// The weighted composite score.
    ///
    /// The weights match the reference: correctness dominates, procedure following is second,
    /// conciseness is third, and the length penalty is subtracted.
    pub fn composite(&self) -> f64 {
        let raw = 0.5 * self.correctness + 0.3 * self.procedure_following + 0.2 * self.conciseness;
        (raw - self.length_penalty).clamp(0.0, 1.0)
    }

    /// The score with no dimension weighting: the mean of the three dimensions.
    pub fn mean(&self) -> f64 {
        ((self.correctness + self.procedure_following + self.conciseness) / 3.0).clamp(0.0, 1.0)
    }

    /// Apply the length penalty for an artifact of a given size.
    ///
    /// The penalty ramps from zero at 90% of the limit to 0.3 at the limit, matching the
    /// reference implementation.
    pub fn with_length_penalty(
        mut self,
        artifact_size: Option<usize>,
        max_size: Option<usize>,
    ) -> Self {
        if let (Some(size), Some(max)) = (artifact_size, max_size) {
            if max > 0 {
                let ratio = size as f64 / max as f64;
                if ratio > 0.9 {
                    self.length_penalty = ((ratio - 0.9) * 3.0).min(0.3);
                }
            }
        }
        self
    }
}

/// Scores an agent output against an example.
#[async_trait]
pub trait Judge: Send + Sync {
    /// Score one output.
    async fn score(
        &self,
        task_input: &str,
        expected_behavior: &str,
        agent_output: &str,
        skill_text: &str,
    ) -> Result<FitnessScore>;
}

/// A deterministic judge based on keyword overlap.
///
/// This is the reference implementation's `skill_fitness_metric`. It is used while the
/// optimiser is searching, because a model call per example per candidate is too expensive to
/// run for every comparison, and because a deterministic score keeps a benchmark reproducible.
#[derive(Debug, Clone, Default)]
pub struct HeuristicJudge;

impl HeuristicJudge {
    /// Score an output without a provider call.
    pub fn score_static(&self, expected_behavior: &str, agent_output: &str) -> f64 {
        if agent_output.trim().is_empty() {
            return 0.0;
        }
        let expected: std::collections::BTreeSet<String> = expected_behavior
            .split_whitespace()
            .map(|word| word.to_lowercase())
            .collect();
        if expected.is_empty() {
            // Without a rubric there is nothing to overlap with, so any non-empty output scores
            // the base value.
            return 0.5;
        }
        let produced: std::collections::BTreeSet<String> = agent_output
            .split_whitespace()
            .map(|word| word.to_lowercase())
            .collect();
        let overlap = expected.intersection(&produced).count() as f64 / expected.len() as f64;
        (0.3 + 0.7 * overlap).clamp(0.0, 1.0)
    }
}

#[async_trait]
impl Judge for HeuristicJudge {
    async fn score(
        &self,
        _task_input: &str,
        expected_behavior: &str,
        agent_output: &str,
        _skill_text: &str,
    ) -> Result<FitnessScore> {
        let value = self.score_static(expected_behavior, agent_output);
        Ok(FitnessScore {
            correctness: value,
            procedure_following: value,
            conciseness: value,
            length_penalty: 0.0,
            feedback: String::new(),
        })
    }
}

/// A judge that asks a model to score three dimensions and explain what to improve.
///
/// This reproduces the reference implementation's `LLMJudge`. The judge's reply is parsed
/// leniently: an unparseable score falls back to a neutral 0.5 rather than failing the run,
/// because a judge that is slightly wrong is better than a run that stops.
#[derive(Clone)]
pub struct LlmJudge {
    router: ModelRouter,
    model: String,
}

impl LlmJudge {
    /// Build an LLM judge.
    pub fn new(router: ModelRouter, model: impl Into<String>) -> Self {
        Self {
            router,
            model: model.into(),
        }
    }

    /// The prompt used to score one output.
    pub fn rubric_prompt(
        task_input: &str,
        expected_behavior: &str,
        agent_output: &str,
        skill_text: &str,
    ) -> String {
        format!(
            "You are scoring an AI agent's response against a rubric.\n\
             \nTask the agent was given:\n{task_input}\n\
             \nRubric describing a good response:\n{expected_behavior}\n\
             \nThe instructions the agent was following:\n{skill_text}\n\
             \nThe agent's actual response:\n{agent_output}\n\
             \n\
             Score the response on three dimensions, each from 0.0 to 1.0:\n\
             1. correctness: did the response correctly address the task?\n\
             2. procedure_following: did it follow the expected procedure?\n\
             3. conciseness: was it appropriately concise without omitting important information?\n\
             \n\
             Reply with exactly three lines and nothing else:\n\
             correctness: <number>\n\
             procedure_following: <number>\n\
             conciseness: <number>\n\
             feedback: <one or two specific, actionable sentences>"
        )
    }
}

#[async_trait]
impl Judge for LlmJudge {
    async fn score(
        &self,
        task_input: &str,
        expected_behavior: &str,
        agent_output: &str,
        skill_text: &str,
    ) -> Result<FitnessScore> {
        let prompt =
            LlmJudge::rubric_prompt(task_input, expected_behavior, agent_output, skill_text);
        let request = ChatRequest::new(self.model.clone(), vec![Message::user(prompt)]);
        let response = self
            .router
            .complete_with(&request, None)
            .await
            .map_err(|error| EvolutionError::Provider(error.to_string()))?;
        Ok(parse_judgement(&response.content))
    }
}

/// Parse a judge's reply.
///
/// The reply is expected to be three `name: number` lines and a `feedback:` line. Anything
/// unparseable falls back to a neutral 0.5, and the raw text is kept as the feedback so a
/// reflection can still act on it.
pub fn parse_judgement(text: &str) -> FitnessScore {
    let mut score = FitnessScore::default();
    let mut feedback = String::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim().to_lowercase().as_str() {
            "correctness" => score.correctness = parse_score(value),
            "procedure_following" | "procedure following" => {
                score.procedure_following = parse_score(value)
            }
            "conciseness" => score.conciseness = parse_score(value),
            "feedback" => feedback = value.trim().to_string(),
            _ => {}
        }
    }
    if feedback.is_empty() {
        feedback = text.trim().to_string();
    }
    score.feedback = feedback;
    score
}

/// Parse one score value, clamping it into 0..1.
pub fn parse_score(value: &str) -> f64 {
    let cleaned: String = value
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    cleaned.parse::<f64>().unwrap_or(0.5).clamp(0.0, 1.0)
}

/// Build the messages that ask a model to complete a task under a set of instructions.
///
/// This is the reference implementation's `SkillModule.TaskWithSkill` signature, expressed with
/// Phoenix's message model.
pub fn task_messages(skill_text: &str, task_input: &str) -> Vec<Message> {
    vec![
        Message::system(format!(
            "You are an AI agent following specific skill instructions to complete a task.\n\
             Read the skill instructions carefully and follow the procedure described.\n\
             \n{skill_text}"
        )),
        Message::user(task_input.to_string()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_composite_matches_the_reference_weights() {
        let score = FitnessScore {
            correctness: 1.0,
            procedure_following: 1.0,
            conciseness: 1.0,
            length_penalty: 0.0,
            feedback: String::new(),
        };
        assert!((score.composite() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_length_penalty_reduces_the_composite() {
        let score = FitnessScore {
            correctness: 1.0,
            procedure_following: 1.0,
            conciseness: 1.0,
            length_penalty: 0.3,
            feedback: String::new(),
        };
        assert!((score.composite() - 0.7).abs() < 1e-9);
    }

    #[test]
    fn the_length_penalty_starts_above_ninety_percent() {
        let score = FitnessScore::default().with_length_penalty(Some(900), Some(1_000));
        assert_eq!(score.length_penalty, 0.0);
        let score = FitnessScore::default().with_length_penalty(Some(950), Some(1_000));
        assert!((score.length_penalty - 0.15).abs() < 1e-9);
        let score = FitnessScore::default().with_length_penalty(Some(1_000), Some(1_000));
        assert!((score.length_penalty - 0.3).abs() < 1e-9);
    }

    #[test]
    fn a_judgement_is_parsed() {
        let score = parse_judgement(
            "correctness: 0.8\nprocedure_following: 0.6\nconciseness: 0.4\nfeedback: mention the rollback step",
        );
        assert!((score.correctness - 0.8).abs() < 1e-9);
        assert!((score.procedure_following - 0.6).abs() < 1e-9);
        assert!((score.conciseness - 0.4).abs() < 1e-9);
        assert_eq!(score.feedback, "mention the rollback step");
    }

    #[test]
    fn an_unparseable_judgement_is_neutral_not_fatal() {
        let score = parse_judgement("I am not sure how to score this.");
        assert_eq!(score.correctness, 0.0);
        assert!(!score.feedback.is_empty());
    }

    #[test]
    fn an_out_of_range_score_is_clamped() {
        assert_eq!(parse_score("1.7"), 1.0);
        assert_eq!(parse_score("-0.4"), 0.0);
        assert_eq!(parse_score("not a number"), 0.5);
    }

    #[test]
    fn the_heuristic_judge_is_deterministic() {
        let judge = HeuristicJudge;
        let first = judge.score_static("cut a release tag publish", "tag publish the release");
        let second = judge.score_static("cut a release tag publish", "tag publish the release");
        assert_eq!(first, second);
        assert!(first > 0.5);
    }

    #[test]
    fn an_empty_output_scores_zero() {
        assert_eq!(HeuristicJudge.score_static("anything", "   "), 0.0);
    }
}
