//! Persistence wire adapters and durable workflow projections.
//!
//! This crate only converts legacy wire DTOs into canonical shapes and back; it
//! does not own canonical contracts. The canonical backup manifest, its row
//! counts and constants belong to `phoenix-storage-backup`, and the git
//! checkpoint store belongs to `phoenix-storage-artifacts`. Persistence
//! re-exports those types as aliases and keeps its own endpoint DTOs, the
//! tagged checkpoint row adapter, and the runtime keys/queries of the workflow
//! store unchanged.

#![allow(unused_imports, dead_code)]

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
