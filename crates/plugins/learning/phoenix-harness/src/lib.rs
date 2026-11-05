//! Recursive agent harnessing for Phoenix.
#![allow(
    unused_imports,
    unused_mut,
    unused_variables,
    dead_code,
    private_interfaces
)]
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
//! # What this port adds over the reference skeleton
//!
//! - **Selector channel separation.** Selection and reflection can run on their own
//!   [`Proposer`] -- a smaller or different model often chooses better than the one that
//!   edits (`HarnessService::with_selector`, `--selector-model`, `harness.selector_model`).
//! - **Real spend and wall-clock accounting.** Rollouts carry what they cost and how long
//!   they took, from the usage journal and the process clock, and the ledger sums them.
//! - **Enforced budgets.** A rollout past `harness.rollout_timeout_secs` is stopped and its
//!   slot is spent; an improving session past its own deadline reports a clean transport
//!   error instead of burning its step limit.
//! - **Rollout memoization** (`runmark`). A finished rollout is marked beside its artefacts
//!   with the fingerprint of the harness that produced it; a re-run of the same
//!   configuration serves it instead of paying for it twice.
//! - **Run identity** (`identity`). A runs directory records the configuration that created
//!   it and refuses a sweep that would mix two experiments' caches.
//! - **A model-backed rubric judge** (`rubric_judge`). Tasks may carry their own criteria;
//!   a model applies them after selection. A judge failure is still never a zero, and
//!   `judged.json` accumulates: a failed re-judge never erases a grade already paid for.
//! - **Base judging.** The reference executions are graded alongside the finals, so the
//!   claim "the adapted harness beat the base one" is checkable.
//!
//! The port keeps the reference implementation's algorithm, its prompts, its evidence layout and
//! its leak guards, and replaces its plumbing with Phoenix's: the model router, the tool
//! registry, the agent runtime and the SQLite store.

pub mod benchmark;
pub mod benchmarks;
pub mod context;
pub mod error;
pub mod identity;
pub mod judge;
pub mod ledger;
pub mod library;
pub mod prompts;
pub mod proposer;
pub mod recursion;
pub mod report;
pub mod rubric_judge;
pub mod runmark;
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
pub use identity::{RunIdentity, METHOD_VERSION};
pub use judge::{judge_bases, judge_one, judge_selections, merge_rows, Scored};
pub use ledger::{
    expected_rollouts, expected_rollouts_with_probes, expected_sessions, Entry, Ledger,
};
pub use library::{Experience, Library};
pub use prompts::{aggregate, compose_round, experience_prompt, propose, select, PROMPT_VERSION};
pub use proposer::{ClaudeCliProposer, OpenCodeProposer, Proposer, Reply};
pub use recursion::{ModeResult, Stage};
pub use report::{run_domain, run_sweep, run_task, Namespace, TaskResult};
pub use rubric_judge::{ModelRubricJudge, TaskJudge};
pub use runmark::{is_complete, mark_complete, read_mark, why_not};
pub use selection::screen_deliverable;
pub use selection::{run_selection, trivial_selection, Selection};
pub use service::{HarnessRunSettings, HarnessService};
pub use spec::{
    BenchPrompts, BenchSpec, BenchmarkAdapter, ChannelSpec, Install, RunExecution, RunRequest,
    RunView, Score, Substrate,
};
pub use substrate::{CodexSubstrate, OpenCodeSubstrate, PhoenixSubstrate};
pub use surface::{codex_surface, opencode_surface, phoenix_surface, surface_by_name};
pub use tree::{HarnessTree, SurfaceSpec, TreeCensus, TreeDiff};
