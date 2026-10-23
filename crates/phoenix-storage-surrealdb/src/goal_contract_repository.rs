//! Goal contracts and evidence checks stored in native SurrealDB records.

use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result};
use phoenix_storage::{GoalContract, GoalContractRepository, GoalIntegrity};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::SurrealCoreStore;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct GoalContractRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: RecordId,
    criteria: String,
    verification: Option<String>,
    state: String,
    created_at: Datetime,
    updated_at: Option<Datetime>,
}

#[derive(Clone)]
pub struct SurrealGoalContractRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealGoalContractRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: GoalContractRecord) -> GoalContract {
        GoalContract {
            id: record.record_id,
            goal_id: match record.goal_id.key {
                surrealdb::types::RecordIdKey::String(value) => value,
                surrealdb::types::RecordIdKey::Uuid(value) => value.to_string(),
                surrealdb::types::RecordIdKey::Number(value) => value.to_string(),
                other => serde_json::to_string(&other).unwrap_or_default(),
            },
            criteria: record.criteria,
            verification: record.verification,
            state: record.state,
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.map(|value| value.to_string()),
        }
    }
}

#[async_trait]
impl GoalContractRepository for SurrealGoalContractRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn GoalContractRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn set_goal_contract(
        &self,
        goal_id: GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> Result<GoalContract> {
        let criteria = criteria.trim();
        if criteria.is_empty() || criteria.len() > 4096 {
            return Err(PhoenixError::Invalid(
                "a goal contract criterion must contain 1..=4096 bytes".into(),
            ));
        }
        let goal = self
            .core
            .get_goal_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            })?;
        let now = Datetime::now();
        let record_id = phoenix_core::EventId::new().to_string();
        let record = GoalContractRecord {
            id: RecordId::new("goal_contract", record_id.as_str()),
            record_id: record_id.clone(),
            owner_id: self.owner_id.clone(),
            goal_id: goal.id,
            criteria: criteria.to_string(),
            verification: verification.map(str::to_string),
            state: "open".into(),
            created_at: now,
            updated_at: None,
        };
        let _: Option<GoalContractRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(GoalContract {
            id: record_id,
            goal_id: goal_id.to_string(),
            criteria: criteria.to_string(),
            verification: verification.map(str::to_string),
            state: "open".into(),
            created_at: now.to_string(),
            updated_at: None,
        })
    }

    async fn list_goal_contracts(&self, goal_id: GoalId) -> Result<Vec<GoalContract>> {
        let goal = self
            .core
            .get_goal_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            })?;
        let records: Vec<GoalContractRecord> = self.core.engine().query_with(
            "SELECT * FROM goal_contract WHERE goal_id = $goal AND owner_id = $owner ORDER BY created_at ASC;",
            vec![
                ("goal", surrealdb::types::Value::from_t(goal.id)),
                ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
            ],
        ).await.map_err(Self::storage)?;
        Ok(records.into_iter().map(Self::row).collect())
    }

    async fn check_goal_integrity(&self, goal_id: GoalId) -> Result<GoalIntegrity> {
        let contracts = self.list_goal_contracts(goal_id).await?;
        let tasks = self
            .core
            .list_tasks_for_goal_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?;
        let results = tasks
            .iter()
            .filter_map(|task| task.result.as_deref())
            .collect::<Vec<_>>();
        let mut met = Vec::new();
        let mut unmet = Vec::new();
        for contract in contracts {
            let criteria = contract.criteria.trim().to_lowercase();
            let verification = contract
                .verification
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if results.iter().any(|result| {
                let result = result.to_lowercase();
                !criteria.is_empty() && result.contains(&criteria)
                    || !verification.is_empty() && result.contains(&verification)
            }) {
                met.push(contract.criteria);
            } else {
                unmet.push(contract.criteria);
            }
        }
        let tasks_without_result = tasks
            .iter()
            .filter(|task| {
                task.result
                    .as_deref()
                    .is_none_or(|result| result.trim().is_empty())
            })
            .map(|task| task.title.clone())
            .collect::<Vec<_>>();
        let complete = unmet.is_empty() && tasks_without_result.is_empty();
        Ok(GoalIntegrity {
            goal_id: goal_id.to_string(),
            met,
            unmet,
            tasks_without_result,
            complete,
        })
    }
}
