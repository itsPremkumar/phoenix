#![forbid(unsafe_code)]
//! codegraph extracted from its parent crate. Parent re-exports it.

#[cfg(feature = "tree-sitter")]
pub mod codegraph;
