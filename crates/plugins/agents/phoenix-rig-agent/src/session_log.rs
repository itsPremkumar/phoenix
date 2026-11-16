use chrono::Utc;
use phoenix_storage_surrealdb::engine::{SurrealEngine, optional, value};
use surrealdb::types::SurrealValue;
use uuid::Uuid;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigSession {
    pub id: String,
    pub agent_name: String,
}

#[derive(Debug, Clone, PartialEq, SurrealValue)]
pub struct RigTurn {
    pub role: String,
    pub content: String,
    pub tool_name: Option<String>,
    pub created_at: String,
}

#[derive(Clone)]
pub struct RigSessionLog {
    engine: SurrealEngine,
}

impl RigSessionLog {
    pub async fn new(engine: SurrealEngine) -> Result<Self, crate::RigAgentError> {
        let log = Self { engine };
        log.apply_schema().await?;
        Ok(log)
    }

    pub async fn apply_schema(&self) -> Result<(), crate::RigAgentError> {
        for statement in SCHEMA_STATEMENTS {
            self.engine.execute(statement).await?;
        }
        Ok(())
    }

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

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

fn now() -> String {
    Utc::now().to_rfc3339()
}
