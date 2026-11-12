//! Turn retrieval audit repository over `brain_turn_retrieval`, plus the
//! classifier that decides which tool outputs are retrievals worth
//! auditing (#1705).
//!
//! A retrieval is a READ — the agent pulling corpus content in. Writes and
//! state changes are not retrievals and must not inflate the read-audit
//! trail, which is why [`retrieval_kind`] only recognizes the read-class
//! tools.

use crate::shim::db::store::{optional, value, BrainStore};

/// The read-class tools and the retrieval kind each one represents.
const READ_TOOLS: &[(&str, &str)] = &[
    ("read_file", "file"),
    ("read", "file"),
    ("grep", "search"),
    ("glob", "search"),
    ("search_files", "search"),
    ("web_fetch", "web"),
    ("web_extract", "web"),
    ("web_search", "web"),
    ("memory_search", "memory"),
    ("memory_recall", "memory"),
    ("fetch_external_memory", "external"),
];

/// The retrieval kind a tool call represents, if it is a read at all.
pub fn retrieval_kind(tool_name: &str) -> Option<String> {
    let lowered = tool_name.to_lowercase();
    READ_TOOLS
        .iter()
        .find(|(name, _)| lowered.contains(name))
        .map(|(_, kind)| kind.to_string())
}

/// The settled turn's mechanical verdict, classified from the tool outputs
/// only (#1705): receipts like `test result:` / `FAILED` / rustc `error[E…]`
/// decide it. Returns `(outcome, evidence_lines)` — the viewer renders the
/// evidence under the verdict.
pub fn turn_outcome_from_outputs(outputs: &[String]) -> (String, Vec<String>) {
    let mut evidence = Vec::new();
    let mut failed = false;
    let mut passed_receipt = false;
    for output in outputs {
        for line in output.lines() {
            let lowered = line.to_lowercase();
            if lowered.contains("test result:") {
                if lowered.contains("0 failed") && lowered.contains("passed") {
                    passed_receipt = true;
                } else if lowered.contains("failed") && !lowered.contains("0 failed") {
                    failed = true;
                }
                evidence.push(line.to_string());
            } else if lowered.contains("error[") || lowered.contains("error:") {
                failed = true;
                evidence.push(line.to_string());
            } else if lowered.contains("FAILED") || lowered.contains("panicked at") {
                failed = true;
                evidence.push(line.to_string());
            }
        }
    }
    let evidence = evidence.into_iter().take(10).collect();
    if failed {
        ("failed".to_string(), evidence)
    } else if passed_receipt {
        ("passed".to_string(), evidence)
    } else {
        ("no_receipt".to_string(), evidence)
    }
}

/// The audit target a tool call pulled in: a path, a URL, or a search
/// query, extracted from the tool input's common keys.
pub fn audit_target(tool_name: &str, tool_input: &serde_json::Value) -> String {
    let lowered = tool_name.to_lowercase();
    let keys: &[&str] = if lowered.contains("web") {
        &["url", "query", "q"]
    } else if lowered.contains("search") || lowered.contains("grep") || lowered.contains("glob") {
        &["query", "q", "pattern", "term"]
    } else {
        &["path", "file", "file_path", "target"]
    };
    for key in keys {
        if let Some(value) = tool_input.get(*key).and_then(|v| v.as_str()) {
            return value.to_string();
        }
    }
    "unknown".to_string()
}

/// Read-audit rows over `brain_turn_retrieval`.
pub struct TurnRetrievalRepository {
    pool: BrainStore,
}

impl TurnRetrievalRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Append one read-audit row.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_retrieval(
        &self,
        record_id: &str,
        session_id: &str,
        message_id: &str,
        tool_name: &str,
        kind: &str,
        target: &str,
        hash: Option<&str>,
        preview: Option<&str>,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "CREATE brain_turn_retrieval CONTENT \
                 { record_id: $record_id, session_id: $session_id, message_id: $message_id, \
                 tool_name: $tool_name, kind: $kind, target: $target, hash: $hash, \
                 preview: $preview, recorded_at: $now };",
            )
            .bind(("record_id", value(record_id.to_string())))
            .bind(("session_id", value(session_id.to_string())))
            .bind(("message_id", value(message_id.to_string())))
            .bind(("tool_name", value(tool_name.to_string())))
            .bind(("kind", value(kind.to_string())))
            .bind(("target", value(target.to_string())))
            .bind(("hash", optional(hash.map(str::to_string))))
            .bind(("preview", optional(preview.map(str::to_string))))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("turn retrieval record failed: {e}"))?
            .check()
            .map_err(|e| format!("turn retrieval record failed: {e}"))?;
        Ok(())
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
