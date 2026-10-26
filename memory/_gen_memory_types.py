#!/usr/bin/env python3
"""Generate the 30 memory-type plugin folders under memory_types/.

Each folder gets the identical 5-file shape used across the framework:
  mod.rs  model.rs  store.rs  plugin.rs  tests.rs
so navigation is uniform and adding a 31st type is copy-and-fill.

Run:  python3 _gen_memory_types.py
"""
import os

BASE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "memory_types")
os.makedirs(BASE, exist_ok=True)

# (folder, Name, MemoryKind variant, CognitiveTier variant, Title, description)
TYPES = [
    ("working",        "Working",        "Working",        "Working",     "Working memory",        "Current prompt, scratchpad, active tool state for the turn."),
    ("short_term",     "ShortTerm",      "ShortTerm",      "Working",     "Short-term memory",     "Recent conversation, current-session decisions, transient prefs."),
    ("long_term",      "LongTerm",       "LongTerm",       "Semantic",    "Long-term memory",      "Persistent facts, knowledge, and user instructions."),
    ("episodic",       "Episodic",       "Episodic",       "Episodic",    "Episodic memory",       "What happened when: events, sequences, outcomes, lessons."),
    ("semantic",       "Semantic",       "Semantic",       "Semantic",    "Semantic memory",       "General facts, concepts, definitions, world knowledge."),
    ("procedural",     "Procedural",     "Procedural",     "Procedural",  "Procedural memory",     "How-to: skills, workflows, tool-use strategies."),
    ("prospective",    "Prospective",    "Prospective",    "Prospective", "Prospective memory",    "Future intentions, reminders, scheduled follow-ups."),
    ("reflective",     "Reflective",     "Reflective",     "Episodic",    "Reflective memory",     "Lessons learned, mistakes, strategy changes."),
    ("affective",      "Affective",      "Affective",      "Semantic",    "Affective memory",      "Sentiment, tone, rapport with the user."),
    ("declarative",    "Declarative",    "Declarative",    "Semantic",    "Declarative memory",    "Explicitly stated knowledge (told, not inferred)."),
    ("conversational", "Conversational", "Conversational", "Episodic",    "Conversational memory", "Dialogue turns and chat history."),
    ("summary",        "Summary",        "Summary",        "Semantic",    "Summary memory",        "Compressed / abstracted context and digests."),
    ("preference",     "Preference",     "Preference",     "Semantic",    "Preference memory",     "User likes/dislikes, style, consent settings."),
    ("persona",        "Persona",        "Persona",        "Semantic",    "Persona / self memory", "Agent identity, role, operating rules (blocks)."),
    ("goal",           "Goal",           "Goal",           "Prospective", "Goal memory",           "Objectives, commitments, plans."),
    ("task_plan",      "TaskPlan",       "TaskPlan",       "Prospective", "Task / plan memory",    "Steps, dependencies, status, unfinished work."),
    ("belief",         "Belief",         "Belief",         "Semantic",    "Belief memory",         "Current (uncertain) view of world / agent state."),
    ("experience",     "Experience",     "Experience",     "Episodic",    "Experience memory",     "What worked/failed, evidence, replays."),
    ("project",        "Project",        "Project",        "Semantic",    "Project memory",        "Architecture, decisions, bugs, build/test history."),
    ("social",         "Social",         "Social",         "Semantic",    "Social memory",         "Agent roles, handoffs, team decisions, comms."),
    ("negative",       "Negative",       "Negative",       "Semantic",    "Negative memory",       "Failed approaches, unsafe commands, do-NOT-reuse."),
    ("spatial",        "Spatial",        "Spatial",        "Semantic",    "Spatial memory",        "File / directory / repo topology."),
    ("temporal",       "Temporal",       "Temporal",       "Semantic",    "Temporal memory",       "Timelines, deadlines, ordering, expiry."),
    ("confidence",     "Confidence",     "Confidence",     "Semantic",    "Confidence memory",     "Source reliability, conflicts, calibration."),
    ("parametric",     "Parametric",     "Parametric",     "Semantic",    "Parametric memory",     "Model IDs, adapter versions, tool config."),
    ("event",          "Event",          "Event",          "Episodic",    "Event memory",          "Discrete occurrences / log-style records."),
    ("note",           "Note",           "Note",           "Working",     "Note / scratch memory", "Free-form jottings, temporary hypotheses."),
    ("knowledge",      "Knowledge",      "Knowledge",      "Semantic",    "Knowledge memory",      "Entities, relationships, documentation."),
    ("shared",         "Shared",         "Shared",         "Semantic",    "Shared memory",         "Swarm / team / multi-agent common store."),
]

MOD = '''//! {title} — kind `{variant}`, tier `{tier}`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{{ {name}, {name}Kind }};
pub use plugin::{name}Plugin;
pub use store::{name}Store;
'''

MODEL = '''use serde::{{ Deserialize, Serialize }};
use crate::core::{{ CognitiveTier, MemoryKind, MemoryKindMarker }};

/// {title}: {desc}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct {name} {{
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct {name}Kind;

impl MemoryKindMarker for {name}Kind {{
    fn kind() -> MemoryKind {{ MemoryKind::{variant} }}
    fn tier() -> CognitiveTier {{ CognitiveTier::{tier} }}
}}
'''

STORE = '''use std::sync::Arc;

use async_trait::async_trait;
use uuid::Uuid;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{{
    EmbeddingStatus, LifecycleState, MemoryContext, MemoryError, MemoryId, MemoryKindMarker,
    MemoryRecord, Provenance, Result, Store, Timestamp, TriTemporal,
}};
use super::model::{{ {name}, {name}Kind }};

/// Typed store for `{name}` memory, backed by SurrealDB.
pub struct {name}Store {{
    backend: Arc<SurrealDbBackend>,
}}

impl {name}Store {{
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {{ Self {{ backend }} }}

    /// Build a canonical record from a domain value.
    pub fn to_record(&self, id: MemoryId, ctx: &MemoryContext, value: {name}) -> MemoryRecord<{name}> {{
        let now = Timestamp::now();
        MemoryRecord {{
            id,
            owner: ctx.owner.clone(),
            scope: ctx.scope.clone(),
            kind: {name}Kind::kind(),
            tier: {name}Kind::tier(),
            value,
            provenance: Provenance::default(),
            temporal: TriTemporal {{ observed_at: now, known_at: now, valid_from: now, valid_to: None }},
            confidence: 1.0,
            state: LifecycleState::Active,
            revision: 0,
            created_at: now,
            updated_at: now,
            embedding_status: EmbeddingStatus::Pending,
        }}
    }}
}}

#[async_trait]
impl Store<{name}Kind> for {name}Store {{
    type Value = {name};

    async fn put(&self, ctx: &MemoryContext, value: {name}) -> Result<MemoryRecord<{name}>> {{
        let id = format!("{{}}-{{}}", {name}Kind::kind().as_str(), Uuid::new_v4());
        let rec = self.to_record(id, ctx, value);
        self.backend.put(ctx, &rec).await?;
        Ok(rec)
    }}

    async fn get(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<Option<MemoryRecord<{name}>>> {{
        self.backend.get::<{name}>(ctx, id).await
    }}

    async fn forget(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<()> {{
        self.backend.forget(ctx, id).await
    }}
}}
'''

PLUGIN = '''use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{{ memory_capability, PluginManifest, PluginRegistry }};
use super::model::{name}Kind;
use super::store::{name}Store;

/// Registers the {title} memory type as a plugin.
pub struct {name}Plugin {{
    backend: Arc<SurrealDbBackend>,
}}

impl {name}Plugin {{
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {{ Self {{ backend }} }}
}}

impl MemoryPlugin for {name}Plugin {{
    fn manifest(&self) -> PluginManifest {{
        let cap = memory_capability({name}Kind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("{title} Memory")
            .with_description("{desc}")
            .with_capability(&cap)
    }}

    fn register(self, registry: &mut PluginRegistry) {{
        registry.register_store::<{name}Kind, {name}Store>(Arc::new({name}Store::new(self.backend)));
    }}
}}
'''

TESTS = '''#[cfg(test)]
mod tests {{
    use super::*;
    use crate::core::MemoryContext;
    use std::sync::Arc;

    #[tokio::test]
    async fn put_and_get_{fname}() {{
        let backend = crate::backends::surrealdb::SurrealDbBackend::in_memory(None);
        let ctx = MemoryContext::new("owner-1", "scope-1");
        backend.open(&ctx).await.unwrap();
        let store = {name}Store::new(Arc::new(backend));
        let rec = store.put(&ctx, {name} {{ content: "test".into(), detail: None }}).await.unwrap();
        let got = store.get(&ctx, &rec.id).await.unwrap();
        assert!(got.is_some());
    }}
}}
'''

for folder, name, variant, tier, title, desc in TYPES:
    d = os.path.join(BASE, folder)
    os.makedirs(d, exist_ok=True)
    fname = folder
    with open(os.path.join(d, "mod.rs"), "w") as f:
        f.write(MOD.format(title=title, variant=variant, tier=tier, name=name))
    with open(os.path.join(d, "model.rs"), "w") as f:
        f.write(MODEL.format(name=name, title=title, desc=desc, variant=variant, tier=tier))
    with open(os.path.join(d, "store.rs"), "w") as f:
        f.write(STORE.format(name=name))
    with open(os.path.join(d, "plugin.rs"), "w") as f:
        f.write(PLUGIN.format(name=name, title=title, desc=desc))
    with open(os.path.join(d, "tests.rs"), "w") as f:
        f.write(TESTS.format(name=name, fname=fname))

print("generated", len(TYPES), "memory_type folders under", BASE)
