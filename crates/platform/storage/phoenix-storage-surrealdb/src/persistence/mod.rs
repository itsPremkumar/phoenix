//! Phoenix Persistence Engine (`persistence.*`)
#![allow(unused_imports, dead_code)]
//!
//! Provides write-ahead execution journaling, deterministic workflow checkpoints,
//! idempotency ledgers, crash recovery coordination, and hierarchical supervision
//! with exponential backoff and automatic plugin quarantine.

pub mod backup;
pub mod checkpoint;
pub mod idempotency;
pub mod journal;
pub mod plugin;
pub mod recovery;
pub mod router;
pub mod supervisor;

pub use backup::{BackupEngine, BackupManifest};
pub use checkpoint::{CheckpointStore, WorkflowCheckpoint};
pub use idempotency::{IdempotencyLedger, IdempotencyRecord};
pub use journal::{ExecutionJournal, JournalEntry};
pub use plugin::PersistencePlugin;
pub use recovery::{RecoveryCoordinator, StaleTaskReport};
pub use supervisor::{ServiceSupervisor, SupervisionState};
