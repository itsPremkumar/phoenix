use crate::goal::judge::judge_goal;
use crate::goal::types::{GoalDecision, GoalVerdict, MAX_PARSE_FAILURES};
use crate::provider::Provider;
use crate::shim::db::models::GoalState;
use crate::shim::services::ServiceContext;
use uuid::Uuid;

pub struct GoalManager {
    ctx: ServiceContext,
}

impl GoalManager {
    pub fn new(ctx: ServiceContext) -> Self {
        Self { ctx }
    }

    pub async fn set_goal(
        &self,
        session_id: Uuid,
        goal_text: String,
        channel: Option<String>,
        channel_chat_id: Option<String>,
        max_turns: Option<u32>,
    ) -> Result<GoalState, String> {
        if let Err(e) = self.clear_goal(session_id).await {
            tracing::warn!(error = %e, session_id = %session_id, "failed to clear goal");
        }

        let effective_max_turns =
            max_turns.or_else(|| crate::config::Config::current().agent.goal_max_turns);
        let goal = GoalState::new(
            session_id,
            goal_text,
            channel,
            channel_chat_id,
            effective_max_turns,
        );
        self.ctx
            .pool()
            .insert_goal_state(&goal)
            .await
            .map_err(|e| format!("DB insert failed: {}", e))?;

        tracing::info!("Goal set for session {}: {}", session_id, goal.goal_text);
        Ok(goal)
    }

    pub async fn clear_goal(&self, session_id: Uuid) -> Result<(), String> {
        self.ctx
            .pool()
            .delete_goal_state_by_session(&session_id.to_string())
            .await
    }

    pub async fn get_goal(&self, session_id: Uuid) -> Result<Option<GoalState>, String> {
        self.ctx
            .pool()
            .get_goal_state_by_session(&session_id.to_string())
            .await
    }

    pub async fn pause_goal(&self, session_id: Uuid) -> Result<(), String> {
        self.set_state(session_id, "paused").await
    }

    pub async fn resume_goal(&self, session_id: Uuid) -> Result<(), String> {
        self.set_state(session_id, "active").await
    }

    async fn set_state(&self, session_id: Uuid, state: &str) -> Result<(), String> {
        self.ctx
            .pool()
            .set_goal_state(&session_id.to_string(), state)
            .await
    }

    async fn record_verdict(
        &self,
        session_id: Uuid,
        verdict: &GoalVerdict,
        reason: &str,
    ) -> Result<(), String> {
        let v = match verdict {
            GoalVerdict::Done => "DONE",
            GoalVerdict::Continue => "CONTINUE",
        };
        self.ctx
            .pool()
            .record_goal_verdict(&session_id.to_string(), v, reason)
            .await
    }

    pub async fn increment_turns(
        &self,
        session_id: Uuid,
        parse_failed: bool,
    ) -> Result<(), String> {
        self.ctx
            .pool()
            .increment_goal_turns(&session_id.to_string(), parse_failed)
            .await
    }

    pub async fn evaluate_after_turn(
        &self,
        provider: &dyn Provider,
        model: &str,
        session_id: Uuid,
        last_response: &str,
    ) -> GoalDecision {
        let goal = match self.get_goal(session_id).await {
            Ok(Some(g)) => g,
            Ok(None) => {
                return GoalDecision::Done {
                    reason: "no active goal".to_string(),
                };
            }
            Err(e) => {
                tracing::error!("Failed to load goal state: {}", e);
                return GoalDecision::Done {
                    reason: format!("goal load error: {}", e),
                };
            }
        };

        if goal.state != "active" {
            return GoalDecision::Done {
                reason: format!("goal state is '{}'", goal.state),
            };
        }

        if goal.turns_used >= goal.max_turns {
            tracing::info!(
                "Goal turn budget exhausted ({}/{}) — pausing",
                goal.turns_used,
                goal.max_turns
            );
            if let Err(e) = self.set_state(session_id, "paused").await {
                tracing::warn!(error = %e, session_id = %session_id, "failed to set goal state to paused");
            }
            return GoalDecision::Paused {
                reason: format!(
                    "Goal turn budget exhausted ({}/{} turns used). The goal has been paused. Use `/goal resume` or increase the turn budget to continue.",
                    goal.turns_used, goal.max_turns
                ),
            };
        }

        if goal.consecutive_parse_failures >= MAX_PARSE_FAILURES as i64 {
            tracing::warn!(
                "Goal auto-paused after {} consecutive parse failures",
                goal.consecutive_parse_failures
            );
            if let Err(e) = self.set_state(session_id, "paused").await {
                tracing::warn!(error = %e, session_id = %session_id, "failed to set goal state to paused");
            }
            return GoalDecision::Paused {
                reason: format!(
                    "auto-paused after {} consecutive judge parse failures",
                    goal.consecutive_parse_failures
                ),
            };
        }

        let decision = judge_goal(provider, model, &goal.goal_text, last_response).await;

        let _ = self
            .record_verdict(session_id, &decision.verdict, &decision.reason)
            .await;

        let is_parse_issue = decision.reason.starts_with("judge parse error")
            || decision.reason.starts_with("judge returned empty");
        if let Err(e) = self.increment_turns(session_id, is_parse_issue).await {
            tracing::warn!(error = %e, session_id = %session_id, "failed to increment goal turns");
        }

        match decision.verdict {
            GoalVerdict::Done => {
                if let Err(e) = self.set_state(session_id, "completed").await {
                    tracing::warn!(error = %e, session_id = %session_id, "failed to set goal state to completed");
                }
                GoalDecision::Done {
                    reason: decision.reason,
                }
            }
            GoalVerdict::Continue => {
                let mut prompt = format!(
                    "[GOAL CONTINUATION — The goal is not yet satisfied.]\n\n\
                     Goal: {}\n\n\
                     Judge's assessment: {}",
                    goal.goal_text, decision.reason
                );
                if let Some(ref corrections) = decision.corrections {
                    prompt.push_str(&format!("\n\nCorrections: {}", corrections));
                }
                prompt.push_str(
                    "\n\nContinue working toward the goal. \
                     Use tools as needed. The goal will be re-evaluated after your response.",
                );
                GoalDecision::Continue {
                    continuation_prompt: prompt,
                    corrections: decision.corrections,
                }
            }
        }
    }
}
