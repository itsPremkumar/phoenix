use crate::{GoalLoop, GoalLoopTurn, GoalState, Judgement};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait GoalRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn GoalRepository>;
    async fn create_goal_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
        owner_id: Option<&str>,
    ) -> Result<String>;
    async fn active_goal_loop(&self, thread_id: &str) -> Result<Option<GoalLoop>>;
    async fn get_goal_loop(&self, id: &str) -> Result<Option<GoalLoop>>;
    async fn list_goal_loops(&self, thread_id: &str) -> Result<Vec<GoalLoop>>;
    async fn record_goal_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &Judgement,
        acceptance_met: bool,
    ) -> Result<GoalState>;
    async fn set_goal_state(&self, goal_id: &str, state: GoalState) -> Result<GoalState>;
    async fn list_goal_turns(&self, goal_id: &str) -> Result<Vec<GoalLoopTurn>>;
}
