//! Phoenix Concurrency & Scheduling Engine (`concurrency.*`)
#![allow(unused_imports, dead_code)]
//!
//! Provides priority task intake with starvation-free aging, dynamic DAG
//! dependency scheduling, isolated worker pools (CPU, I/O, Model Gateway),
//! 30-second heartbeated worker leases, and dynamic resource backpressure.

pub mod intake;
pub mod leases;
pub mod locks;
pub mod plugin;
pub mod pools;
pub mod resources;
pub mod router;
pub mod scheduler;

pub use intake::{PriorityLevel, QueuedTask, TaskIntakeQueue};
pub use leases::{LeaseManager, WorkerLease};
pub use locks::ResourceLockManager;
pub use plugin::ConcurrencyPlugin;
pub use pools::{WorkerPoolConfig, WorkerPoolManager, WorkerPoolStats};
pub use resources::{DynamicBackpressureController, HostVitals};
pub use scheduler::{DagScheduler, ManagedTask, TaskExecutionState};
