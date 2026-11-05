//! The evaluation harnesses.
//!
//! These are not unit tests. They are *experiments*: they run a pipeline against real or
//! recorded inputs and produce a scorecard. A unit test asserts that a function behaves;
//! a harness measures whether the behaviour is *good*.
//!
//! The harnesses that matter most are the ones that measure a property nobody can see from
//! the outside:
//!
//! - does compaction still let the model answer questions about what it compacted away?
//! - does the tool-search bridge lose a tool?
//! - does the session search find what it should?
//! - are the tokens accounted for as they were actually spent?
//!
//! The behaviour they encode is where the real contracts live.

pub mod batch;
pub mod compaction;
pub mod compress;
pub mod forensics;
pub mod provider;
pub mod search;
pub mod tokens;
pub mod toolsearch;
mod plugin;

pub use batch::{
    batch_path, build_trajectory, read_dataset, tool_stats, write_batch, BatchError, Prompt,
    ToolStats, ToolStatsTable, Trajectory, Turn,
};
pub use compaction::{
    generate_questions, run, score, Answer, RecallModel, RecallQuestion, RecallReport,
};
pub use compress::{compress, plain_summary, CompressConfig, CompressedTrajectory};
pub use forensics::{
    analyse, Evidence, Figure, ForensicsReport, Provenance, ToolCallRow, UsageRow,
};
pub use provider::{FallbackDecision, FallbackPolicy, ProviderWireReport};
pub use search::{SchemaCheck, SearchSchemaReport};
pub use tokens::{TokenAccount, TokenReport, TokenUsage};
pub use toolsearch::{ToolSearchCase, ToolSearchReport};
pub use plugin::{live_report, EvalDiagnosticsPlugin};
