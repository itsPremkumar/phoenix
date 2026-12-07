#![forbid(unsafe_code)]
//! `utils_inner` extracted from `phoenix-agent-ai`.
//! The parent re-exports it under both `utils_inner` and `utils`.

pub use phoenix_ai_types::types;

pub mod utils_inner;
pub use utils_inner as utils;
