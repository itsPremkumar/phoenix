//! The substrates: the agent frameworks a solver rollout can run under.
//!
//! Three are implemented: Phoenix (the runtime this project ships), OpenCode and Codex. The
//! last two are the frameworks the published method was defined against, and they are carried
//! because a deployment that drives one of them should be able to use the method unchanged.
//!
//! Every substrate does the same four things:
//!
//! 1. **Materialise** an editable tree into the framework's own files.
//! 2. **Execute** one rollout under them.
//! 3. **Render** the rollout's event stream into the shared trajectory grammar, so the
//!    evidence a proposer reads is the same shape whichever substrate produced it.
//! 4. **Preflight**, so a missing runtime is reported before money is spent.

pub mod codex;
pub mod opencode;
pub mod phoenix;

pub use codex::CodexSubstrate;
pub use opencode::OpenCodeSubstrate;
pub use phoenix::PhoenixSubstrate;
