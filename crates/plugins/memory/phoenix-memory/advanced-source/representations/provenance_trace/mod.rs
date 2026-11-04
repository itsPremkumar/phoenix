//! Provenance / trace representation (Source spans, lineage, audit + recall traces.).
mod encoder;
mod plugin;

pub use encoder::{ ProvenanceTraceEncoder, ProvenanceTraceEncoderTrait };
pub use plugin::ProvenanceTracePlugin;
