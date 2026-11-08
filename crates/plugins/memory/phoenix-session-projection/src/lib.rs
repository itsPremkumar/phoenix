//! Session projections.
//!
//! A projection is a pure fold over committed session records: it owns one JSON
//! value, starts from an initial value, and applies each record in order. Every
//! unit advances to the same sequence number, so a snapshot is a consistent cut
//! rather than a per-view guess.
//!
//! Out-of-order input is refused. A consumer that fell behind must re-read, not
//! silently receive a shorter answer.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_session_format::SessionRecord;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use tokio::sync::broadcast;

/// The service name.
pub const PROJECTION_SERVICE: &str = "session.projections";

/// One record presented to a projection.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectedEvent {
    /// Committed sequence number.
    pub seq: u64,
    /// The durable record.
    pub record: SessionRecord,
}

/// A pure fold unit.
pub trait Projection: Send + Sync {
    /// Stable projection name. Names are unique per registry.
    fn name(&self) -> &'static str;
    /// The value before any record is applied.
    fn initial(&self) -> Value;
    /// Fold one record into the state.
    fn apply(&self, state: &mut Value, event: &ProjectedEvent);
}

/// One projection at one consistent sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectionSnapshot {
    /// Projection name.
    pub name: String,
    /// Sequence the value reflects.
    pub seq: u64,
    /// Folded value.
    pub value: Value,
}

/// What changed after one applied record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionChange {
    /// The sequence that was applied.
    pub seq: u64,
    /// Projections that advanced.
    pub projections: Vec<String>,
}

/// Why a projection operation failed.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProjectionError {
    /// Two units claimed one name.
    #[error("projection {0} is already registered")]
    Duplicate(String),
    /// A record arrived out of order.
    #[error("projection expected sequence {expected}, received {actual}")]
    OutOfOrder {
        /// Next sequence the registry can accept.
        expected: u64,
        /// Sequence supplied.
        actual: u64,
    },
    /// No unit owns that name.
    #[error("projection {0} is not registered")]
    Unknown(String),
}

struct Unit {
    projection: Arc<dyn Projection>,
    state: Value,
    seq: u64,
}

/// The registry and fold engine.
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
    /// Build a registry with a change-feed capacity.
    pub fn new(capacity: usize) -> Self {
        let (changes, _receiver) = broadcast::channel(capacity.max(1));
        Self {
            units: Mutex::new(BTreeMap::new()),
            last_seq: AtomicU64::new(0),
            changes,
        }
    }

    /// Register one unit. Duplicate names are refused.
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

    /// The last sequence the registry accepted.
    pub fn last_seq(&self) -> u64 {
        self.last_seq.load(Ordering::Relaxed)
    }

    /// Apply the next record, assigning the next sequence.
    pub fn apply(&self, record: &SessionRecord) -> Result<ProjectionChange, ProjectionError> {
        let next = self.last_seq.load(Ordering::Relaxed) + 1;
        self.apply_at(next, record)
    }

    /// Apply a record at an explicit sequence. Must be exactly the next one.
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
        // A missing receiver means no UI is attached; that is not an error.
        let _ = self.changes.send(change.clone());
        Ok(change)
    }

    /// One projection at its current cut.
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

    /// Every projection at the same cut.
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

    /// Subscribe to the change feed.
    pub fn subscribe(&self) -> broadcast::Receiver<ProjectionChange> {
        self.changes.subscribe()
    }
}

/// Folds the latest todo snapshot and its counts.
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

/// Folds turn boundaries into an outline.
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

/// Folds tool calls and results into one ledger.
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

/// The plugin (phoenix.session.projection).
pub struct ProjectionPlugin {
    manifest: PluginManifest,
    registry: Arc<ProjectionRegistry>,
}

impl ProjectionPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.session.projection";

    /// Build the plugin with its built-in units registered.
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

    /// The shared registry.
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
