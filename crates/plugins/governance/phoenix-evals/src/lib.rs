#![forbid(unsafe_code)]
pub mod batch;
pub mod compaction;
pub mod compress;
pub mod forensics;
mod plugin;
pub mod provider;
pub mod search;
pub mod tokens;
pub mod toolsearch;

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
pub use plugin::{live_report, EvalDiagnosticsPlugin};
pub use provider::{FallbackDecision, FallbackPolicy, ProviderWireReport};
pub use search::{SchemaCheck, SearchSchemaReport};
pub use tokens::{TokenAccount, TokenReport, TokenUsage};
pub use toolsearch::{ToolSearchCase, ToolSearchReport};
