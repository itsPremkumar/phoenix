//! Recursive agent harnessing for Phoenix.
//!
//! This crate is the Rust port of Google's [Harness²](https://github.com/google-research/harness2)
//! (Apache-2.0): a plug-and-play framework for recursively optimising an agent's **harness** --
//! the prompts, tools, memory, skills and orchestration that surround a model -- with the model
//! weights fixed.
//!
//! # The two levels of recursion
//!
//! 1. **Task-level recursion** refines the harness for the task in front of you through a
//!    contrastive *Propose -- Probe -- Compose* step: propose edits on two dimensions, probe
//!    their effect by rolling each candidate out once, and compose a final harness from the
//!    behavioural contrast between the executions. It needs no ground-truth verifier, because
//!    the contrast between runs is the evidence.
//! 2. **Harnessing-level recursion** distils the experience of an adopted harness into a
//!    persistent, per-domain library that later tasks read before they make their own edits.
//!
//! # The pipeline
//!
//! ```text
//! select target -> load current harness -> build evidence -> roll the base out
//!      -> propose (INV x k, DOM x k) -> roll each candidate out once
//!      -> compose (k independent compositions) -> roll each final out
//!      -> blind selection over the finals -> reflect -> store in the domain library
//! ```
//!
//! # Two rules hold throughout
//!
//! 1. **A harness is not an improvement because a model said so.** Every candidate is rolled
//!    out and the executions are compared; an edit whose rollout shows nothing is not adopted.
//! 2. **The budget identity is checked, not assumed.** Every mode spends exactly `R = 4k`
//!    rollouts and `P = 3k` improvement stages, and the ledger refuses to close otherwise.
//!
//! The port keeps the reference implementation's algorithm, its prompts, its evidence layout and
//! its leak guards, and replaces its plumbing with Phoenix's: the model router, the tool
//! registry, the agent runtime and the SQLite store.

pub mod benchmark;
pub mod benchmarks;
pub mod context;
pub mod error;
pub mod judge;
pub mod ledger;
pub mod library;
pub mod prompts;
pub mod proposer;
pub mod recursion;
pub mod report;
pub mod selection;
pub mod service;
pub mod spec;
pub mod substrate;
pub mod surface;
pub mod tree;

pub use benchmark::{FileTask, FileTaskAdapter, FileTaskSet, FragmentRubric};
pub use benchmarks::{DatasetRoots, BENCHMARKS, WB_SUBSETS};
pub use context::{ContextTree, GRADER_VERDICT_MARKERS};
pub use error::{HarnessError, Result};
pub use judge::{judge_one, judge_selections, Scored};
pub use ledger::{expected_rollouts, expected_sessions, Entry, Ledger};
pub use library::{Experience, Library};
pub use prompts::{
    aggregate, compose_round, experience_prompt, propose, select, PROMPT_VERSION,
};
pub use proposer::{ClaudeCliProposer, OpenCodeProposer, Proposer, Reply};
pub use recursion::{ModeResult, Stage};
pub use report::{run_domain, run_sweep, run_task, Namespace, TaskResult};
pub use selection::{run_selection, trivial_selection, Selection};
pub use service::{HarnessRunSettings, HarnessService};
pub use spec::{
    BenchmarkAdapter, BenchPrompts, BenchSpec, ChannelSpec, Install, RunRequest, RunView, Score,
    Substrate,
};
pub use substrate::{CodexSubstrate, OpenCodeSubstrate, PhoenixSubstrate};
pub use surface::{codex_surface, opencode_surface, phoenix_surface, surface_by_name};
pub use tree::{HarnessTree, SurfaceSpec, TreeCensus, TreeDiff};
