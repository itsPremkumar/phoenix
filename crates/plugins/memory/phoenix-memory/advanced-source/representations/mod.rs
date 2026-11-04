//! Storage substrates (how memory is *encoded*). Each folder is a plugin that
//! advertises a `representation.*` capability consumed by backends/type stores.

pub mod bloom;
pub mod cache;
pub mod document_chunk;
pub mod filesystem_memfs;
pub mod graph;
pub mod key_value;
pub mod provenance_trace;
pub mod replay_buffer;
pub mod symbolic;
pub mod tri_temporal;
pub mod vector;
