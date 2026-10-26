//! Lexical (FULLTEXT / BM25) retrieval.
mod plugin;
mod retriever;

pub use plugin::LexicalBm25Plugin;
pub use retriever::LexicalBm25Retriever;
