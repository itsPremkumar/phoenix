//! Reflection Memory & Post-Mortem Generator.
//!
//! Analyzes completed execution episodes, identifies friction points or failure
//! root causes, extracts actionable lessons, and proposes procedural updates.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::episodic::{EpisodeOutcome, ExecutionEpisode};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostMortemAnalysis {
    pub analysis_id: String,
    pub episode_id: String,
    pub ticket_id: String,
    pub outcome: EpisodeOutcome,
    pub root_cause: Option<String>,
    pub key_observations: Vec<String>,
    pub proposed_guidelines: Vec<String>,
    pub created_at: DateTime<Utc>,
}

pub struct ReflectionEngine;

impl ReflectionEngine {
    /// Analyzes an execution episode and generates structured post-mortem reflections.
    pub fn reflect(episode: &ExecutionEpisode) -> PostMortemAnalysis {
        let mut observations = Vec::new();
        let mut guidelines = Vec::new();
        let mut root_cause = None;

        observations.push(format!(
            "Total execution steps: {}, Duration outcome: {:?}",
            episode.total_steps(),
            episode.outcome
        ));

        // Scan for step-level errors
        let error_steps: Vec<_> = episode.steps.iter().filter(|s| s.error.is_some()).collect();
        if !error_steps.is_empty() {
            observations.push(format!("Encountered {} step error(s).", error_steps.len()));
            if let Some(first_err) = error_steps.first() {
                root_cause = first_err.error.clone();
                guidelines.push(format!(
                    "Add pre-flight validation before executing '{}' to catch '{}'",
                    first_err.action_type,
                    first_err.error.as_deref().unwrap_or("unknown")
                ));
            }
        }

        match episode.outcome {
            EpisodeOutcome::Success => {
                observations.push("Goal achieved successfully without fatal deviations.".into());
            }
            EpisodeOutcome::PartialSuccess => {
                observations.push("Goal partially satisfied; residual items remain.".into());
                guidelines.push(
                    "Ensure acceptance criteria are completely tested before completing ticket."
                        .into(),
                );
            }
            EpisodeOutcome::Failed => {
                observations.push("Execution failed to produce desired outcome.".into());
                if root_cause.is_none() {
                    root_cause = Some("General execution failure or timeout reached.".into());
                }
                guidelines
                    .push("Break down large steps into smaller verifiable milestones.".into());
            }
            EpisodeOutcome::Aborted => {
                observations.push("Execution was canceled or aborted by human attention.".into());
            }
        }

        for lesson in &episode.lessons_learned {
            guidelines.push(lesson.clone());
        }

        PostMortemAnalysis {
            analysis_id: format!("pm_{}", uuid::Uuid::new_v4().simple()),
            episode_id: episode.episode_id.clone(),
            ticket_id: episode.ticket_id.clone(),
            outcome: episode.outcome,
            root_cause,
            key_observations: observations,
            proposed_guidelines: guidelines,
            created_at: Utc::now(),
        }
    }
}
