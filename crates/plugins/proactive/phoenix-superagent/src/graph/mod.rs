//! Graph Engineering Subsystem (Execution DAG + Knowledge Graph).

pub mod dag;
pub mod knowledge;

pub use dag::{DagNode, ExecutionDag, TaskStatus};
pub use knowledge::{
    EntityType, KnowledgeClaim, KnowledgeEntity, KnowledgeGraphManager, VerificationStatus,
};
