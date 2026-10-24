//! The nested groups.
//!
//! A group may sit under many parents and have exactly one that holds the authority.
//! The distinction matters: a group that is *visible* in five places is seen five times,
//! but the group that decides what happens to it is one. Two authority parents would
//! mean two answers to the same question, and a relay that loops through the hierarchy
//! would deliver a message to itself.
//!
//! The relay carries its provenance: a message that arrives in a group through a relay
//! says which group it came from, and the hop guard stops it before a message has been
//! round the hierarchy twice.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{Row, params};

/// The kind of a parent link.
pub const KIND_VISIBILITY: &str = "visibility";

/// The kind of a parent link that holds the authority.
pub const KIND_AUTHORITY: &str = "authority";

/// The most hops a relay may make.
pub const DEFAULT_MAX_HOPS: usize = 4;

const PARENT_COLUMNS: &str = "group_id, parent_id, kind, created_at";

const RELAY_COLUMNS: &str =
    "id, message_id, from_group_id, to_group_id, forwarded_from, hops, created_at";

/// One parent link.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupParentRow {
    /// The group the link is for.
    pub group_id: String,
    /// The parent.
    pub parent_id: String,
    /// `visibility` or `authority`.
    pub kind: String,
    /// When the link was made.
    pub created_at: String,
}

/// One relay.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupRelayRow {
    /// The relay's identifier.
    pub id: String,
    /// The message that was relayed.
    pub message_id: String,
    /// The group the message came from.
    pub from_group_id: String,
    /// The group the message went to.
    pub to_group_id: String,
    /// The group the message originally came from, when it was relayed onwards.
    pub forwarded_from: Option<String>,
    /// How many hops the message has made.
    pub hops: i64,
    /// When the relay was made.
    pub created_at: String,
}

fn parent_row(row: &Row<'_>) -> rusqlite::Result<GroupParentRow> {
    Ok(GroupParentRow {
        group_id: row.get(0)?,
        parent_id: row.get(1)?,
        kind: row.get(2)?,
        created_at: row.get(3)?,
    })
}

fn relay_row(row: &Row<'_>) -> rusqlite::Result<GroupRelayRow> {
    Ok(GroupRelayRow {
        id: row.get(0)?,
        message_id: row.get(1)?,
        from_group_id: row.get(2)?,
        to_group_id: row.get(3)?,
        forwarded_from: row.get(4)?,
        hops: row.get(5)?,
        created_at: row.get(6)?,
    })
}

impl crate::Store {
    /// Add a parent to a group.
    ///
    /// A group has at most one authority parent. A second one is refused rather than
    /// replacing the first: two authority parents would mean two answers to the same
    /// question, and the one that lost would not know it had lost.
    pub async fn add_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> Result<bool> {
        if group_id.trim().is_empty() || parent_id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a parent link needs a group and a parent".into(),
            ));
        }
        if kind != KIND_VISIBILITY && kind != KIND_AUTHORITY {
            return Err(PhoenixError::Invalid(format!(
                "a parent link must be `{KIND_VISIBILITY}` or `{KIND_AUTHORITY}`"
            )));
        }
        if group_id == parent_id {
            return Err(PhoenixError::Invalid(
                "a group cannot be its own parent".into(),
            ));
        }
        let pool = self.pool.clone();
        let group_id = group_id.trim().to_string();
        let parent_id = parent_id.trim().to_string();
        let kind = kind.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                if kind == KIND_AUTHORITY {
                    let existing: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM group_parents WHERE group_id = ?1 AND kind = 'authority'",
                            params![group_id],
                            |row| row.get(0),
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    if existing > 0 {
                        return Err(PhoenixError::Invalid(format!(
                            "the group `{group_id}` already has an authority parent"
                        )));
                    }
                }
                let changed = conn
                    .execute(
                        "INSERT OR IGNORE INTO group_parents (group_id, parent_id, kind, created_at) VALUES (?1, ?2, ?3, datetime('now'))",
                        params![group_id, parent_id, kind],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove a parent link.
    pub async fn remove_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let group_id = group_id.trim().to_string();
        let parent_id = parent_id.trim().to_string();
        let kind = kind.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let removed = conn
                    .execute(
                        "DELETE FROM group_parents WHERE group_id = ?1 AND parent_id = ?2 AND kind = ?3",
                        params![group_id, parent_id, kind],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The parent links of a group.
    pub async fn list_group_parents(&self, group_id: &str) -> Result<Vec<GroupParentRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {PARENT_COLUMNS} FROM group_parents WHERE group_id = ?1 ORDER BY kind ASC, created_at ASC, parent_id ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![group_id], parent_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The parent that holds the authority over a group.
    pub async fn authority_parent(&self, group_id: &str) -> Result<Option<String>> {
        let pool = self.pool.clone();
        let group_id = group_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(
                        "SELECT parent_id FROM group_parents WHERE group_id = ?1 AND kind = 'authority' LIMIT 1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![group_id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(Some(
                        row.get::<_, String>(0)
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    )),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The parents a group is visible in.
    pub async fn visibility_parents(&self, group_id: &str) -> Result<Vec<String>> {
        Ok(self
            .list_group_parents(group_id)
            .await?
            .into_iter()
            .filter(|parent| parent.kind == KIND_VISIBILITY)
            .map(|parent| parent.parent_id)
            .collect())
    }

    /// The relays of a message.
    pub async fn list_group_relays(&self, message_id: &str) -> Result<Vec<GroupRelayRow>> {
        let pool = self.pool.clone();
        let message_id = message_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {RELAY_COLUMNS} FROM group_relays WHERE message_id = ?1 ORDER BY created_at ASC, rowid ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![message_id], relay_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Relay a message from one group to another.
    ///
    /// The relay records where the message came from and how many hops it has made. The
    /// hop guard refuses a relay that would send the message round the hierarchy again,
    /// which is what a cycle of parent links would do.
    pub async fn relay_group_message(
        &self,
        message_id: &str,
        from_group_id: &str,
        to_group_id: &str,
        max_hops: usize,
    ) -> Result<GroupRelayRow> {
        if message_id.trim().is_empty() {
            return Err(PhoenixError::Invalid("a relay needs a message".into()));
        }
        if from_group_id.trim() == to_group_id.trim() {
            return Err(PhoenixError::Invalid(
                "a message cannot be relayed to the group it is already in".into(),
            ));
        }
        let previous = self.list_group_relays(message_id).await?;
        let hops = previous.len() as i64 + 1;
        if hops > max_hops.max(1) as i64 {
            return Err(PhoenixError::Invalid(format!(
                "the message has already made {previous_hops} hops; the guard stops it at {limit}",
                previous_hops = previous.len(),
                limit = max_hops.max(1)
            )));
        }
        let forwarded_from = previous.last().map(|relay| relay.from_group_id.clone());

        let id = uuid::Uuid::new_v4().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_message = message_id.trim().to_string();
        let stored_from = from_group_id.trim().to_string();
        let stored_to = to_group_id.trim().to_string();
        let stored_forwarded = forwarded_from.clone();
        let stored_created = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_relays (id, message_id, from_group_id, to_group_id, forwarded_from, hops, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        stored_id,
                        stored_message,
                        stored_from,
                        stored_to,
                        stored_forwarded,
                        hops,
                        stored_created,
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(GroupRelayRow {
            id,
            message_id: message_id.trim().to_string(),
            from_group_id: from_group_id.trim().to_string(),
            to_group_id: to_group_id.trim().to_string(),
            forwarded_from,
            hops,
            created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    // The FKs the migration enforces mean a parent link and a relay hang off real
    // groups and a real message, so the tests seed them through the public APIs.
    async fn seed_group(store: &crate::Store, id: &str) {
        store
            .insert_group(&crate::groups::GroupRow {
                id: id.to_string(),
                name: format!("group-{id}"),
                parent_id: None,
                project_id: None,
                description: None,
                state: "active".to_string(),
                policy: "{}".to_string(),
                owner_id: None,
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: None,
                archived_at: None,
            })
            .await
            .unwrap();
    }

    async fn seed_group_message(store: &crate::Store, id: &str, group_id: &str) {
        store
            .insert_group_message(&crate::groups::GroupMessageRow {
                id: id.to_string(),
                group_id: group_id.to_string(),
                from_bot: "bot-a".to_string(),
                to_bot: None,
                kind: "text".to_string(),
                content: "hello".to_string(),
                payload: "{}".to_string(),
                correlation_id: None,
                reply_to: None,
                status: "unread".to_string(),
                pinned: false,
                read_at: None,
                acked_at: None,
                created_at: "2026-01-01T00:00:00Z".to_string(),
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_group_may_be_visible_in_many_places_but_have_one_authority() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("nested.db")).unwrap();
        seed_group(&store, "child").await;
        seed_group(&store, "p1").await;
        seed_group(&store, "p2").await;
        assert!(
            store
                .add_group_parent("child", "p1", KIND_VISIBILITY)
                .await
                .unwrap()
        );
        assert!(
            store
                .add_group_parent("child", "p2", KIND_VISIBILITY)
                .await
                .unwrap()
        );
        assert!(
            store
                .add_group_parent("child", "p1", KIND_AUTHORITY)
                .await
                .unwrap()
        );
        // A second authority parent is refused.
        assert!(
            store
                .add_group_parent("child", "p2", KIND_AUTHORITY)
                .await
                .is_err()
        );
        assert_eq!(
            store.authority_parent("child").await.unwrap().as_deref(),
            Some("p1")
        );
        let visible = store.visibility_parents("child").await.unwrap();
        assert_eq!(visible.len(), 2);
    }

    #[tokio::test]
    async fn a_group_cannot_be_its_own_parent() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("nested.db")).unwrap();
        assert!(
            store
                .add_group_parent("g", "g", KIND_VISIBILITY)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_relay_records_its_provenance_and_the_guard_stops_the_loop() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("nested.db")).unwrap();
        for id in ["a", "b", "c", "d"] {
            seed_group(&store, id).await;
        }
        seed_group_message(&store, "m1", "a").await;
        let first = store.relay_group_message("m1", "a", "b", 2).await.unwrap();
        assert_eq!(first.hops, 1);
        assert!(first.forwarded_from.is_none());

        let second = store.relay_group_message("m1", "b", "c", 2).await.unwrap();
        assert_eq!(second.hops, 2);
        assert_eq!(second.forwarded_from.as_deref(), Some("a"));

        // The third hop is past the guard.
        assert!(store.relay_group_message("m1", "c", "d", 2).await.is_err());
    }

    #[tokio::test]
    async fn a_message_cannot_be_relayed_to_the_group_it_is_in() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("nested.db")).unwrap();
        assert!(store.relay_group_message("m1", "a", "a", 4).await.is_err());
    }
}
