//! Group storage: the multi-agent organisation tree.
//!
//! A group binds bots to each other for conversation and coordination. Groups form a tree, and
//! the tree operations are cycle-checked so a group can never become its own ancestor.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{params, OptionalExtension, Row};
use std::collections::HashSet;

use crate::store::Store;

/// A durable chat organisation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupRow {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub project_id: Option<String>,
    pub description: Option<String>,
    /// `active`, `paused` or `archived`.
    pub state: String,
    /// The routing policy, as JSON.
    pub policy: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
}

/// A member of a group.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupMemberRow {
    pub group_id: String,
    pub bot_name: String,
    pub role: Option<String>,
    /// `active` or `excluded`.
    pub state: String,
    pub joined_at: String,
}

/// A message in a group transcript.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupMessageRow {
    pub id: String,
    pub group_id: String,
    pub from_bot: String,
    pub to_bot: Option<String>,
    pub kind: String,
    pub content: String,
    pub payload: String,
    pub correlation_id: Option<String>,
    pub reply_to: Option<String>,
    /// `unread`, `read` or `acked`.
    pub status: String,
    pub pinned: bool,
    pub read_at: Option<String>,
    pub acked_at: Option<String>,
    pub created_at: String,
}

/// A presence record.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupPresenceRow {
    pub group_id: String,
    pub bot_name: String,
    pub status: String,
    pub note: Option<String>,
    pub last_seen_at: String,
}

/// An activity record.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupActivityRow {
    pub id: String,
    pub group_id: String,
    pub bot_name: String,
    pub kind: String,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

/// A resource claim.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupClaimRow {
    pub id: String,
    pub group_id: String,
    pub bot_name: String,
    pub resource: String,
    pub detail: Option<String>,
    /// `held` or `released`.
    pub state: String,
    pub claimed_at: String,
    pub released_at: Option<String>,
}

/// A routing rule.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupRuleRow {
    pub id: String,
    pub group_id: String,
    pub kind: String,
    pub pattern: String,
    pub action: String,
    pub enabled: bool,
    pub created_at: String,
}

/// A link between groups.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupLinkRow {
    pub id: String,
    pub group_id: String,
    pub target_group_id: String,
    pub kind: String,
    pub position: i64,
    pub created_at: String,
}

/// A group-scoped goal.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupGoalRow {
    pub id: String,
    pub group_id: String,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub owner_bot: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// A group event.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupEventRow {
    pub id: String,
    pub group_id: String,
    pub seq: i64,
    pub kind: String,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

impl Store {
    // ---- groups ------------------------------------------------------------

    /// Insert a group.
    pub async fn insert_group(&self, group: &GroupRow) -> Result<()> {
        let pool = self.pool.clone();
        let group = group.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO groups(id, name, parent_id, project_id, description, state, policy,
                                        owner_id, created_at, updated_at, archived_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        group.id,
                        group.name,
                        group.parent_id,
                        group.project_id,
                        group.description,
                        group.state,
                        group.policy,
                        group.owner_id,
                        group.created_at,
                        group.updated_at,
                        group.archived_at
                    ],
                )
                .map_err(|error| {
                    if is_unique_violation(&error) {
                        PhoenixError::Invalid("a group with that name already exists".into())
                    } else {
                        PhoenixError::Storage(error.to_string())
                    }
                })?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a group.
    pub async fn get_group(&self, id: &str) -> Result<Option<GroupRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, name, parent_id, project_id, description, state, policy, owner_id,
                            created_at, updated_at, archived_at
                     FROM groups WHERE id = ?1",
                    params![id],
                    |row| map_group(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a group by name.
    pub async fn get_group_by_name(&self, name: &str) -> Result<Option<GroupRow>> {
        let pool = self.pool.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, name, parent_id, project_id, description, state, policy, owner_id,
                            created_at, updated_at, archived_at
                     FROM groups WHERE name = ?1",
                    params![name],
                    |row| map_group(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List every group, or only the children of a parent.
    pub async fn list_groups(
        &self,
        parent_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<GroupRow>> {
        let pool = self.pool.clone();
        let parent_id = parent_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, parent_id, project_id, description, state, policy,
                                owner_id, created_at, updated_at, archived_at
                         FROM groups
                         WHERE (?1 IS NULL AND parent_id IS NULL) OR parent_id = ?1
                         ORDER BY created_at ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![parent_id, limit as i64], |row| map_group(row))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the groups a project owns.
    pub async fn list_groups_by_project(&self, project_id: &str) -> Result<Vec<GroupRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, parent_id, project_id, description, state, policy,
                                owner_id, created_at, updated_at, archived_at
                         FROM groups WHERE project_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| map_group(row))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Replace a group's mutable fields.
    pub async fn update_group(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        policy: Option<&str>,
        state: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let name = name.map(str::to_string);
        let description = description.map(str::to_string);
        let policy = policy.map(str::to_string);
        let state = state.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE groups SET
                            name = COALESCE(?2, name),
                            description = COALESCE(?3, description),
                            policy = COALESCE(?4, policy),
                            state = COALESCE(?5, state),
                            updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, name, description, policy, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Bind a group to a project, or clear the binding.
    pub async fn set_group_project(&self, id: &str, project_id: Option<&str>) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let project_id = project_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE groups SET project_id = ?2, updated_at = datetime('now') WHERE id = ?1",
                        params![id, project_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Move a group under a new parent, refusing a move that would create a cycle.
    pub async fn move_group(&self, id: &str, parent_id: Option<&str>) -> Result<bool> {
        if let Some(parent) = parent_id {
            if parent == id {
                return Err(PhoenixError::Invalid(
                    "a group cannot be its own parent".into(),
                ));
            }
            if self.is_descendant(parent, id).await? {
                return Err(PhoenixError::Invalid(
                    "a group cannot be moved under one of its own descendants".into(),
                ));
            }
        }
        let pool = self.pool.clone();
        let id = id.to_string();
        let parent_id = parent_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE groups SET parent_id = ?2, updated_at = datetime('now') WHERE id = ?1",
                        params![id, parent_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete a group and everything under it.
    pub async fn delete_group(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM groups WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Whether `candidate` sits below `ancestor` in the group tree.
    pub async fn is_descendant(&self, candidate: &str, ancestor: &str) -> Result<bool> {
        let mut current = Some(candidate.to_string());
        let mut hops = 0;
        while let Some(id) = current {
            hops += 1;
            if hops > 64 {
                return Ok(false);
            }
            let row = self.get_group(&id).await?;
            match row {
                Some(group) => current = group.parent_id,
                None => return Ok(false),
            }
            if let Some(parent) = current.as_deref() {
                if parent == ancestor {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The ancestors of a group, from the root downwards.
    pub async fn group_ancestors(&self, id: &str) -> Result<Vec<GroupRow>> {
        let mut chain: Vec<GroupRow> = Vec::new();
        let mut current = self.get_group(id).await?;
        let mut hops = 0;
        while let Some(group) = current {
            hops += 1;
            if hops > 64 {
                break;
            }
            let parent_id = group.parent_id.clone();
            current = match parent_id.as_deref() {
                Some(parent) => self.get_group(parent).await?,
                None => None,
            };
            if let Some(parent) = current.clone() {
                chain.push(parent);
            }
        }
        chain.reverse();
        Ok(chain)
    }

    /// The descendants of a group.
    pub async fn group_descendants(&self, id: &str) -> Result<Vec<GroupRow>> {
        let mut found = Vec::new();
        let mut frontier = vec![id.to_string()];
        let mut hops = 0;
        while let Some(parent) = frontier.pop() {
            hops += 1;
            if hops > 64 {
                break;
            }
            for child in self.list_groups(Some(&parent), 1000).await? {
                frontier.push(child.id.clone());
                found.push(child);
            }
        }
        Ok(found)
    }

    // ---- members -----------------------------------------------------------

    /// Add a member to a group.
    pub async fn add_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
        role: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        let bot_name = bot_name.to_string();
        let role = role.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_members(group_id, bot_name, role, state)
                     VALUES (?1, ?2, ?3, 'active')
                     ON CONFLICT(group_id, bot_name) DO UPDATE SET
                        role = excluded.role, state = 'active'",
                    params![group_id, bot_name, role],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove a member from a group.
    pub async fn remove_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        let bot_name = bot_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM group_members WHERE group_id = ?1 AND bot_name = ?2",
                        params![group_id, bot_name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Exclude a member from a group without removing them.
    pub async fn exclude_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        let bot_name = bot_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE group_members SET state = 'excluded'
                         WHERE group_id = ?1 AND bot_name = ?2",
                        params![group_id, bot_name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's members.
    pub async fn list_group_members(&self, group_id: &str) -> Result<Vec<GroupMemberRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT group_id, bot_name, role, state, joined_at
                         FROM group_members WHERE group_id = ?1 ORDER BY bot_name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id], |row| {
                        Ok(GroupMemberRow {
                            group_id: row.get(0)?,
                            bot_name: row.get(1)?,
                            role: row.get(2)?,
                            state: row.get(3)?,
                            joined_at: row.get(4)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Whether a bot is an active member of a group.
    pub async fn is_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        Ok(self
            .list_group_members(group_id)
            .await?
            .iter()
            .any(|member| member.bot_name == bot_name && member.state == "active"))
    }

    // ---- messages ----------------------------------------------------------

    /// Post a message to a group.
    pub async fn insert_group_message(&self, message: &GroupMessageRow) -> Result<()> {
        let pool = self.pool.clone();
        let message = message.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_messages(id, group_id, from_bot, to_bot, kind, content,
                                                payload, correlation_id, reply_to, status, pinned,
                                                read_at, acked_at, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                    params![
                        message.id,
                        message.group_id,
                        message.from_bot,
                        message.to_bot,
                        message.kind,
                        message.content,
                        message.payload,
                        message.correlation_id,
                        message.reply_to,
                        message.status,
                        i64::from(message.pinned),
                        message.read_at,
                        message.acked_at,
                        message.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's messages.
    pub async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> Result<Vec<GroupMessageRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, group_id, from_bot, to_bot, kind, content, payload,
                                correlation_id, reply_to, status, pinned, read_at, acked_at, created_at
                         FROM group_messages WHERE group_id = ?1
                         ORDER BY created_at ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id, limit as i64], |row| map_group_message(row))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a single group message.
    pub async fn get_group_message(&self, id: &str) -> Result<Option<GroupMessageRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, group_id, from_bot, to_bot, kind, content, payload, correlation_id,
                            reply_to, status, pinned, read_at, acked_at, created_at
                     FROM group_messages WHERE id = ?1",
                    params![id],
                    |row| map_group_message(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Update a message's status, pin flag and read state.
    pub async fn update_group_message(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let status = status.map(str::to_string);
        let pinned = pinned.map(i64::from);
        let read_at = read_at.map(|value| value.as_deref().map(str::to_string));
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE group_messages SET
                            status = COALESCE(?2, status),
                            pinned = COALESCE(?3, pinned),
                            read_at = COALESCE(?4, read_at)
                         WHERE id = ?1",
                        params![id, status, pinned, read_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Replace the non-empty body of a group message without altering its identity,
    /// delivery state, reactions, or relationship metadata.
    pub async fn update_group_message_content(&self, id: &str, content: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_owned();
        let content = content.to_owned();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE group_messages SET content = ?2 WHERE id = ?1",
                        params![id, content],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete a message.
    pub async fn delete_group_message(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM group_messages WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count the unread messages addressed to a bot in a group.
    pub async fn count_group_unread(&self, group_id: &str, bot_name: &str) -> Result<usize> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        let bot_name = bot_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let count: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM group_messages
                         WHERE group_id = ?1 AND to_bot = ?2 AND status = 'unread'",
                        params![group_id, bot_name],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count as usize)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a reaction to a message.
    pub async fn react_to_group_message(
        &self,
        message_id: &str,
        bot_name: &str,
        reaction: &str,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let message_id = message_id.to_string();
        let bot_name = bot_name.to_string();
        let reaction = reaction.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_message_reactions(message_id, bot_name, reaction)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(message_id, bot_name, reaction) DO NOTHING",
                    params![message_id, bot_name, reaction],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The reactions recorded against a message.
    pub async fn group_message_reactions(&self, message_id: &str) -> Result<Vec<(String, String)>> {
        let pool = self.pool.clone();
        let message_id = message_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT bot_name, reaction FROM group_message_reactions
                         WHERE message_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![message_id], |row| Ok((row.get(0)?, row.get(1)?)))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record that a bot read a message.
    pub async fn mark_group_message_read(&self, message_id: &str, bot_name: &str) -> Result<()> {
        let pool = self.pool.clone();
        let message_id = message_id.to_string();
        let bot_name = bot_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_message_reads(message_id, bot_name)
                     VALUES (?1, ?2) ON CONFLICT(message_id, bot_name) DO NOTHING",
                    params![message_id, bot_name],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The bots that read a message.
    pub async fn group_message_readers(&self, message_id: &str) -> Result<Vec<String>> {
        let pool = self.pool.clone();
        let message_id = message_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT bot_name FROM group_message_reads
                         WHERE message_id = ?1 ORDER BY read_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![message_id], |row| row.get::<_, String>(0))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- presence, activity, claims ---------------------------------------

    /// Record a bot's presence in a group.
    pub async fn set_group_presence(
        &self,
        group_id: &str,
        bot_name: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        let bot_name = bot_name.to_string();
        let status = status.to_string();
        let note = note.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_presence(group_id, bot_name, status, note, last_seen_at)
                     VALUES (?1, ?2, ?3, ?4, datetime('now'))
                     ON CONFLICT(group_id, bot_name) DO UPDATE SET
                        status = excluded.status, note = excluded.note,
                        last_seen_at = datetime('now')",
                    params![group_id, bot_name, status, note],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's presence records.
    pub async fn list_group_presence(&self, group_id: &str) -> Result<Vec<GroupPresenceRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT group_id, bot_name, status, note, last_seen_at
                         FROM group_presence WHERE group_id = ?1 ORDER BY bot_name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id], |row| {
                        Ok(GroupPresenceRow {
                            group_id: row.get(0)?,
                            bot_name: row.get(1)?,
                            status: row.get(2)?,
                            note: row.get(3)?,
                            last_seen_at: row.get(4)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record an activity entry.
    pub async fn insert_group_activity(&self, activity: &GroupActivityRow) -> Result<()> {
        let pool = self.pool.clone();
        let activity = activity.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_activity(id, group_id, bot_name, kind, message, payload, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        activity.id,
                        activity.group_id,
                        activity.bot_name,
                        activity.kind,
                        activity.message,
                        activity.payload,
                        activity.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's activity.
    pub async fn list_group_activity(
        &self,
        group_id: &str,
        bot_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<GroupActivityRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        let bot_name = bot_name.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, group_id, bot_name, kind, message, payload, created_at
                         FROM group_activity
                         WHERE group_id = ?1 AND (?2 IS NULL OR bot_name = ?2)
                         ORDER BY created_at DESC LIMIT ?3",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id, bot_name, limit as i64], |row| {
                        Ok(GroupActivityRow {
                            id: row.get(0)?,
                            group_id: row.get(1)?,
                            bot_name: row.get(2)?,
                            kind: row.get(3)?,
                            message: row.get(4)?,
                            payload: row.get(5)?,
                            created_at: row.get(6)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Claim a resource inside a group.
    pub async fn claim_group_resource(
        &self,
        id: &str,
        group_id: &str,
        bot_name: &str,
        resource: &str,
        detail: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let group_id = group_id.to_string();
        let bot_name = bot_name.to_string();
        let resource = resource.to_string();
        let detail = detail.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_claims(id, group_id, bot_name, resource, detail, state)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'held')
                     ON CONFLICT(group_id, resource) DO UPDATE SET
                        bot_name = excluded.bot_name, detail = excluded.detail,
                        state = 'held', released_at = NULL",
                    params![id, group_id, bot_name, resource, detail],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Release a resource claim.
    pub async fn release_group_claim(&self, group_id: &str, resource: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        let resource = resource.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE group_claims SET state = 'released', released_at = datetime('now')
                         WHERE group_id = ?1 AND resource = ?2 AND state = 'held'",
                        params![group_id, resource],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's claims.
    pub async fn list_group_claims(&self, group_id: &str) -> Result<Vec<GroupClaimRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, group_id, bot_name, resource, detail, state, claimed_at, released_at
                         FROM group_claims WHERE group_id = ?1 ORDER BY claimed_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id], |row| {
                        Ok(GroupClaimRow {
                            id: row.get(0)?,
                            group_id: row.get(1)?,
                            bot_name: row.get(2)?,
                            resource: row.get(3)?,
                            detail: row.get(4)?,
                            state: row.get(5)?,
                            claimed_at: row.get(6)?,
                            released_at: row.get(7)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- rules, links, goals, events ---------------------------------------

    /// Insert a routing rule.
    pub async fn insert_group_rule(&self, rule: &GroupRuleRow) -> Result<()> {
        let pool = self.pool.clone();
        let rule = rule.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_rules(id, group_id, kind, pattern, action, enabled, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        rule.id,
                        rule.group_id,
                        rule.kind,
                        rule.pattern,
                        rule.action,
                        i64::from(rule.enabled),
                        rule.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's rules.
    pub async fn list_group_rules(&self, group_id: &str) -> Result<Vec<GroupRuleRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, group_id, kind, pattern, action, enabled, created_at
                         FROM group_rules WHERE group_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id], |row| {
                        Ok(GroupRuleRow {
                            id: row.get(0)?,
                            group_id: row.get(1)?,
                            kind: row.get(2)?,
                            pattern: row.get(3)?,
                            action: row.get(4)?,
                            enabled: row.get::<_, i64>(5)? != 0,
                            created_at: row.get(6)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete a routing rule.
    pub async fn delete_group_rule(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM group_rules WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Link two groups.
    pub async fn insert_group_link(&self, link: &GroupLinkRow) -> Result<()> {
        let pool = self.pool.clone();
        let link = link.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_links(id, group_id, target_group_id, kind, position, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(group_id, target_group_id) DO UPDATE SET kind = excluded.kind",
                    params![
                        link.id,
                        link.group_id,
                        link.target_group_id,
                        link.kind,
                        link.position,
                        link.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's links.
    pub async fn list_group_links(&self, group_id: &str) -> Result<Vec<GroupLinkRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, group_id, target_group_id, kind, position, created_at
                         FROM group_links WHERE group_id = ?1 ORDER BY position ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id], |row| {
                        Ok(GroupLinkRow {
                            id: row.get(0)?,
                            group_id: row.get(1)?,
                            target_group_id: row.get(2)?,
                            kind: row.get(3)?,
                            position: row.get(4)?,
                            created_at: row.get(5)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Atomically replace the display order for exactly the links in one group.
    pub async fn reorder_group_links(
        &self,
        group_id: &str,
        ordered_ids: &[String],
    ) -> Result<Vec<GroupLinkRow>> {
        if ordered_ids.iter().collect::<HashSet<_>>().len() != ordered_ids.len() {
            return Err(PhoenixError::Invalid(
                "link_ids must not contain duplicates".into(),
            ));
        }
        let pool = self.pool.clone();
        let group_id = group_id.to_owned();
        let stored_group_id = group_id.clone();
        let ordered_ids = ordered_ids.to_vec();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let transaction = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut statement = transaction
                    .prepare("SELECT id FROM group_links WHERE group_id = ?1")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let existing = statement
                    .query_map(params![stored_group_id.clone()], |row| {
                        row.get::<_, String>(0)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .collect::<std::result::Result<HashSet<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                drop(statement);
                if existing.len() != ordered_ids.len()
                    || ordered_ids.iter().any(|id| !existing.contains(id))
                {
                    return Err(PhoenixError::Invalid(
                        "link_ids must contain every current group link exactly once".into(),
                    ));
                }
                for (position, id) in ordered_ids.iter().enumerate() {
                    transaction
                        .execute(
                            "UPDATE group_links SET position = ?3 WHERE group_id = ?1 AND id = ?2",
                            params![stored_group_id.clone(), id, position as i64],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                transaction
                    .commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        self.list_group_links(&group_id).await
    }

    /// Remove a link.
    pub async fn delete_group_link(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM group_links WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert a group goal.
    pub async fn insert_group_goal(&self, goal: &GroupGoalRow) -> Result<()> {
        let pool = self.pool.clone();
        let goal = goal.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO group_goals(id, group_id, title, description, state, owner_bot,
                                            created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        goal.id,
                        goal.group_id,
                        goal.title,
                        goal.description,
                        goal.state,
                        goal.owner_bot,
                        goal.created_at,
                        goal.updated_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's goals.
    pub async fn list_group_goals(&self, group_id: &str) -> Result<Vec<GroupGoalRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, group_id, title, description, state, owner_bot, created_at, updated_at
                         FROM group_goals WHERE group_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id], |row| {
                        Ok(GroupGoalRow {
                            id: row.get(0)?,
                            group_id: row.get(1)?,
                            title: row.get(2)?,
                            description: row.get(3)?,
                            state: row.get(4)?,
                            owner_bot: row.get(5)?,
                            created_at: row.get(6)?,
                            updated_at: row.get(7)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Update a group goal's state.
    pub async fn update_group_goal_state(&self, id: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE group_goals SET state = ?2, updated_at = datetime('now') WHERE id = ?1",
                        params![id, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Append an event to a group's journal.
    pub async fn append_group_event(&self, event: &GroupEventRow) -> Result<i64> {
        let pool = self.pool.clone();
        let event = event.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let seq: i64 = conn
                    .query_row(
                        "SELECT COALESCE(MAX(seq), 0) + 1 FROM group_events WHERE group_id = ?1",
                        params![event.group_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                conn.execute(
                    "INSERT INTO group_events(id, group_id, seq, kind, actor, message, payload, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        event.id,
                        event.group_id,
                        seq,
                        event.kind,
                        event.actor,
                        event.message,
                        event.payload,
                        event.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(seq)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a group's events.
    pub async fn list_group_events(
        &self,
        group_id: &str,
        limit: usize,
    ) -> Result<Vec<GroupEventRow>> {
        let pool = self.pool.clone();
        let group_id = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, group_id, seq, kind, actor, message, payload, created_at
                         FROM group_events WHERE group_id = ?1 ORDER BY seq ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![group_id, limit as i64], |row| {
                        Ok(GroupEventRow {
                            id: row.get(0)?,
                            group_id: row.get(1)?,
                            seq: row.get(2)?,
                            kind: row.get(3)?,
                            actor: row.get(4)?,
                            message: row.get(5)?,
                            payload: row.get(6)?,
                            created_at: row.get(7)?,
                        })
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

fn map_group(row: &Row<'_>) -> rusqlite::Result<GroupRow> {
    Ok(GroupRow {
        id: row.get(0)?,
        name: row.get(1)?,
        parent_id: row.get(2)?,
        project_id: row.get(3)?,
        description: row.get(4)?,
        state: row.get(5)?,
        policy: row.get(6)?,
        owner_id: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        archived_at: row.get(10)?,
    })
}

fn map_group_message(row: &Row<'_>) -> rusqlite::Result<GroupMessageRow> {
    Ok(GroupMessageRow {
        id: row.get(0)?,
        group_id: row.get(1)?,
        from_bot: row.get(2)?,
        to_bot: row.get(3)?,
        kind: row.get(4)?,
        content: row.get(5)?,
        payload: row.get(6)?,
        correlation_id: row.get(7)?,
        reply_to: row.get(8)?,
        status: row.get(9)?,
        pinned: row.get::<_, i64>(10)? != 0,
        read_at: row.get(11)?,
        acked_at: row.get(12)?,
        created_at: row.get(13)?,
    })
}

fn is_unique_violation(error: &rusqlite::Error) -> bool {
    match error {
        rusqlite::Error::SqliteFailure(inner, _) => {
            inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                || inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
        }
        _ => false,
    }
}
