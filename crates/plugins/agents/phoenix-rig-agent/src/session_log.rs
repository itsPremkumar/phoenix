//! SurrealDB-backed agent session logging, on Phoenix's engine.
//!
//! [`RigSessionLog`] records one row per agent session and one row per turn —
//! a model reply or a tool call — through [`SurrealEngine`], so rig activity
//! lands in the same datastore as the rest of Phoenix. The tables are defined
//! idempotently on every open, matching the engine's own schema policy.
//!
//! Record ids are never written into query strings: the engine's rule about
//! hyphens in UUIDs. Each row's id is generated in Rust and bound as a
//! parameter through `type::record`.

use chrono::Utc;
use phoenix_storage_surrealdb::engine::{SurrealEngine, optional, value};
use surrealdb::types::SurrealValue;
use uuid::Uuid;

/// The SurrealQL schema for the session log. Every statement is idempotent, so
/// applying it on every open is safe and keeps an existing database current.
const SCHEMA_STATEMENTS: &[&str] = &[
    "DEFINE TABLE IF NOT EXISTS rig_session SCHEMAFULL;",
    "DEFINE FIELD IF NOT EXISTS agent_name ON rig_session TYPE string;",
    "DEFINE FIELD IF NOT EXISTS created_at ON rig_session TYPE string;",
    "DEFINE TABLE IF NOT EXISTS rig_turn SCHEMAFULL;",
    "DEFINE FIELD IF NOT EXISTS session_id ON rig_turn TYPE string;",
    "DEFINE FIELD IF NOT EXISTS role ON rig_turn TYPE string;",
    "DEFINE FIELD IF NOT EXISTS content ON rig_turn TYPE string;",
    "DEFINE FIELD IF NOT EXISTS tool_name ON rig_turn TYPE option<string>;",
    "DEFINE FIELD IF NOT EXISTS created_at ON rig_turn TYPE string;",
    "DEFINE INDEX IF NOT EXISTS rig_turn_session_idx ON rig_turn FIELDS session_id;",
];

/// A started agent session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigSession {
    /// The id the session's turns carry, and the log's key for it.
    pub id: String,
    /// The agent the session ran.
    pub agent_name: String,
}

/// One logged turn, as stored and returned by [`RigSessionLog::list_turns`].
#[derive(Debug, Clone, PartialEq, SurrealValue)]
pub struct RigTurn {
    /// Who spoke: `assistant` for model replies, `tool` for tool calls.
    pub role: String,
    /// The turn's text.
    pub content: String,
    /// The tool that ran, for `role = "tool"`.
    pub tool_name: Option<String>,
    /// When the turn was logged, RFC 3339.
    pub created_at: String,
}

/// Logs rig agent sessions and turns to Phoenix's SurrealDB datastore.
#[derive(Clone)]
pub struct RigSessionLog {
    engine: SurrealEngine,
}

impl RigSessionLog {
    /// Wrap `engine` and define the session-log tables, idempotently.
    pub async fn new(engine: SurrealEngine) -> Result<Self, crate::RigAgentError> {
        let log = Self { engine };
        log.apply_schema().await?;
        Ok(log)
    }

    /// Define the session-log tables and indexes. Idempotent.
    pub async fn apply_schema(&self) -> Result<(), crate::RigAgentError> {
        for statement in SCHEMA_STATEMENTS {
            self.engine.execute(statement).await?;
        }
        Ok(())
    }

    /// The engine the log writes through, for callers that share it.
    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    /// Start a session for `agent_name` and return its handle.
    pub async fn start_session(
        &self,
        agent_name: impl Into<String>,
    ) -> Result<RigSession, crate::RigAgentError> {
        let agent_name = agent_name.into();
        let id = Uuid::new_v4().to_string();
        self.engine
            .execute_with(
                "CREATE type::record('rig_session', $session_id) \
                 SET agent_name = $agent_name, created_at = $created_at;",
                vec![
                    ("session_id", value(id.clone())),
                    ("agent_name", value(agent_name.clone())),
                    ("created_at", value(now())),
                ],
            )
            .await?;
        tracing::debug!(session = %id, agent = %agent_name, "rig session started");
        Ok(RigSession { id, agent_name })
    }

    /// Log one turn of `session`.
    pub async fn log_turn(
        &self,
        session: &RigSession,
        role: impl Into<String>,
        content: impl Into<String>,
        tool_name: Option<String>,
    ) -> Result<(), crate::RigAgentError> {
        self.engine
            .execute_with(
                "CREATE type::record('rig_turn', $turn_id) \
                 SET session_id = $session_id, role = $role, content = $content, \
                 tool_name = $tool_name, created_at = $created_at;",
                vec![
                    ("turn_id", value(Uuid::new_v4().to_string())),
                    ("session_id", value(session.id.clone())),
                    ("role", value(role.into())),
                    ("content", value(content.into())),
                    ("tool_name", optional(tool_name)),
                    ("created_at", value(now())),
                ],
            )
            .await?;
        Ok(())
    }

    /// The turns of `session`, oldest first.
    pub async fn list_turns(
        &self,
        session: &RigSession,
    ) -> Result<Vec<RigTurn>, crate::RigAgentError> {
        let turns = self
            .engine
            .query_with::<RigTurn>(
                "SELECT role, content, tool_name, created_at FROM rig_turn \
                 WHERE session_id = $session_id ORDER BY created_at ASC;",
                vec![("session_id", value(session.id.clone()))],
            )
            .await?;
        Ok(turns)
    }
}

/// The wall-clock time of a log write, RFC 3339.
fn now() -> String {
    Utc::now().to_rfc3339()
}
