//! Retrieval strategies. Each is a plugin under `retrieval/<mode>/`.
//!
//! The recall ladder (used by the SDK): exact key → lexical → vector → hybrid
//! → graph → temporal. Only SurrealDB-backed retrievers exist; the trait is open.

pub mod exact_keyed;
pub mod graph_traversal;
pub mod hybrid_rrf;
pub mod lexical_bm25;
pub mod temporal;
pub mod vector_hnsw;

pub use exact_keyed::ExactKeyedRetriever;
pub use graph_traversal::GraphTraversalRetriever;
pub use hybrid_rrf::HybridRrfRetriever;
pub use lexical_bm25::LexicalBm25Retriever;
pub use temporal::TemporalRetriever;
pub use vector_hnsw::VectorHnswRetriever;
