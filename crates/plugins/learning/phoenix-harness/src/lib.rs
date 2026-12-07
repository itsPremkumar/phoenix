#![forbid(unsafe_code)]
#![allow(
    unused_imports,
    unused_mut,
    unused_variables,
    dead_code,
    private_interfaces
)]

pub mod benchmark;
pub mod benchmarks;
pub mod context;
pub mod error;
pub(crate) mod fs_util;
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
