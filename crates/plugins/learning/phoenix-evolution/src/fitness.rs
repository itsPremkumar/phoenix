use async_trait::async_trait;
use phoenix_core::Message;
use phoenix_models::{ChatRequest, ModelRouter};
use serde::{Deserialize, Serialize};

use crate::error::{EvolutionError, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FitnessScore {
    pub correctness: f64,
    pub procedure_following: f64,
    pub conciseness: f64,
    pub length_penalty: f64,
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
    pub fn composite(&self) -> f64 {
        let raw = 0.5 * self.correctness + 0.3 * self.procedure_following + 0.2 * self.conciseness;
        (raw - self.length_penalty).clamp(0.0, 1.0)
    }

    pub fn mean(&self) -> f64 {
        ((self.correctness + self.procedure_following + self.conciseness) / 3.0).clamp(0.0, 1.0)
    }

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

#[async_trait]
pub trait Judge: Send + Sync {
    async fn score(
        &self,
        task_input: &str,
        expected_behavior: &str,
        agent_output: &str,
        skill_text: &str,
    ) -> Result<FitnessScore>;
}

#[derive(Debug, Clone, Default)]
pub struct HeuristicJudge;

impl HeuristicJudge {
    pub fn score_static(&self, expected_behavior: &str, agent_output: &str) -> f64 {
        if agent_output.trim().is_empty() {
            return 0.0;
        }
        let expected: std::collections::BTreeSet<String> = expected_behavior
            .split_whitespace()
            .map(|word| word.to_lowercase())
            .collect();
        if expected.is_empty() {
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

#[derive(Clone)]
pub struct LlmJudge {
    router: ModelRouter,
    model: String,
}

impl LlmJudge {
    pub fn new(router: ModelRouter, model: impl Into<String>) -> Self {
        Self {
            router,
            model: model.into(),
        }
    }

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

pub fn parse_score(value: &str) -> f64 {
    let cleaned: String = value
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    cleaned.parse::<f64>().unwrap_or(0.5).clamp(0.0, 1.0)
}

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
