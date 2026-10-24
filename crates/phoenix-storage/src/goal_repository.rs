//! Backend-neutral goal loop persistence.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

use crate::{GoalLoop, GoalLoopTurn, GoalState, Judgement, Verdict};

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
    async fn list_goal_turns(&self, goal_id: &str) -> Result<Vec<GoalLoopTurn>>;
}

#[async_trait]
impl GoalRepository for crate::Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn GoalRepository> {
        Arc::new(self.clone())
    }

    async fn create_goal_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
        owner_id: Option<&str>,
    ) -> Result<String> {
        crate::Store::create_goal_loop(self, thread_id, objective, acceptance, max_turns, owner_id)
            .await
    }

    async fn active_goal_loop(&self, thread_id: &str) -> Result<Option<GoalLoop>> {
        crate::Store::active_goal_loop(self, thread_id).await
    }

    async fn get_goal_loop(&self, id: &str) -> Result<Option<GoalLoop>> {
        crate::Store::get_goal_loop(self, id).await
    }

    async fn list_goal_loops(&self, thread_id: &str) -> Result<Vec<GoalLoop>> {
        crate::Store::list_goal_loops(self, thread_id).await
    }

    async fn record_goal_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &Judgement,
        acceptance_met: bool,
    ) -> Result<GoalState> {
        crate::Store::record_goal_turn(self, goal_id, turn, run_id, judgement, acceptance_met).await
    }

    async fn list_goal_turns(&self, goal_id: &str) -> Result<Vec<GoalLoopTurn>> {
        crate::Store::list_goal_turns(self, goal_id).await
    }
}
