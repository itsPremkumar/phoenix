#!/usr/bin/env python3
"""Generate the representation (storage substrate) plugin folders under
representations/. Each folder: mod.rs + encoder.rs + plugin.rs.

A representation is how a memory is *encoded* (symbolic row, vector, graph edge,
file, tri-temporal record, trace, cache entry, replay sample, bloom sketch).
"""
import os

BASE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "representations")
os.makedirs(BASE, exist_ok=True)

# (folder, Name, capability, Title, description)
REPS = [
    ("symbolic",          "Symbolic",          "representation.symbolic",          "Symbolic / structured",     "Tables, triples, SQL rows, typed JSON facts."),
    ("vector",            "Vector",            "representation.vector",            "Vector / embedding",        "Dense embeddings + ANN (HNSW/DISKANN) for similarity."),
    ("graph",             "Graph",             "representation.graph",             "Graph / relational",        "Knowledge graph, typed edges, multi-hop traversal."),
    ("document_chunk",    "DocumentChunk",     "representation.document_chunk",    "Document / chunk (RAG)",    "Passages and retrieved context windows."),
    ("key_value",         "KeyValue",          "representation.key_value",          "Key–value / slot",          "Scratchpad, named slots, parameter stores."),
    ("filesystem_memfs",  "FilesystemMemfs",   "representation.filesystem_memfs",  "File / MemFS",              "Memory-as-files with hierarchy + git history."),
    ("tri_temporal",      "TriTemporal",       "representation.tri_temporal",      "Tri-temporal",              "observed_at / known_at / valid_from–valid_to."),
    ("provenance_trace",  "ProvenanceTrace",   "representation.provenance_trace",   "Provenance / trace",        "Source spans, lineage, audit + recall traces."),
    ("cache",             "Cache",             "representation.cache",             "Cache",                     "Semantic / response cache, KV result cache."),
    ("replay_buffer",     "ReplayBuffer",      "representation.replay_buffer",      "Episodic replay buffer",    "Trajectories for reflection / fine-tuning."),
    ("bloom",             "Bloom",             "representation.bloom",              "Probabilistic / bloom",     "Count-min / bloom for dedup and 'seen before'."),
]

MOD = '''//! {title} representation ({desc}).
mod encoder;
mod plugin;

pub use encoder::{{ {name}Encoder, {name}EncoderTrait }};
pub use plugin::{name}Plugin;
'''

ENCODER = '''use serde_json::Value;

/// Contract for encoding a memory value into the {title} substrate.
pub trait {name}EncoderTrait {{
    /// Encode a record value into this representation's native form.
    fn encode(&self, value: &Value) -> Value;
    /// Decode back to a generic value.
    fn decode(&self, encoded: &Value) -> Value;
}}

/// Default {title} encoder.
#[derive(Clone, Debug, Default)]
pub struct {name}Encoder;

impl {name}EncoderTrait for {name}Encoder {{
    fn encode(&self, value: &Value) -> Value {{
        // Substrate-specific encoding would happen here; default is pass-through.
        value.clone()
    }}
    fn decode(&self, encoded: &Value) -> Value {{
        encoded.clone()
    }}
}}
'''

PLUGIN = '''use crate::core::MemoryPlugin;
use crate::plugin::{{ PluginManifest, PluginRegistry }};

/// Registers the {title} representation capability.
pub struct {name}Plugin;

impl MemoryPlugin for {name}Plugin {{
    fn manifest(&self) -> PluginManifest {{
        PluginManifest::new("{cap}", env!("CARGO_PKG_VERSION"))
            .with_name("{title} Representation")
            .with_description("{desc}")
            .with_capability("{cap}")
    }}
    fn register(self, _registry: &mut PluginRegistry) {{
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }}
}}
'''

for folder, name, cap, title, desc in REPS:
    d = os.path.join(BASE, folder)
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, "mod.rs"), "w") as f:
        f.write(MOD.format(title=title, desc=desc, name=name))
    with open(os.path.join(d, "encoder.rs"), "w") as f:
        f.write(ENCODER.format(title=title, name=name))
    with open(os.path.join(d, "plugin.rs"), "w") as f:
        f.write(PLUGIN.format(name=name, cap=cap, title=title, desc=desc))

print("generated", len(REPS), "representation folders under", BASE)
