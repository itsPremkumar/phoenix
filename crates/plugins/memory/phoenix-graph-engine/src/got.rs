//! Graph of Thoughts (GoT) Non-Linear Deliberation Engine.
//!
//! Extends beyond Chain-of-Thought and Tree-of-Thoughts by modeling reasoning as
//! an arbitrary directed graph supporting:
//! - Hypothesis branching (Generate multiple lines of thought in parallel)
//! - Thought merging / aggregation (Synthesizing insights from separate branches)
//! - Self-correction feedback loops (Iterative refinement on test failures)
//! - Thought scoring and dynamic pruning (Backtracking from unpromising paths)

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThoughtState {
    Active,
    Validated,
    Refined,
    Merged,
    Pruned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThoughtOperationKind {
    Generate,  // Initial creation of an idea or step
    Aggregate, // Merge two or more parent thoughts
    Critique,  // Self-correction / feedback loop
    Refine,    // Iterative improvement
    Backtrack, // Discarding a branch
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThoughtNode {
    pub id: String,
    pub step_index: usize,
    pub content: String,
    pub operation: ThoughtOperationKind,
    pub state: ThoughtState,
    pub score: f64, // 0.0 to 1.0 confidence / validation metric
    pub parent_ids: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub metadata: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThoughtEdge {
    pub from: String,
    pub to: String,
    pub relationship: String, // e.g. "supports", "refines", "aggregates", "critiques"
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThoughtGraph {
    pub goal_id: String,
    pub root_thought_id: Option<String>,
    pub nodes: HashMap<String, ThoughtNode>,
    pub edges: Vec<ThoughtEdge>,
    pub next_step_index: usize,
}

impl ThoughtGraph {
    pub fn new(goal_id: impl Into<String>) -> Self {
        Self {
            goal_id: goal_id.into(),
            root_thought_id: None,
            nodes: HashMap::new(),
            edges: Vec::new(),
            next_step_index: 0,
        }
    }

    /// Creates the root thought representing the core task formulation.
    pub fn create_root(&mut self, content: impl Into<String>) -> String {
        let id = format!("thought_root_{}", uuid::Uuid::new_v4().simple());
        let node = ThoughtNode {
            id: id.clone(),
            step_index: self.next_step_index,
            content: content.into(),
            operation: ThoughtOperationKind::Generate,
            state: ThoughtState::Active,
            score: 1.0,
            parent_ids: Vec::new(),
            created_at: Utc::now(),
            metadata: HashMap::new(),
        };
        self.next_step_index += 1;
        self.nodes.insert(id.clone(), node);
        self.root_thought_id = Some(id.clone());
        id
    }

    /// Branches out a new hypothesis from a parent thought.
    pub fn branch_thought(
        &mut self,
        parent_id: &str,
        content: impl Into<String>,
        score: f64,
    ) -> Result<String, String> {
        if !self.nodes.contains_key(parent_id) {
            return Err(format!("Parent thought {parent_id} does not exist"));
        }

        let id = format!("thought_branch_{}", uuid::Uuid::new_v4().simple());
        let node = ThoughtNode {
            id: id.clone(),
            step_index: self.next_step_index,
            content: content.into(),
            operation: ThoughtOperationKind::Generate,
            state: ThoughtState::Active,
            score: score.clamp(0.0, 1.0),
            parent_ids: vec![parent_id.to_string()],
            created_at: Utc::now(),
            metadata: HashMap::new(),
        };
        self.next_step_index += 1;

        self.nodes.insert(id.clone(), node);
        self.edges.push(ThoughtEdge {
            from: parent_id.to_string(),
            to: id.clone(),
            relationship: "branches_into".to_string(),
        });

        Ok(id)
    }

    /// Merges (aggregates) two or more thought branches into a synthesized conclusion.
    pub fn merge_thoughts(
        &mut self,
        parent_ids: Vec<String>,
        synthesized_content: impl Into<String>,
        score: f64,
    ) -> Result<String, String> {
        if parent_ids.len() < 2 {
            return Err("Merging requires at least 2 parent thoughts".into());
        }

        for pid in &parent_ids {
            if !self.nodes.contains_key(pid) {
                return Err(format!("Parent thought {pid} not found for merge"));
            }
        }

        let id = format!("thought_merge_{}", uuid::Uuid::new_v4().simple());
        let node = ThoughtNode {
            id: id.clone(),
            step_index: self.next_step_index,
            content: synthesized_content.into(),
            operation: ThoughtOperationKind::Aggregate,
            state: ThoughtState::Merged,
            score: score.clamp(0.0, 1.0),
            parent_ids: parent_ids.clone(),
            created_at: Utc::now(),
            metadata: HashMap::new(),
        };
        self.next_step_index += 1;

        for pid in parent_ids {
            self.edges.push(ThoughtEdge {
                from: pid,
                to: id.clone(),
                relationship: "aggregates_into".to_string(),
            });
        }

        self.nodes.insert(id.clone(), node);
        Ok(id)
    }

    /// Creates a self-correction feedback loop from a critique.
    pub fn feedback_loop(
        &mut self,
        target_thought_id: &str,
        critique: impl Into<String>,
        refined_content: impl Into<String>,
        new_score: f64,
    ) -> Result<String, String> {
        if !self.nodes.contains_key(target_thought_id) {
            return Err(format!("Target thought {target_thought_id} not found"));
        }

        let critique_id = format!("thought_critique_{}", uuid::Uuid::new_v4().simple());
        let critique_node = ThoughtNode {
            id: critique_id.clone(),
            step_index: self.next_step_index,
            content: critique.into(),
            operation: ThoughtOperationKind::Critique,
            state: ThoughtState::Active,
            score: 0.5,
            parent_ids: vec![target_thought_id.to_string()],
            created_at: Utc::now(),
            metadata: HashMap::new(),
        };
        self.next_step_index += 1;
        self.nodes.insert(critique_id.clone(), critique_node);

        self.edges.push(ThoughtEdge {
            from: target_thought_id.to_string(),
            to: critique_id.clone(),
            relationship: "critiqued_by".to_string(),
        });

        // Add refined thought completing the loop
        let refined_id = format!("thought_refined_{}", uuid::Uuid::new_v4().simple());
        let refined_node = ThoughtNode {
            id: refined_id.clone(),
            step_index: self.next_step_index,
            content: refined_content.into(),
            operation: ThoughtOperationKind::Refine,
            state: ThoughtState::Refined,
            score: new_score.clamp(0.0, 1.0),
            parent_ids: vec![target_thought_id.to_string(), critique_id.clone()],
            created_at: Utc::now(),
            metadata: HashMap::new(),
        };
        self.next_step_index += 1;
        self.nodes.insert(refined_id.clone(), refined_node);

        self.edges.push(ThoughtEdge {
            from: critique_id,
            to: refined_id.clone(),
            relationship: "refines_into".to_string(),
        });

        Ok(refined_id)
    }

    /// Prunes an unpromising branch and marks its descendants as pruned.
    pub fn prune_branch(&mut self, thought_id: &str) {
        let mut queue = VecDeque::new();
        queue.push_back(thought_id.to_string());

        let mut visited = HashSet::new();
        while let Some(curr) = queue.pop_front() {
            if visited.contains(&curr) {
                continue;
            }
            visited.insert(curr.clone());

            if let Some(node) = self.nodes.get_mut(&curr) {
                node.state = ThoughtState::Pruned;
            }

            for edge in &self.edges {
                if edge.from == curr && !visited.contains(&edge.to) {
                    queue.push_back(edge.to.clone());
                }
            }
        }
    }

    /// Retrieves all active thoughts sorted by highest validation score.
    pub fn top_active_thoughts(&self) -> Vec<&ThoughtNode> {
        let mut active: Vec<&ThoughtNode> = self
            .nodes
            .values()
            .filter(|n| {
                n.state == ThoughtState::Active
                    || n.state == ThoughtState::Validated
                    || n.state == ThoughtState::Refined
                    || n.state == ThoughtState::Merged
            })
            .collect();

        active.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        active
    }
}
