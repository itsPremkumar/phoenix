//! Prompt Assembly and Diffing Subsystem.

pub mod assembler;
pub mod diff;
pub mod templates;

pub use assembler::{PromptAssembler, PromptRole};
pub use diff::{DiffStatus, PromptDiffEngine, PromptDiffResult};
pub use templates::*;
