//! War rooms: a staged group deliberation with a quorum policy.
//!
//! A war room runs several perspectives through a question. Each turn adds a contribution
//! with a stance (support, oppose, unsure). The quorum policy decides when the room has
//! agreed:
//!
//! * `any` — one supporting contribution opens the room.
//! * `majority` — more than half of the contributions in the latest round support the
//!   question.
//! * `supermajority` — at least two thirds support it.
//! * `all` — every contribution supports it.
//!
//! The room is durable: its rounds and contributions survive a restart, and the agreement
//! is measured from what was recorded, not from a model's opinion.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{Row, params};

#[async_trait::async_trait]
pub trait WarRoomRepository: Send + Sync {
    async fn create_war_room(&self, question: &str, policy: &str) -> Result<WarRoom>;
    async fn get_war_room(&self, id: &str) -> Result<Option<WarRoom>>;
    async fn list_war_rooms(&self, state_filter: Option<&str>, limit: usize) -> Result<Vec<WarRoom>>;
    async fn list_war_contributions(&self, room_id: &str, limit: usize) -> Result<Vec<WarContribution>>;
    async fn add_war_contribution(&self, room_id: &str, author: &str, stance: &str, body: &str) -> Result<(WarContribution, Option<WarRoom>, bool)>;
    async fn close_war_room(&self, id: &str) -> Result<WarRoom>;
    async fn import_legacy(&self, rooms: &[WarRoom], contributions: &[WarContribution]) -> Result<usize>;
}

/// A war room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarRoom {
    /// The room's identifier.
    pub id: String,
    /// The question the room deliberates.
    pub question: String,
    /// The quorum policy.
    pub policy: String,
    /// The state of the room: `open` or `closed`.
    pub state: String,
    /// How many rounds the room has had.
    pub rounds: i64,
    /// When the room was created.
    pub created_at: String,
    /// When the room was closed.
    pub closed_at: Option<String>,
}

/// One contribution to a war room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarContribution {
    /// The contribution's identifier.
    pub id: String,
    /// The room it belongs to.
    pub room_id: String,
    /// Which round it belongs to.
    pub round: i64,
    /// Who contributed it.
    pub author: String,
    /// The stance: `supports`, `opposes` or `unsure`.
    pub stance: String,
    /// The contribution.
    pub body: String,
    /// When it was added.
    pub created_at: String,
}

const ROOM_COLUMNS: &str = "id, question, policy, state, rounds, created_at, closed_at";
const CONTRIBUTION_COLUMNS: &str = "id, room_id, round, author, stance, body, created_at";

fn room_row(row: &Row<'_>) -> rusqlite::Result<WarRoom> {
    Ok(WarRoom {
        id: row.get(0)?,
        question: row.get(1)?,
        policy: row.get(2)?,
        state: row.get(3)?,
        rounds: row.get(4)?,
        created_at: row.get(5)?,
        closed_at: row.get(6)?,
    })
}

fn contribution_row(row: &Row<'_>) -> rusqlite::Result<WarContribution> {
    Ok(WarContribution {
        id: row.get(0)?,
        room_id: row.get(1)?,
        round: row.get(2)?,
        author: row.get(3)?,
        stance: row.get(4)?,
        body: row.get(5)?,
        created_at: row.get(6)?,
    })
}

impl crate::Store {
    /// Export legacy war-room rows for a non-destructive copy into the primary database.
    pub async fn export_legacy_war_rooms(&self) -> Result<(Vec<WarRoom>, Vec<WarContribution>)> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut room_statement = connection
                    .prepare(&format!("SELECT {ROOM_COLUMNS} FROM war_rooms ORDER BY created_at, id"))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rooms = room_statement
                    .query_map([], room_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut contribution_statement = connection
                    .prepare(&format!("SELECT {CONTRIBUTION_COLUMNS} FROM war_room_contributions ORDER BY room_id, round, created_at, id"))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let contributions = contribution_statement
                    .query_map([], contribution_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok((rooms, contributions))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Open a war room.
    pub async fn create_war_room(&self, question: &str, policy: &str) -> Result<WarRoom> {
        let question = question.trim();
        if question.is_empty() {
            return Err(PhoenixError::Invalid("a war room needs a question".into()));
        }
        if question.len() > 4_096 {
            return Err(PhoenixError::Invalid(
                "a war room question must be at most 4096 bytes".into(),
            ));
        }
        let policy = policy.trim();
        if !["any", "majority", "supermajority", "all"].contains(&policy) {
            return Err(PhoenixError::Invalid(format!(
                "unknown quorum policy `{policy}`; expected any, majority, supermajority or all"
            )));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_question = question.to_string();
        let stored_policy = policy.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO war_rooms (id, question, policy, state, rounds, created_at) VALUES (?1, ?2, ?3, 'open', 0, ?4)",
                        params![stored_id, stored_question, stored_policy, stored_created_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(WarRoom {
            id,
            question: question.to_string(),
            policy: policy.to_string(),
            state: "open".into(),
            rounds: 0,
            created_at,
            closed_at: None,
        })
    }

    /// Read one war room.
    pub async fn get_war_room(&self, id: &str) -> Result<Option<WarRoom>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ROOM_COLUMNS} FROM war_rooms WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => {
                        Ok(Some(room_row(row).map_err(|error| {
                            PhoenixError::Storage(error.to_string())
                        })?))
                    }
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The war rooms, newest first.
    pub async fn list_war_rooms(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WarRoom>> {
        let pool = self.pool.clone();
        let state_filter = state_filter.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ROOM_COLUMNS} FROM war_rooms WHERE (?1 IS NULL OR state = ?1) ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![state_filter, limit.clamp(1, 500) as i64],
                        room_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The contributions of a room, in round order.
    pub async fn list_war_contributions(
        &self,
        room_id: &str,
        limit: usize,
    ) -> Result<Vec<WarContribution>> {
        let pool = self.pool.clone();
        let room_id = room_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {CONTRIBUTION_COLUMNS} FROM war_room_contributions WHERE room_id = ?1 ORDER BY round ASC, created_at ASC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![room_id, limit.clamp(1, 1_000) as i64], contribution_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Add a contribution to a room.
    ///
    /// The contribution starts a new round when it is the first of a round. The room is
    /// closed when the quorum policy is met or the deliberation is exhausted.
    pub async fn add_war_contribution(
        &self,
        room_id: &str,
        author: &str,
        stance: &str,
        body: &str,
    ) -> Result<(WarContribution, Option<WarRoom>, bool)> {
        let stance = stance.trim();
        if !["supports", "opposes", "unsure"].contains(&stance) {
            return Err(PhoenixError::Invalid(format!(
                "unknown stance `{stance}`; expected supports, opposes or unsure"
            )));
        }
        let body = body.trim();
        if body.is_empty() {
            return Err(PhoenixError::Invalid("a contribution needs a body".into()));
        }
        if body.len() > 32 * 1024 {
            return Err(PhoenixError::Invalid(
                "a contribution must be at most 32 KiB".into(),
            ));
        }
        let room = self
            .get_war_room(room_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "war room",
                id: room_id.to_string(),
            })?;
        if room.state == "closed" {
            return Err(PhoenixError::Invalid("the war room is closed".into()));
        }
        let contributions = self.list_war_contributions(room_id, 1_000).await?;
        let last_round = contributions.last().map(|c| c.round).unwrap_or(0);
        let round = if contributions
            .iter()
            .filter(|c| c.round == last_round)
            .any(|c| c.author == author)
        {
            // The author already spoke this round; the next contribution is a new round.
            last_round + 1
        } else {
            last_round.max(1)
        };
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_room = room_id.to_string();
        let stored_author = author.to_string();
        let stored_stance = stance.to_string();
        let stored_body = body.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute(
                    "INSERT INTO war_room_contributions (id, room_id, round, author, stance, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![stored_id, stored_room, round, stored_author, stored_stance, stored_body, stored_created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute(
                    "UPDATE war_rooms SET rounds = ?2 WHERE id = ?1",
                    params![stored_room, round],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        let contribution = WarContribution {
            id,
            room_id: room_id.to_string(),
            round,
            author: author.to_string(),
            stance: stance.to_string(),
            body: body.to_string(),
            created_at,
        };
        let current_round: Vec<&WarContribution> = contributions
            .iter()
            .filter(|contribution| contribution.round == round)
            .collect();
        let agreed = quorum_met(&room.policy, &current_round, stance);
        let room = if agreed {
            self.close_war_room(room_id).await?
        } else {
            self.get_war_room(room_id).await?.unwrap()
        };
        Ok((contribution, Some(room), agreed))
    }

    /// Close a war room.
    pub async fn close_war_room(&self, id: &str) -> Result<WarRoom> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let closed_id = id.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE war_rooms SET state = 'closed', closed_at = datetime('now') WHERE id = ?1 AND state = 'open'",
                        params![closed_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        self.get_war_room(&id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "war room",
                id: id.clone(),
            })
    }
}

#[async_trait::async_trait]
impl WarRoomRepository for crate::Store {
    async fn create_war_room(&self, question: &str, policy: &str) -> Result<WarRoom> {
        crate::Store::create_war_room(self, question, policy).await
    }
    async fn get_war_room(&self, id: &str) -> Result<Option<WarRoom>> {
        crate::Store::get_war_room(self, id).await
    }
    async fn list_war_rooms(&self, state_filter: Option<&str>, limit: usize) -> Result<Vec<WarRoom>> {
        crate::Store::list_war_rooms(self, state_filter, limit).await
    }
    async fn list_war_contributions(&self, room_id: &str, limit: usize) -> Result<Vec<WarContribution>> {
        crate::Store::list_war_contributions(self, room_id, limit).await
    }
    async fn add_war_contribution(&self, room_id: &str, author: &str, stance: &str, body: &str) -> Result<(WarContribution, Option<WarRoom>, bool)> {
        crate::Store::add_war_contribution(self, room_id, author, stance, body).await
    }
    async fn close_war_room(&self, id: &str) -> Result<WarRoom> {
        crate::Store::close_war_room(self, id).await
    }
    async fn import_legacy(&self, _rooms: &[WarRoom], _contributions: &[WarContribution]) -> Result<usize> {
        Err(PhoenixError::Unavailable("legacy war-room import is available only through SurrealDB".into()))
    }
}

/// Whether a stance meets a quorum policy.
///
/// The quorum is measured against the stance that just landed. `any` and `all` are
/// absolute; `majority` and `supermajority` are checked against the contributions of the
/// current round.
pub fn quorum_met(policy: &str, current_round: &[&WarContribution], new_stance: &str) -> bool {
    let supporting = current_round
        .iter()
        .filter(|contribution| contribution.stance == "supports")
        .count()
        + usize::from(new_stance == "supports");
    let total = current_round.len() + 1;
    match policy {
        "any" => supporting > 0,
        "majority" => supporting * 2 > total,
        "supermajority" => supporting * 3 >= total * 2,
        "all" => supporting == total,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_room_opens_and_accepts_contributions() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("war.db")).unwrap();
        let room = store
            .create_war_room("should we ship this?", "any")
            .await
            .unwrap();
        assert_eq!(room.state, "open");
        let (contribution, updated, agreed) = store
            .add_war_contribution(&room.id, "a", "supports", "the tests pass")
            .await
            .unwrap();
        assert!(agreed);
        assert_eq!(contribution.stance, "supports");
        assert_eq!(updated.unwrap().state, "closed");
    }

    #[tokio::test]
    async fn a_support_moves_a_room_towards_agreement() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("war.db")).unwrap();
        let room = store
            .create_war_room("should we?", "majority")
            .await
            .unwrap();
        let (_, updated, agreed) = store
            .add_war_contribution(&room.id, "a", "supports", "yes")
            .await
            .unwrap();
        assert!(agreed);
        assert_eq!(updated.unwrap().state, "closed");
    }

    #[tokio::test]
    async fn an_unknown_policy_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("war.db")).unwrap();
        assert!(
            store
                .create_war_room("question", "unanimous")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_contribution_with_an_unknown_stance_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("war.db")).unwrap();
        let room = store.create_war_room("question", "any").await.unwrap();
        assert!(
            store
                .add_war_contribution(&room.id, "a", "abstain", "body")
                .await
                .is_err()
        );
    }
}
