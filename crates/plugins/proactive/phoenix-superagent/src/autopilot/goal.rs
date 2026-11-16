use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

use crate::domain::model::TicketDomain;
use crate::graph::dag::ExecutionDag;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalStatus {
    Draft,
    Active,
    Evaluating,
    Achieved,
    Failed,
    Suspended,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Milestone {
    pub id: String,
    pub title: String,
    pub description: String,
    pub domain: TicketDomain,
    pub required_capabilities: Vec<String>,
    pub dependencies: Vec<String>,
    pub success_criteria: Vec<String>,
    pub completed: bool,
    pub completed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategicGoal {
    pub id: String,
    pub title: String,
    pub rationale: String,
    pub domain: TicketDomain,
    pub status: GoalStatus,
    pub milestones: Vec<Milestone>,
    pub metadata: HashMap<String, String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl StrategicGoal {
    pub fn new(
        title: impl Into<String>,
        rationale: impl Into<String>,
        domain: TicketDomain,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: format!("goal_{}", Uuid::new_v4().simple()),
            title: title.into(),
            rationale: rationale.into(),
            domain,
            status: GoalStatus::Draft,
            milestones: Vec::new(),
            metadata: HashMap::new(),
            created_at: now,
            updated_at: now,
        }
    }

    pub fn add_milestone(&mut self, milestone: Milestone) {
        self.milestones.push(milestone);
        self.updated_at = Utc::now();
    }

    pub fn to_execution_dag(&self) -> ExecutionDag {
        let mut dag = ExecutionDag::new(&self.id);

        for m in &self.milestones {
            let cap = m
                .required_capabilities
                .first()
                .cloned()
                .unwrap_or_else(|| m.domain.to_string());
            dag.add_node(&m.id, &m.title, cap);
        }

        for m in &self.milestones {
            for dep in &m.dependencies {
                let _ = dag.add_dependency(dep, &m.id);
            }
        }

        dag
    }

    pub fn evaluate_progress(&mut self) -> GoalStatus {
        if self.milestones.is_empty() {
            return self.status;
        }

        let all_done = self.milestones.iter().all(|m| m.completed);
        if all_done {
            self.status = GoalStatus::Achieved;
        } else if self.status == GoalStatus::Draft {
            self.status = GoalStatus::Active;
        }
        self.updated_at = Utc::now();
        self.status
    }
}

pub struct GoalDecomposer;

impl GoalDecomposer {
    pub fn decompose(
        title: &str,
        intent: &str,
        domain: TicketDomain,
        steps: Vec<(&str, &str, Vec<&str>, Vec<&str>)>,
    ) -> StrategicGoal {
        let mut goal = StrategicGoal::new(title, intent, domain);

        for (m_id, m_title, caps, deps) in steps {
            let milestone = Milestone {
                id: m_id.to_string(),
                title: m_title.to_string(),
                description: format!("Execute milestone: {m_title}"),
                domain,
                required_capabilities: caps.into_iter().map(String::from).collect(),
                dependencies: deps.into_iter().map(String::from).collect(),
                success_criteria: vec![format!("Verification of {m_title} passed.")],
                completed: false,
                completed_at: None,
            };
            goal.add_milestone(milestone);
        }

        goal
    }
}
