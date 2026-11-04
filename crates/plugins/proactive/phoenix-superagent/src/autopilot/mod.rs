//! Autopilot Subsystem: Goal decomposition, Multi-Agent Council, and Dynamic Swarm.

pub mod council;
pub mod goal;
pub mod swarm;

pub use council::{CouncilOpinion, CouncilReviewSession, CouncilRole, CouncilVerdict};
pub use goal::{GoalDecomposer, GoalStatus, Milestone, StrategicGoal};
pub use swarm::{SwarmPool, SwarmWorker, SwarmWorkerState};
