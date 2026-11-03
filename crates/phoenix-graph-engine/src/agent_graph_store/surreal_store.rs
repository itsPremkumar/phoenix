//! SurrealDB-backed agent graph store.
//!
//! Directional thread-spawn edges persist in the `thread_spawn_edge` table. A
//! child thread has at most one incoming edge, so the record id **is** the
//! child's thread id (a plain string record id, built with the SDK's typed
//! [`RecordId`] entry point — never interpolated into a query string). The
//! parent and status are columns, so re-inserting a child replaces its parent
//! and status, exactly as the trait requires.
//!
//! The store follows the `phoenix-storage-surrealdb` engine conventions:
//! `SCHEMAFULL` definitions applied idempotently on construction, bound
//! parameters for every caller-supplied value, every statement result checked,
//! and a single atomic conditional `UPDATE … RETURN AFTER` for status
//! transitions so a missing or already-equal row simply matches nothing.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use phoenix_storage_surrealdb::engine::SurrealEngine;
use phoenix_storage_surrealdb::engine::value;

use crate::agent_graph_store::AgentGraphStore;
use crate::agent_graph_store::AgentGraphStoreError;
use crate::agent_graph_store::AgentGraphStoreFuture;
use crate::agent_graph_store::AgentGraphStoreResult;
use crate::agent_graph_store::ThreadId;
use crate::agent_graph_store::ThreadSpawnEdgeStatus;

/// The table holding directional thread-spawn edges.
pub const THREAD_SPAWN_EDGE_TABLE: &str = "thread_spawn_edge";

/// Idempotent schema for the edge table, applied on construction.
///
/// These statements follow the shared engine's schema conventions. They cannot
/// be added to `phoenix-storage-surrealdb`'s schema module from this crate, so
/// the store owns them and re-applies them on every construction, which is a
/// no-op on an existing datastore.
const SCHEMA_STATEMENTS: &[&str] = &[
    "DEFINE TABLE IF NOT EXISTS thread_spawn_edge SCHEMAFULL PERMISSIONS NONE;",
    "DEFINE FIELD IF NOT EXISTS parent_thread_id ON TABLE thread_spawn_edge TYPE string;",
    "DEFINE FIELD IF NOT EXISTS child_thread_id ON TABLE thread_spawn_edge TYPE string;",
    "DEFINE FIELD IF NOT EXISTS status ON TABLE thread_spawn_edge TYPE string \
         DEFAULT 'open' ASSERT $value IN ['open', 'closed'];",
    "DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_spawn_edge TYPE datetime;",
    "DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread_spawn_edge TYPE datetime;",
    // A child has at most one incoming edge, and the record id is the child id;
    // the unique index enforces that invariant even for direct table writes.
    "DEFINE INDEX IF NOT EXISTS thread_spawn_edge_child_idx \
         ON TABLE thread_spawn_edge COLUMNS child_thread_id UNIQUE;",
    "DEFINE INDEX IF NOT EXISTS thread_spawn_edge_parent_idx \
         ON TABLE thread_spawn_edge COLUMNS parent_thread_id;",
];

/// One persisted thread-spawn edge.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ThreadSpawnEdgeRecord {
    parent_thread_id: String,
    child_thread_id: String,
    status: String,
    created_at: Datetime,
    updated_at: Datetime,
}

/// The projection read for child listings.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ChildRow {
    child_thread_id: String,
}

/// The projection read for the descendant walk.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct EdgeRow {
    parent_thread_id: String,
    child_thread_id: String,
}

/// SurrealDB-backed implementation of [`AgentGraphStore`].
///
/// Cloneable and cheap to clone: the engine handle is shared.
#[derive(Clone)]
pub struct SurrealAgentGraphStore {
    engine: SurrealEngine,
}

impl SurrealAgentGraphStore {
    /// Wrap an opened engine and make sure the edge table exists.
    ///
    /// The schema statements are idempotent, so calling this repeatedly over
    /// the same datastore is safe and never destroys data.
    pub async fn from_engine(engine: SurrealEngine) -> AgentGraphStoreResult<Self> {
        for statement in SCHEMA_STATEMENTS {
            engine
                .execute(statement)
                .await
                .map_err(|error| {
                    AgentGraphStoreError::Internal {
                        message: format!("cannot prepare the thread_spawn_edge table: {error}"),
                    }
                })?;
        }
        Ok(Self { engine })
    }

    /// The underlying engine, for callers that need direct access.
    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }
}

impl fmt::Debug for SurrealAgentGraphStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SurrealAgentGraphStore")
            .field("namespace", &self.engine.namespace())
            .field("database", &self.engine.database())
            .finish_non_exhaustive()
    }
}

impl AgentGraphStore for SurrealAgentGraphStore {
    fn upsert_thread_spawn_edge(
        &self,
        parent_thread_id: ThreadId,
        child_thread_id: ThreadId,
        status: ThreadSpawnEdgeStatus,
    ) -> AgentGraphStoreFuture<'_, ()> {
        Box::pin(async move {
            let now = Datetime::now();
            let record = ThreadSpawnEdgeRecord {
                parent_thread_id: parent_thread_id.to_string(),
                child_thread_id: child_thread_id.to_string(),
                status: status.as_str().to_string(),
                created_at: now.clone(),
                updated_at: now,
            };
            // The record id is the child id, so this insert-or-replace keeps
            // the "at most one parent per child" invariant by construction.
            let id = RecordId::new(THREAD_SPAWN_EDGE_TABLE, child_thread_id.to_string());
            let _: Option<ThreadSpawnEdgeRecord> = self
                .engine
                .db()
                .upsert(id)
                .content(record)
                .await
                .map_err(|error| AgentGraphStoreError::Internal {
                    message: format!("cannot upsert the thread-spawn edge: {error}"),
                })?;
            Ok(())
        })
    }

    fn set_thread_spawn_edge_status(
        &self,
        child_thread_id: ThreadId,
        status: ThreadSpawnEdgeStatus,
    ) -> AgentGraphStoreFuture<'_, ()> {
        Box::pin(async move {
            // One atomic statement: rows that already carry the status match
            // nothing, and so does a missing child — which the trait defines
            // as a successful no-op. There is no read-then-write window.
            let _changed: Vec<ThreadSpawnEdgeRecord> = self
                .engine
                .query_with(
                    "UPDATE thread_spawn_edge \
                     SET status = $status, updated_at = time::now() \
                     WHERE child_thread_id = $child AND status != $status \
                     RETURN AFTER;",
                    vec![
                        ("child", value(child_thread_id.to_string())),
                        ("status", value(status.as_str().to_string())),
                    ],
                )
                .await
                .map_err(|error| AgentGraphStoreError::Internal {
                    message: format!("cannot update the thread-spawn edge status: {error}"),
                })?;
            Ok(())
        })
    }

    fn list_thread_spawn_children(
        &self,
        parent_thread_id: ThreadId,
        status_filter: Option<ThreadSpawnEdgeStatus>,
    ) -> AgentGraphStoreFuture<'_, Vec<ThreadId>> {
        Box::pin(async move {
            let (statement, params) = match status_filter {
                Some(status) => (
                    "SELECT child_thread_id FROM thread_spawn_edge \
                     WHERE parent_thread_id = $parent AND status = $status \
                     ORDER BY child_thread_id;",
                    vec![
                        ("parent", value(parent_thread_id.to_string())),
                        ("status", value(status.as_str().to_string())),
                    ],
                ),
                None => (
                    "SELECT child_thread_id FROM thread_spawn_edge \
                     WHERE parent_thread_id = $parent \
                     ORDER BY child_thread_id;",
                    vec![("parent", value(parent_thread_id.to_string()))],
                ),
            };
            let rows: Vec<ChildRow> = self
                .engine
                .query_with(statement, params)
                .await
                .map_err(|error| AgentGraphStoreError::Internal {
                    message: format!("cannot list the thread-spawn children: {error}"),
                })?;
            rows.into_iter()
                .map(|row| {
                    ThreadId::from_string(&row.child_thread_id).map_err(|error| {
                        AgentGraphStoreError::Internal {
                            message: format!(
                                "persisted child thread id `{}` is not a valid thread id: {error}",
                                row.child_thread_id
                            ),
                        }
                    })
                })
                .collect()
        })
    }

    fn list_thread_spawn_descendants(
        &self,
        root_thread_id: ThreadId,
        status_filter: Option<ThreadSpawnEdgeStatus>,
    ) -> AgentGraphStoreFuture<'_, Vec<ThreadId>> {
        Box::pin(async move {
            let (statement, params) = match status_filter {
                Some(status) => (
                    "SELECT parent_thread_id, child_thread_id FROM thread_spawn_edge \
                     WHERE status = $status;",
                    vec![("status", value(status.as_str().to_string()))],
                ),
                None => (
                    "SELECT parent_thread_id, child_thread_id FROM thread_spawn_edge;",
                    vec![],
                ),
            };
            let rows: Vec<EdgeRow> = self
                .engine
                .query_with(statement, params)
                .await
                .map_err(|error| AgentGraphStoreError::Internal {
                    message: format!("cannot read the thread-spawn edges: {error}"),
                })?;

            // The traversal is assembled in Rust, the same way the engine's
            // repositories walk their graphs: grouping on a computed
            // projection is not worth the SurrealQL dialect risk, and the
            // level-by-level frontier keeps the depth-then-id ordering exact.
            let mut children: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for row in rows {
                children
                    .entry(row.parent_thread_id)
                    .or_default()
                    .insert(row.child_thread_id);
            }

            let mut visited: BTreeSet<String> = BTreeSet::new();
            let mut frontier = vec![root_thread_id.to_string()];
            let mut descendants = Vec::new();
            while !frontier.is_empty() {
                let mut next: Vec<String> = Vec::new();
                for parent in &frontier {
                    if let Some(direct) = children.get(parent) {
                        for child in direct {
                            if visited.insert(child.clone()) {
                                next.push(child.clone());
                            }
                        }
                    }
                }
                if next.is_empty() {
                    break;
                }
                next.sort();
                for child in next.iter().map(|id| ThreadId::from_string(id)) {
                    descendants.push(child.map_err(|error| AgentGraphStoreError::Internal {
                        message: format!(
                            "persisted thread-spawn edge carries an invalid thread id: {error}"
                        ),
                    })?);
                }
                frontier = next;
            }
            Ok(descendants)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread_id(suffix: u128) -> ThreadId {
        ThreadId::from_string(&format!("00000000-0000-0000-0000-{suffix:012}"))
            .expect("valid thread id")
    }

    async fn store() -> SurrealAgentGraphStore {
        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        SurrealAgentGraphStore::from_engine(engine)
            .await
            .expect("edge table prepares")
    }

    #[tokio::test]
    async fn surreal_store_upserts_and_lists_direct_children_with_status_filters() {
        let store = store().await;
        let parent_thread_id = thread_id(1);
        let first_child_thread_id = thread_id(2);
        let second_child_thread_id = thread_id(3);

        store
            .upsert_thread_spawn_edge(
                parent_thread_id,
                second_child_thread_id,
                ThreadSpawnEdgeStatus::Closed,
            )
            .await
            .expect("closed child edge should insert");
        store
            .upsert_thread_spawn_edge(
                parent_thread_id,
                first_child_thread_id,
                ThreadSpawnEdgeStatus::Open,
            )
            .await
            .expect("open child edge should insert");

        let all_children = store
            .list_thread_spawn_children(parent_thread_id, None)
            .await
            .expect("all children should load");
        assert_eq!(
            all_children,
            vec![first_child_thread_id, second_child_thread_id]
        );

        let open_children = store
            .list_thread_spawn_children(parent_thread_id, Some(ThreadSpawnEdgeStatus::Open))
            .await
            .expect("open children should load");
        assert_eq!(open_children, vec![first_child_thread_id]);

        let closed_children = store
            .list_thread_spawn_children(parent_thread_id, Some(ThreadSpawnEdgeStatus::Closed))
            .await
            .expect("closed children should load");
        assert_eq!(closed_children, vec![second_child_thread_id]);
    }

    #[tokio::test]
    async fn surreal_store_updates_edge_status_and_treats_missing_children_as_noops() {
        let store = store().await;
        let parent_thread_id = thread_id(10);
        let child_thread_id = thread_id(11);

        store
            .upsert_thread_spawn_edge(
                parent_thread_id,
                child_thread_id,
                ThreadSpawnEdgeStatus::Open,
            )
            .await
            .expect("child edge should insert");
        store
            .upsert_thread_spawn_edge(
                parent_thread_id,
                child_thread_id,
                ThreadSpawnEdgeStatus::Open,
            )
            .await
            .expect("re-inserting the same child stays a single edge");
        store
            .set_thread_spawn_edge_status(child_thread_id, ThreadSpawnEdgeStatus::Closed)
            .await
            .expect("child edge should close");
        store
            .set_thread_spawn_edge_status(thread_id(99), ThreadSpawnEdgeStatus::Closed)
            .await
            .expect("missing children are a no-op");

        let open_children = store
            .list_thread_spawn_children(parent_thread_id, Some(ThreadSpawnEdgeStatus::Open))
            .await
            .expect("open children should load");
        assert_eq!(open_children, Vec::<ThreadId>::new());

        let closed_children = store
            .list_thread_spawn_children(parent_thread_id, Some(ThreadSpawnEdgeStatus::Closed))
            .await
            .expect("closed children should load");
        assert_eq!(closed_children, vec![child_thread_id]);
    }

    #[tokio::test]
    async fn surreal_store_lists_descendants_breadth_first_with_status_filters() {
        let store = store().await;
        let root_thread_id = thread_id(20);
        let later_child_thread_id = thread_id(22);
        let earlier_child_thread_id = thread_id(21);
        let closed_grandchild_thread_id = thread_id(23);
        let open_grandchild_thread_id = thread_id(24);
        let closed_child_thread_id = thread_id(25);
        let closed_great_grandchild_thread_id = thread_id(26);

        for (parent_thread_id, child_thread_id, status) in [
            (
                root_thread_id,
                later_child_thread_id,
                ThreadSpawnEdgeStatus::Open,
            ),
            (
                root_thread_id,
                earlier_child_thread_id,
                ThreadSpawnEdgeStatus::Open,
            ),
            (
                earlier_child_thread_id,
                open_grandchild_thread_id,
                ThreadSpawnEdgeStatus::Open,
            ),
            (
                later_child_thread_id,
                closed_grandchild_thread_id,
                ThreadSpawnEdgeStatus::Closed,
            ),
            (
                root_thread_id,
                closed_child_thread_id,
                ThreadSpawnEdgeStatus::Closed,
            ),
            (
                closed_child_thread_id,
                closed_great_grandchild_thread_id,
                ThreadSpawnEdgeStatus::Closed,
            ),
        ] {
            store
                .upsert_thread_spawn_edge(parent_thread_id, child_thread_id, status)
                .await
                .expect("edge should insert");
        }

        let all_descendants = store
            .list_thread_spawn_descendants(root_thread_id, None)
            .await
            .expect("all descendants should load");
        assert_eq!(
            all_descendants,
            vec![
                earlier_child_thread_id,
                later_child_thread_id,
                closed_child_thread_id,
                closed_grandchild_thread_id,
                open_grandchild_thread_id,
                closed_great_grandchild_thread_id,
            ]
        );

        let open_descendants = store
            .list_thread_spawn_descendants(root_thread_id, Some(ThreadSpawnEdgeStatus::Open))
            .await
            .expect("open descendants should load");
        assert_eq!(
            open_descendants,
            vec![
                earlier_child_thread_id,
                later_child_thread_id,
                open_grandchild_thread_id,
            ]
        );

        let closed_descendants = store
            .list_thread_spawn_descendants(root_thread_id, Some(ThreadSpawnEdgeStatus::Closed))
            .await
            .expect("closed descendants should load");
        assert_eq!(
            closed_descendants,
            vec![closed_child_thread_id, closed_great_grandchild_thread_id]
        );
    }
}
