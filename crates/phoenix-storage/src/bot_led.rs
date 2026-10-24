//! Bot-led multi-bot projects, and the chat that is scoped to one specialist.
//!
//! A project may be created *by* a bot, with that bot as its lead. The other bots are
//! hired onto it with a role, and the crew is managed together. The lead is exactly
//! one: a project with two leads has nobody to arbitrate between them.
//!
//! A chat may be scoped to one specialist. The thread's metadata carries the bot, so
//! the first turn of the conversation runs as that specialist, and a client that
//! restores an active chat reads the bot back from that metadata rather than guessing.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, Row, params};

/// The roles the crew takes.
pub const ROLE_LEAD: &str = "lead";
pub const ROLE_ENGINEER: &str = "engineer";
pub const ROLE_REVIEWER: &str = "reviewer";
pub const ROLE_ANALYST: &str = "analyst";
pub const ROLE_OBSERVER: &str = "observer";

/// Whether a crew role is one that may be assigned.
pub fn role_valid(role: &str) -> bool {
    matches!(
        role,
        ROLE_LEAD | ROLE_ENGINEER | ROLE_REVIEWER | ROLE_ANALYST | ROLE_OBSERVER
    )
}

/// One member of a project's crew.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ProjectMemberRow {
    pub id: String,
    pub project_id: String,
    pub bot_id: String,
    pub role: String,
    pub state: String,
    pub assigned_by: Option<String>,
    pub created_at: String,
}

fn member_row(row: &Row<'_>) -> rusqlite::Result<ProjectMemberRow> {
    Ok(ProjectMemberRow {
        id: row.get(0)?,
        project_id: row.get(1)?,
        bot_id: row.get(2)?,
        role: row.get(3)?,
        state: row.get(4)?,
        assigned_by: row.get(5)?,
        created_at: row.get(6)?,
    })
}

const MEMBER_COLUMNS: &str = "id, project_id, bot_id, role, state, assigned_by, created_at";

impl crate::Store {
    /// Assign a bot to a project with a role.
    ///
    /// The bot has to exist, and the role has to be one the crew speaks. Assigning a
    /// bot a second time re-assigns it, which records the role change rather than
    /// duplicating the membership.
    pub async fn assign_project_member(
        &self,
        project_id: &str,
        bot_id: &str,
        role: &str,
        assigned_by: Option<&str>,
    ) -> Result<ProjectMemberRow> {
        if !role_valid(role) {
            return Err(PhoenixError::Invalid(format!(
                "a crew role is one of lead, engineer, reviewer, analyst, observer, not `{role}`"
            )));
        }
        if self.bot_absent(bot_id).await? {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: bot_id.to_string(),
            });
        }

        // A lead move is refused while another lead holds the seat.
        if role == ROLE_LEAD {
            if let Some(current) = self.project_lead(project_id).await? {
                if current.bot_id != bot_id.trim() {
                    return Err(PhoenixError::Invalid(format!(
                        "the project is already led by `{}`; the lead may step down first",
                        current.bot_id
                    )));
                }
            }
        }

        let id = uuid::Uuid::new_v4().to_string();
        let row = ProjectMemberRow {
            id: id.clone(),
            project_id: project_id.trim().to_string(),
            bot_id: bot_id.trim().to_string(),
            role: role.to_string(),
            state: "active".into(),
            assigned_by: assigned_by.map(str::to_string),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let pool = self.pool.clone();
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_members (id, project_id, bot_id, role, state, assigned_by, created_at) VALUES (?1, ?2, ?3, ?4, 'active', ?5, ?6)
                     ON CONFLICT (project_id, bot_id) DO UPDATE SET role = excluded.role, state = 'active', assigned_by = excluded.assigned_by",
                    params![stored.id, stored.project_id, stored.bot_id, stored.role, stored.assigned_by, stored.created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// The bot with an id, unless it exists.
    async fn bot_absent(&self, bot_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = bot_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let count: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM bots WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count == 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The project's lead.
    pub async fn project_lead(&self, project_id: &str) -> Result<Option<ProjectMemberRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {MEMBER_COLUMNS} FROM project_members WHERE project_id = ?1 AND role = 'lead' AND state = 'active'"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![project_id], member_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The active crew of a project.
    pub async fn list_project_members(&self, project_id: &str) -> Result<Vec<ProjectMemberRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {MEMBER_COLUMNS} FROM project_members WHERE project_id = ?1 AND state = 'active' ORDER BY role ASC, created_at ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![project_id], member_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove a member.
    pub async fn remove_project_member(&self, project_id: &str, bot_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let project_id = project_id.trim().to_string();
        let bot_id = bot_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let removed = conn
                    .execute(
                        "UPDATE project_members SET state = 'removed' WHERE project_id = ?1 AND bot_id = ?2 AND state = 'active'",
                        params![project_id, bot_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- the chat scope ---------------------------------------------------

    /// Scope a thread to a bot.
    ///
    /// The bot has to exist. A thread's scope is what a restored chat reads; an
    /// unknown specialist is refused here rather than becoming a chat that cannot be
    /// continued.
    pub async fn set_thread_bot(&self, thread_id: &str, bot_id: &str) -> Result<bool> {
        if self.bot_absent(bot_id).await? {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: bot_id.to_string(),
            });
        }
        let pool = self.pool.clone();
        let thread_id = thread_id.trim().to_string();
        let bot_id = bot_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                // The thread may not exist yet; the scope is only recorded when the
                // thread is a thread.
                let updated = conn
                    .execute(
                        "UPDATE threads SET bot_id = ?2, chat_scope = 'specialist', updated_at = datetime('now') WHERE id = ?1",
                        params![thread_id, bot_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(updated > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The bot a thread is scoped to.
    pub async fn thread_bot(&self, thread_id: &str) -> Result<Option<String>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare("SELECT bot_id FROM threads WHERE id = ?1")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                // The column is nullable and the row may be missing: one `optional`
                // lifts the no-row case, the `flatten` folds the column's own Option.
                statement
                    .query_row(params![thread_id], |row| row.get::<_, Option<String>>(0))
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
                    .map(|fresh| fresh.flatten())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The threads that are scoped to a bot.
    pub async fn list_bot_scoped_threads(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, String)>> {
        let pool = self.pool.clone();
        let bot_id = bot_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(
                        "SELECT id, COALESCE(title, ''), chat_scope FROM threads WHERE bot_id = ?1 ORDER BY updated_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![bot_id, limit.max(1) as i64], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    async fn store() -> crate::Store {
        let dir = tempdir().unwrap();
        crate::Store::new(&dir.path().join("botled.db")).unwrap()
    }

    async fn a_bot(store: &crate::Store, name: &str) -> String {
        let bot = store
            .create_bot(
                name,
                None,
                "coder",
                Some("does the work"),
                None,
                None,
                &[],
                &[],
                &[],
                None,
                2,
                None,
                "test",
            )
            .await
            .unwrap();
        bot.id
    }

    async fn a_project(store: &crate::Store, name: &str) -> String {
        use crate::projects::ProjectRow;
        let id = uuid::Uuid::new_v4().to_string();
        let row = ProjectRow {
            id: id.clone(),
            name: name.to_string(),
            description: Some("a project".into()),
            constitution: "{}".into(),
            phase: "planning".into(),
            state: "active".into(),
            owner_id: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            archived_at: None,
        };
        store.insert_project(&row).await.unwrap();
        id
    }

    #[tokio::test]
    async fn a_bot_leds_its_project_and_the_second_lead_is_refused() {
        let store = store().await;
        let alpha = a_bot(&store, "alpha").await;
        let beta = a_bot(&store, "beta").await;
        let project = a_project(&store, "Skunkworks").await;

        store
            .assign_project_member(&project, &alpha, ROLE_LEAD, Some(&alpha))
            .await
            .unwrap();
        store
            .assign_project_member(&project, &beta, ROLE_ENGINEER, Some(&alpha))
            .await
            .unwrap();

        let lead = store.project_lead(&project).await.unwrap().unwrap();
        assert_eq!(lead.bot_id, alpha);

        // A second lead is refused.
        assert!(
            store
                .assign_project_member(&project, &beta, ROLE_LEAD, None)
                .await
                .is_err()
        );
        // The same lead may be re-assigned without a fuss.
        assert!(
            store
                .assign_project_member(&project, &alpha, ROLE_LEAD, Some(&alpha))
                .await
                .is_ok()
        );

        let crew = store.list_project_members(&project).await.unwrap();
        assert_eq!(crew.len(), 2);
    }

    #[tokio::test]
    async fn a_member_who_does_not_exist_is_refused() {
        let store = store().await;
        let project = a_project(&store, "Orbit").await;
        assert!(
            store
                .assign_project_member(&project, "ghost", ROLE_ENGINEER, None)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_role_that_is_not_spoken_is_refused() {
        let store = store().await;
        let bot = a_bot(&store, "gamma").await;
        let project = a_project(&store, "Delta").await;
        assert!(
            store
                .assign_project_member(&project, &bot, "emperor", None)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_chat_restores_its_specialist_from_the_thread() {
        let store = store().await;
        let bot = a_bot(&store, "researcher").await;

        // The thread has to exist before it can be scoped.
        let thread_id = phoenix_core::ids::ThreadId::new();
        store
            .create_thread(thread_id, Some("research chat"), None)
            .await
            .unwrap();
        assert!(
            store
                .set_thread_bot(&thread_id.to_string(), &bot)
                .await
                .unwrap()
        );
        assert_eq!(
            store
                .thread_bot(&thread_id.to_string())
                .await
                .unwrap()
                .as_deref(),
            Some(bot.as_str())
        );

        // And a chat with an unknown specialist cannot be opened.
        assert!(
            store
                .set_thread_bot(&thread_id.to_string(), "ghost")
                .await
                .is_err()
        );

        let scoped = store.list_bot_scoped_threads(&bot, 10).await.unwrap();
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].0, thread_id.to_string());
    }

    #[tokio::test]
    async fn a_member_may_step_off_the_crew() {
        let store = store().await;
        let bot = a_bot(&store, "eta").await;
        let project = a_project(&store, "Zeta").await;
        store
            .assign_project_member(&project, &bot, ROLE_ANALYST, None)
            .await
            .unwrap();
        assert!(store.remove_project_member(&project, &bot).await.unwrap());
        let crew = store.list_project_members(&project).await.unwrap();
        assert!(crew.is_empty());
    }
}
