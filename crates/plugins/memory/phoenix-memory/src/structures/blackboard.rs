use serde::{Deserialize, Serialize};

use crate::lifecycle_jobs::{storage_error, BlackboardRow, JobResult, Substrate};

pub const TOMBSTONE_FLAG: &str = "__tombstone";

pub const CLEARED_BY: &str = "cleared_by";

pub const CLEARED_AT: &str = "cleared_at";

pub fn is_tombstone(payload: &serde_json::Value) -> bool {
    payload
        .get(TOMBSTONE_FLAG)
        .and_then(|flag| flag.as_bool())
        .unwrap_or(false)
}

#[derive(Clone)]
pub struct Blackboard {
    substrate: Substrate,
}

impl Blackboard {
    pub fn new(substrate: Substrate) -> Self {
        Blackboard { substrate }
    }

    pub const SUBSCRIBE_NOTE: &'static str = "LIVE SELECT push lives in the superagent realtime layer; the blackboard is the store+read surface over the same section tables. Subscribe there, post and read here.";

    pub fn subscribe_note() -> &'static str {
        Self::SUBSCRIBE_NOTE
    }

    pub async fn post(
        &self,
        owner: &str,
        workspace: &str,
        section: &str,
        key: &str,
        payload: serde_json::Value,
        by: &str,
    ) -> JobResult<String> {
        if section.trim().is_empty() {
            return Err(storage_error("blackboard: the section must not be empty"));
        }
        if key.trim().is_empty() {
            return Err(storage_error("blackboard: the key must not be empty"));
        }
        self.substrate
            .blackboard_post(owner, workspace, section, key, payload, by)
            .await
            .map_err(|error| storage_error(format!("blackboard: post: {error}")))
    }

    pub async fn read(
        &self,
        owner: &str,
        workspace: &str,
        section: &str,
    ) -> JobResult<Vec<BlackboardRow>> {
        let rows = self
            .substrate
            .blackboard_read(owner, workspace, section)
            .await
            .map_err(|error| storage_error(format!("blackboard: read: {error}")))?;
        Ok(latest_live_per_key(rows))
    }

    pub async fn read_with_history(
        &self,
        owner: &str,
        workspace: &str,
        section: &str,
    ) -> JobResult<Vec<BlackboardRow>> {
        self.substrate
            .blackboard_read(owner, workspace, section)
            .await
            .map_err(|error| storage_error(format!("blackboard: read history: {error}")))
    }

    pub async fn clear_section(
        &self,
        owner: &str,
        workspace: &str,
        section: &str,
        by: &str,
    ) -> JobResult<usize> {
        let rows = self
            .substrate
            .blackboard_read(owner, workspace, section)
            .await
            .map_err(|error| storage_error(format!("blackboard: clearing: {error}")))?;
        let mut cleared_keys: Vec<String> = Vec::new();
        for row in &rows {
            if is_tombstone(&row.payload) || cleared_keys.contains(&row.key) {
                continue;
            }
            let cleared_at = crate::lifecycle_jobs::now_rfc3339();
            let mut payload = serde_json::Map::new();
            payload.insert(TOMBSTONE_FLAG.to_string(), serde_json::Value::Bool(true));
            payload.insert(
                CLEARED_BY.to_string(),
                serde_json::Value::String(by.to_string()),
            );
            payload.insert(
                CLEARED_AT.to_string(),
                serde_json::Value::String(cleared_at),
            );
            self.substrate
                .blackboard_post(
                    owner,
                    workspace,
                    section,
                    &row.key,
                    serde_json::Value::Object(payload),
                    by,
                )
                .await
                .map_err(|error| storage_error(format!("blackboard: tombstone: {error}")))?;
            cleared_keys.push(row.key.clone());
        }
        Ok(cleared_keys.len())
    }
}

fn latest_live_per_key(rows: Vec<BlackboardRow>) -> Vec<BlackboardRow> {
    let mut order: Vec<String> = Vec::new();
    let mut latest: std::collections::HashMap<String, BlackboardRow> =
        std::collections::HashMap::new();
    for row in rows {
        if is_tombstone(&row.payload) {
            latest.remove(&row.key);
            order.retain(|key| key != &row.key);
            continue;
        }
        if !latest.contains_key(&row.key) {
            order.push(row.key.clone());
        }
        latest.insert(row.key.clone(), row);
    }
    order
        .into_iter()
        .filter_map(|key| latest.remove(&key))
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SectionSnapshot {
    #[serde(default)]
    pub section: String,
    #[serde(default)]
    pub entries: Vec<BlackboardRow>,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::mock::MockSubstrate;
    use serde_json::json;

    fn setup() -> (Substrate, Arc<MockSubstrate>) {
        let mock = Arc::new(MockSubstrate::new());
        let substrate: Substrate = mock.clone();
        (substrate, mock)
    }

    #[tokio::test]
    async fn post_and_read_round_trip_keeps_the_newest_per_key() {
        let (substrate, _mock) = setup();
        let board = Blackboard::new(substrate);

        board
            .post(
                "owner-a",
                "ws",
                "findings",
                "db-choice",
                json!({"pick": "postgres"}),
                "agent-a",
            )
            .await
            .unwrap();
        board
            .post(
                "owner-a",
                "ws",
                "findings",
                "db-choice",
                json!({"pick": "surrealdb"}),
                "agent-b",
            )
            .await
            .unwrap();
        board
            .post(
                "owner-a",
                "ws",
                "findings",
                "cache",
                json!({"pick": "none"}),
                "agent-a",
            )
            .await
            .unwrap();

        let rows = board.read("owner-a", "ws", "findings").await.unwrap();
        assert_eq!(rows.len(), 2, "one entry per key");
        assert_eq!(rows[0].key, "db-choice");
        assert_eq!(rows[0].payload["pick"], "surrealdb", "newest wins");
        assert_eq!(rows[0].by, "agent-b");
        assert_eq!(rows[1].key, "cache");

        let history = board
            .read_with_history("owner-a", "ws", "findings")
            .await
            .unwrap();
        assert_eq!(history.len(), 3);
    }

    #[tokio::test]
    async fn clear_section_tombstones_without_deleting() {
        let (substrate, mock) = setup();
        let board = Blackboard::new(substrate);

        board
            .post(
                "owner-a",
                "ws",
                "plans",
                "step-1",
                json!({"do": "ingest"}),
                "agent-a",
            )
            .await
            .unwrap();
        board
            .post(
                "owner-a",
                "ws",
                "plans",
                "step-2",
                json!({"do": "link"}),
                "agent-a",
            )
            .await
            .unwrap();

        let cleared = board
            .clear_section("owner-a", "ws", "plans", "coordinator")
            .await
            .unwrap();
        assert_eq!(cleared, 2);

        let rows = board.read("owner-a", "ws", "plans").await.unwrap();
        assert!(rows.is_empty());

        let history = board
            .read_with_history("owner-a", "ws", "plans")
            .await
            .unwrap();
        assert_eq!(history.len(), 4);
        let tombstones: Vec<&BlackboardRow> = history
            .iter()
            .filter(|row| is_tombstone(&row.payload))
            .collect();
        assert_eq!(tombstones.len(), 2);
        assert!(tombstones
            .iter()
            .all(|row| row.payload[CLEARED_BY] == "coordinator"));
        assert!(tombstones
            .iter()
            .all(|row| row.payload[TOMBSTONE_FLAG] == true));

        let state = mock.lock();
        assert!(state.calls.iter().all(|call| !call.starts_with("forget:")));
        assert_eq!(
            state
                .calls
                .iter()
                .filter(|call| call.starts_with("bb_post:"))
                .count(),
            4
        );
    }

    #[tokio::test]
    async fn tombstones_hide_only_their_own_key() {
        let (substrate, _mock) = setup();
        let board = Blackboard::new(substrate);

        board
            .post("owner-a", "ws", "claims", "a", json!(1), "agent-a")
            .await
            .unwrap();
        board
            .post("owner-a", "ws", "claims", "b", json!(2), "agent-a")
            .await
            .unwrap();
        board
            .post(
                "owner-a",
                "ws",
                "claims",
                "a",
                json!({ (TOMBSTONE_FLAG): true, (CLEARED_BY): "agent-b" }),
                "agent-b",
            )
            .await
            .unwrap();

        let rows = board.read("owner-a", "ws", "claims").await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, "b");
    }

    #[tokio::test]
    async fn empty_sections_and_blank_keys_are_handled() {
        let (substrate, _mock) = setup();
        let board = Blackboard::new(substrate);

        let rows = board.read("owner-a", "ws", "ghost-section").await.unwrap();
        assert!(rows.is_empty());
        let cleared = board
            .clear_section("owner-a", "ws", "ghost-section", "x")
            .await
            .unwrap();
        assert_eq!(cleared, 0);

        let error = board
            .post("owner-a", "ws", "findings", "  ", json!(1), "agent-a")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("key"));

        assert_eq!(Blackboard::subscribe_note(), Blackboard::SUBSCRIBE_NOTE);
    }

    #[test]
    fn the_snapshot_projection_serializes() {
        let snapshot = SectionSnapshot {
            section: "findings".to_string(),
            entries: vec![BlackboardRow {
                key: "k".to_string(),
                payload: json!({"v": 1}),
                by: "agent-a".to_string(),
                at: None,
            }],
        };
        let text = serde_json::to_string(&snapshot).unwrap();
        assert!(text.contains("findings"));
        let back: SectionSnapshot = serde_json::from_str(&text).unwrap();
        assert_eq!(back, snapshot);
    }
}
