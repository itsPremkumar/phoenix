//! In-memory agent graph store.
//!
//! The original crate had no in-memory variant, so this is an addition rather
//! than a port: it exists so the backend-agnostic trait has a second, trivial
//! implementation for tests and for sessions that intentionally skip durable
//! persistence. Its ordering matches the durable backends' contract — children
//! ascending by thread id, descendants breadth-first by depth and then by
//! thread id — so tests written against one hold for the other.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Mutex;

use crate::agent_graph_store::AgentGraphStore;
use crate::agent_graph_store::AgentGraphStoreFuture;
use crate::agent_graph_store::AgentGraphStoreResult;
use crate::agent_graph_store::ThreadId;
use crate::agent_graph_store::ThreadSpawnEdgeStatus;

/// One persisted edge: the parent, and the edge's lifecycle status.
type Edge = (ThreadId, ThreadSpawnEdgeStatus);

/// Memory-backed implementation of [`AgentGraphStore`].
///
/// Edges are keyed by child thread id, so a child has at most one parent and
/// re-inserting a child replaces its parent and status.
#[derive(Debug, Default)]
pub struct InMemoryAgentGraphStore {
    edges: Mutex<BTreeMap<ThreadId, Edge>>,
}

impl InMemoryAgentGraphStore {
    /// Create an empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl AgentGraphStore for InMemoryAgentGraphStore {
    fn upsert_thread_spawn_edge(
        &self,
        parent_thread_id: ThreadId,
        child_thread_id: ThreadId,
        status: ThreadSpawnEdgeStatus,
    ) -> AgentGraphStoreFuture<'_, ()> {
        Box::pin(async move {
            self.edges
                .lock()
                .expect("agent graph edges lock")
                .insert(child_thread_id, (parent_thread_id, status));
            Ok(())
        })
    }

    fn set_thread_spawn_edge_status(
        &self,
        child_thread_id: ThreadId,
        status: ThreadSpawnEdgeStatus,
    ) -> AgentGraphStoreFuture<'_, ()> {
        Box::pin(async move {
            if let Some(edge) = self
                .edges
                .lock()
                .expect("agent graph edges lock")
                .get_mut(&child_thread_id)
            {
                edge.1 = status;
            }
            Ok(())
        })
    }

    fn list_thread_spawn_children(
        &self,
        parent_thread_id: ThreadId,
        status_filter: Option<ThreadSpawnEdgeStatus>,
    ) -> AgentGraphStoreFuture<'_, Vec<ThreadId>> {
        Box::pin(async move {
            let edges = self.edges.lock().expect("agent graph edges lock");
            // BTreeMap iteration is ascending by child id, matching the
            // durable backends' stable ordering.
            Ok(edges
                .iter()
                .filter(|(_, (parent, status))| {
                    *parent == parent_thread_id
                        && status_filter.is_none_or(|wanted| *status == wanted)
                })
                .map(|(child, _)| *child)
                .collect())
        })
    }

    fn list_thread_spawn_descendants(
        &self,
        root_thread_id: ThreadId,
        status_filter: Option<ThreadSpawnEdgeStatus>,
    ) -> AgentGraphStoreFuture<'_, Vec<ThreadId>> {
        Box::pin(async move {
            let edges = self.edges.lock().expect("agent graph edges lock");
            let mut children: BTreeMap<ThreadId, BTreeSet<ThreadId>> = BTreeMap::new();
            for (child, (parent, status)) in edges.iter() {
                if status_filter.is_none_or(|wanted| *status == wanted) {
                    children.entry(*parent).or_default().insert(*child);
                }
            }
            drop(edges);

            // Breadth-first: every descendant at depth N precedes every
            // descendant at depth N + 1, and each level is ascending by id.
            let mut visited: BTreeSet<ThreadId> = BTreeSet::new();
            let mut frontier = vec![root_thread_id];
            let mut descendants = Vec::new();
            while !frontier.is_empty() {
                let mut next: Vec<ThreadId> = Vec::new();
                for parent in &frontier {
                    if let Some(direct) = children.get(parent) {
                        for child in direct {
                            if visited.insert(*child) {
                                next.push(*child);
                            }
                        }
                    }
                }
                if next.is_empty() {
                    break;
                }
                next.sort_unstable();
                descendants.extend_from_slice(&next);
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

    #[tokio::test]
    async fn in_memory_store_upserts_and_lists_direct_children_with_status_filters() {
        let store = InMemoryAgentGraphStore::new();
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
    async fn in_memory_store_updates_edge_status_and_treats_missing_children_as_noops() {
        let store = InMemoryAgentGraphStore::new();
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
    async fn in_memory_store_lists_descendants_breadth_first_with_status_filters() {
        let store = InMemoryAgentGraphStore::new();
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
