use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_session_format::SessionRecord;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use tokio::sync::broadcast;

pub const PROJECTION_SERVICE: &str = "session.projections";

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectedEvent {
    pub seq: u64,
    pub record: SessionRecord,
}

pub trait Projection: Send + Sync {
    fn name(&self) -> &'static str;
    fn initial(&self) -> Value;
    fn apply(&self, state: &mut Value, event: &ProjectedEvent);
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectionSnapshot {
    pub name: String,
    pub seq: u64,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionChange {
    pub seq: u64,
    pub projections: Vec<String>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProjectionError {
    #[error("projection {0} is already registered")]
    Duplicate(String),
    #[error("projection expected sequence {expected}, received {actual}")]
    OutOfOrder {
        expected: u64,
        actual: u64,
    },
    #[error("projection {0} is not registered")]
    Unknown(String),
}

struct Unit {
    projection: Arc<dyn Projection>,
    state: Value,
    seq: u64,
}

pub struct ProjectionRegistry {
    units: Mutex<BTreeMap<String, Unit>>,
    last_seq: AtomicU64,
    changes: broadcast::Sender<ProjectionChange>,
}

impl std::fmt::Debug for ProjectionRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProjectionRegistry")
            .field("last_seq", &self.last_seq.load(Ordering::Relaxed))
            .finish()
    }
}

impl ProjectionRegistry {
    pub fn new(capacity: usize) -> Self {
        let (changes, _receiver) = broadcast::channel(capacity.max(1));
        Self {
            units: Mutex::new(BTreeMap::new()),
            last_seq: AtomicU64::new(0),
            changes,
        }
    }

    pub fn register(&self, projection: Arc<dyn Projection>) -> Result<(), ProjectionError> {
        let name = projection.name().to_string();
        let mut units = self.units.lock().unwrap_or_else(|error| error.into_inner());
        if units.contains_key(&name) {
            return Err(ProjectionError::Duplicate(name));
        }
        let seq = self.last_seq.load(Ordering::Relaxed);
        units.insert(
            name,
            Unit {
                state: projection.initial(),
                projection,
                seq,
            },
        );
        Ok(())
    }

    pub fn last_seq(&self) -> u64 {
        self.last_seq.load(Ordering::Relaxed)
    }

    pub fn apply(&self, record: &SessionRecord) -> Result<ProjectionChange, ProjectionError> {
        let next = self.last_seq.load(Ordering::Relaxed) + 1;
        self.apply_at(next, record)
    }

    pub fn apply_at(
        &self,
        seq: u64,
        record: &SessionRecord,
    ) -> Result<ProjectionChange, ProjectionError> {
        let expected = self.last_seq.load(Ordering::Relaxed) + 1;
        if seq != expected {
            return Err(ProjectionError::OutOfOrder {
                expected,
                actual: seq,
            });
        }
        let event = ProjectedEvent {
            seq,
            record: record.clone(),
        };
        let mut advanced = Vec::new();
        {
            let mut units = self.units.lock().unwrap_or_else(|error| error.into_inner());
            for (name, unit) in units.iter_mut() {
                unit.projection.apply(&mut unit.state, &event);
                unit.seq = seq;
                advanced.push(name.clone());
            }
        }
        self.last_seq.store(seq, Ordering::Relaxed);
        let change = ProjectionChange {
            seq,
            projections: advanced,
        };
        let _ = self.changes.send(change.clone());
        Ok(change)
    }

    pub fn snapshot(&self, name: &str) -> Result<ProjectionSnapshot, ProjectionError> {
        let units = self.units.lock().unwrap_or_else(|error| error.into_inner());
        let unit = units
            .get(name)
            .ok_or_else(|| ProjectionError::Unknown(name.to_string()))?;
        Ok(ProjectionSnapshot {
            name: name.to_string(),
            seq: unit.seq,
            value: unit.state.clone(),
        })
    }

    pub fn snapshots(&self) -> Vec<ProjectionSnapshot> {
        let units = self.units.lock().unwrap_or_else(|error| error.into_inner());
        units
            .iter()
            .map(|(name, unit)| ProjectionSnapshot {
                name: name.clone(),
                seq: unit.seq,
                value: unit.state.clone(),
            })
            .collect()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ProjectionChange> {
        self.changes.subscribe()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TodoProjection;

impl Projection for TodoProjection {
    fn name(&self) -> &'static str {
        "todo"
    }

    fn initial(&self) -> Value {
        json!({"todos": [], "counts": {"pending": 0, "in_progress": 0, "completed": 0}})
    }

    fn apply(&self, state: &mut Value, event: &ProjectedEvent) {
        let SessionRecord::TodoWrite { todos } = &event.record else {
            return;
        };
        let mut pending = 0u64;
        let mut in_progress = 0u64;
        let mut completed = 0u64;
        for todo in todos {
            match todo.status.as_str() {
                "pending" => pending += 1,
                "in_progress" => in_progress += 1,
                "completed" => completed += 1,
                _ => {}
            }
        }
        *state = json!({
            "todos": todos,
            "counts": {
                "pending": pending,
                "in_progress": in_progress,
                "completed": completed
            }
        });
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TurnOutlineProjection;

impl Projection for TurnOutlineProjection {
    fn name(&self) -> &'static str {
        "turns"
    }

    fn initial(&self) -> Value {
        json!({"turns": []})
    }

    fn apply(&self, state: &mut Value, event: &ProjectedEvent) {
        match &event.record {
            SessionRecord::TurnStart { turn } => {
                push(state, json!({"turn": turn, "status": "open", "tools": 0}));
            }
            SessionRecord::ToolCall { tool, .. } => {
                if let Some(last) = last_entry(state) {
                    let count = last.get("tools").and_then(Value::as_u64).unwrap_or(0) + 1;
                    last["tools"] = Value::from(count);
                    last["last_tool"] = Value::from(tool.clone());
                }
            }
            SessionRecord::TurnEnd { turn, reason } => {
                if let Some(last) = last_entry(state) {
                    if last.get("turn").and_then(Value::as_u64) == Some(*turn) {
                        last["status"] = Value::from(format!("{reason:?}").to_lowercase());
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ToolLedgerProjection;

impl Projection for ToolLedgerProjection {
    fn name(&self) -> &'static str {
        "tool_ledger"
    }

    fn initial(&self) -> Value {
        json!({"calls": 0, "errors": 0})
    }

    fn apply(&self, state: &mut Value, event: &ProjectedEvent) {
        match &event.record {
            SessionRecord::ToolCall { .. } => {
                let calls = state.get("calls").and_then(Value::as_u64).unwrap_or(0) + 1;
                state["calls"] = Value::from(calls);
            }
            SessionRecord::ToolResult { is_error, .. } if *is_error => {
                let errors = state.get("errors").and_then(Value::as_u64).unwrap_or(0) + 1;
                state["errors"] = Value::from(errors);
            }
            _ => {}
        }
    }
}

fn push(state: &mut Value, entry: Value) {
    if let Some(turns) = state.get_mut("turns").and_then(Value::as_array_mut) {
        turns.push(entry);
    }
}

fn last_entry(state: &mut Value) -> Option<&mut Value> {
    state
        .get_mut("turns")
        .and_then(Value::as_array_mut)
        .and_then(|turns| turns.last_mut())
}

pub struct ProjectionPlugin {
    manifest: PluginManifest,
    registry: Arc<ProjectionRegistry>,
}

impl ProjectionPlugin {
    pub const ID: &'static str = "phoenix.session.projection";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("memory", "session_projection"));
        manifest.capabilities.extend([
            "session.projection.consistent_cut".to_string(),
            "session.projection.change_feed".to_string(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        let registry = Arc::new(ProjectionRegistry::new(64));
        let _ = registry.register(Arc::new(TodoProjection));
        let _ = registry.register(Arc::new(TurnOutlineProjection));
        let _ = registry.register(Arc::new(ToolLedgerProjection));
        Self { manifest, registry }
    }

    pub fn registry(&self) -> Arc<ProjectionRegistry> {
        self.registry.clone()
    }
}

impl Default for ProjectionPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for ProjectionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(PROJECTION_SERVICE, self.registry.clone())
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_session_format::{TodoRecord, TurnEndReason};

    fn registry() -> ProjectionRegistry {
        let registry = ProjectionRegistry::new(8);
        registry.register(Arc::new(TodoProjection)).unwrap();
        registry.register(Arc::new(TurnOutlineProjection)).unwrap();
        registry.register(Arc::new(ToolLedgerProjection)).unwrap();
        registry
    }

    #[test]
    fn every_unit_advances_to_the_same_cut() {
        let registry = registry();
        registry
            .apply(&SessionRecord::TurnStart { turn: 1 })
            .unwrap();
        registry
            .apply(&SessionRecord::TodoWrite {
                todos: vec![
                    TodoRecord {
                        content: "a".into(),
                        status: "pending".into(),
                    },
                    TodoRecord {
                        content: "b".into(),
                        status: "completed".into(),
                    },
                ],
            })
            .unwrap();
        let snapshots = registry.snapshots();
        assert_eq!(snapshots.len(), 3);
        assert!(snapshots.iter().all(|snapshot| snapshot.seq == 2));
        let todo = registry.snapshot("todo").unwrap();
        assert_eq!(todo.value["counts"]["pending"], 1);
        assert_eq!(todo.value["counts"]["completed"], 1);
    }

    #[test]
    fn out_of_order_records_are_refused() {
        let registry = registry();
        let error = registry
            .apply_at(5, &SessionRecord::TurnStart { turn: 1 })
            .unwrap_err();
        assert_eq!(
            error,
            ProjectionError::OutOfOrder {
                expected: 1,
                actual: 5
            }
        );
        assert_eq!(registry.last_seq(), 0);
    }

    #[test]
    fn duplicate_names_are_refused() {
        let registry = registry();
        assert_eq!(
            registry.register(Arc::new(TodoProjection)).unwrap_err(),
            ProjectionError::Duplicate("todo".into())
        );
    }

    #[test]
    fn unknown_names_are_reported() {
        let registry = registry();
        assert_eq!(
            registry.snapshot("nope").unwrap_err(),
            ProjectionError::Unknown("nope".into())
        );
    }

    #[test]
    fn the_turn_outline_tracks_tools_and_the_end_reason() {
        let registry = registry();
        registry
            .apply(&SessionRecord::TurnStart { turn: 1 })
            .unwrap();
        registry
            .apply(&SessionRecord::ToolCall {
                call_id: "c1".into(),
                tool: "read".into(),
                arguments: json!({}),
            })
            .unwrap();
        registry
            .apply(&SessionRecord::TurnEnd {
                turn: 1,
                reason: TurnEndReason::Completed,
            })
            .unwrap();
        let outline = registry.snapshot("turns").unwrap();
        assert_eq!(outline.value["turns"][0]["tools"], 1);
        assert_eq!(outline.value["turns"][0]["status"], "completed");
        assert_eq!(registry.snapshot("tool_ledger").unwrap().value["calls"], 1);
    }

    #[tokio::test]
    async fn the_change_feed_reports_each_advance() {
        let registry = registry();
        let mut receiver = registry.subscribe();
        registry
            .apply(&SessionRecord::TurnStart { turn: 1 })
            .unwrap();
        let change = receiver.recv().await.unwrap();
        assert_eq!(change.seq, 1);
        assert_eq!(change.projections.len(), 3);
    }

    #[tokio::test]
    async fn the_plugin_registers_the_registry() {
        let plugin = ProjectionPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        let context = PluginContext::for_test(ProjectionPlugin::ID, grants);
        plugin.activate(context).await.unwrap();
    }
}
