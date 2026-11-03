//! Compatibility shim — moved into [`phoenix_mcp::servers`]
//! (`docs/CRATE_CONSOLIDATION_PLAN.md`, Tier 1 #2). Adds no code of its own;
//! feature flags map through to `phoenix-mcp`.

pub use phoenix_mcp::servers::*;
