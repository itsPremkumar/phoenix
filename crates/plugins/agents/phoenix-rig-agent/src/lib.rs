//! Rig agent framework integration for Phoenix, on SurrealDB.
//!
//! This crate wires [rig](https://crates.io/crates/rig-core) — Phoenix's Rust
//! agent framework — into the Phoenix workspace:
//!
//! * [`agent`] builds a rig agent from Phoenix's configuration
//!   ([`PhoenixAgentBuilder`], [`PhoenixProvider`]);
//! * [`tools`] are the built-in rig tools: file reading, directory listing and
//!   fuzzy file search through Phoenix's own searcher;
//! * [`session_log`] records rig sessions and turns to the shared SurrealDB
//!   datastore through Phoenix's engine;
//! * [`vector_store`] exposes SurrealDB as rig's vector/memory backend.
//!
//! Nothing in this crate reads an API key from the environment or calls a live
//! provider: the tests run against rig's mock models and the engine's
//! in-memory datastore.
//!
//! # Error handling
//!
//! All fallible operations report [`RigAgentError`], which wraps Phoenix's
//! storage errors and this crate's own configuration failures.

pub mod agent;
pub mod session_log;
pub mod tools;
pub mod vector_store;

pub use agent::{PhoenixAgentBuilder, PhoenixProvider};
pub use session_log::{RigSession, RigSessionLog, RigTurn};
pub use tools::{ListDirTool, ReadFileTool, SearchFilesTool, SearchHit};
pub use vector_store::{
    CreateRecord, PhoenixVectorStore, SurrealDistanceFunction, SurrealSearchFilter,
    SurrealVectorStore, open_vector_store_from_url, vector_store_from_engine,
};

/// Everything that can go wrong in this crate.
#[derive(Debug, thiserror::Error)]
pub enum RigAgentError {
    /// The agent or store was configured inconsistently.
    #[error("agent configuration error: {0}")]
    Config(String),
    /// The datastore rejected a statement.
    #[error(transparent)]
    Storage(#[from] phoenix_storage_surrealdb::error::SurrealError),
    /// A direct datastore connection (a vector store's own client) failed.
    #[error("datastore connection error: {0}")]
    Database(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use rig_core::embeddings::Embedding;
    use rig_core::test_utils::MockEmbeddings;
    use rig_core::tool::Tool;
    use rig_core::vector_store::{InsertDocuments, VectorStoreIndex, request::VectorSearchRequest};

    // The tool schemas: unit structs built from plain functions, no provider,
    // no API key, no network.
    #[test]
    fn tool_schemas_build_without_a_provider() {
        assert_eq!(ReadFileTool::NAME, "read_file");
        assert!(ReadFileTool.description().contains("text file"));
        assert_eq!(ListDirTool::NAME, "list_dir");
        assert!(ListDirTool.description().contains("directory"));
        assert_eq!(SearchFilesTool::NAME, "search_files");
        assert!(SearchFilesTool.description().contains("Fuzzy-search"));

        for (name, schema) in [
            ("read_file", ReadFileTool.parameters()),
            ("list_dir", ListDirTool.parameters()),
            ("search_files", SearchFilesTool.parameters()),
        ] {
            // `parameters()` is the argument schema itself (a schemars JSON
            // Schema), not a named tool descriptor: the tool's name lives on
            // `NAME`/`description()`, asserted above.
            assert_eq!(
                schema["type"], "object",
                "{name}'s parameters must be an object schema"
            );
            let properties = schema["properties"]
                .as_object()
                .unwrap_or_else(|| panic!("{name} must declare argument properties"));
            assert!(!properties.is_empty(), "{name} must declare arguments");
        }
    }

    // The agent assembles over a provider without touching the network or the
    // environment: an empty credential is fine at build time.
    #[test]
    fn agent_builds_without_a_key() {
        let builder = PhoenixAgentBuilder::new(PhoenixProvider::OpenAi, "gpt-test")
            .name("phoenix-test")
            .preamble("You are Phoenix, in a unit test.")
            .temperature(0.2)
            .tool(ReadFileTool)
            .tool(ListDirTool);
        assert_eq!(builder.model(), "gpt-test");
        assert_eq!(builder.provider(), PhoenixProvider::OpenAi);

        let agent = builder
            .build()
            .expect("an agent builds with a placeholder credential");
        let _ = agent;
    }

    // SurrealDB 4's SurrealQL parser overflows the default test stack (the
    // same wall the storage crate's tests hit), so the body runs on a
    // dedicated 64 MB-stack thread with its own single-thread runtime.
    #[test]
    fn session_log_roundtrip_on_in_memory_engine() {
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("test runtime")
                    .block_on(async {
                        let engine =
                            phoenix_storage_surrealdb::engine::SurrealEngine::open_in_memory()
                                .await
                                .expect("the in-memory datastore opens");
                        let log = RigSessionLog::new(engine)
                            .await
                            .expect("the session log schema applies");
                        // Idempotent: a second pass over the schema must not fail.
                        log.apply_schema().await.expect("the schema is idempotent");

                        let session = log
                            .start_session("phoenix-rig")
                            .await
                            .expect("a session starts");
                        log.log_turn(&session, "assistant", "hello from rig", None)
                            .await
                            .expect("the assistant turn logs");
                        log.log_turn(
                            &session,
                            "tool",
                            "phoenix-port/Cargo.toml",
                            Some("read_file".to_string()),
                        )
                        .await
                        .expect("the tool turn logs");

                        let turns = log.list_turns(&session).await.expect("the turns list");
                        assert_eq!(turns.len(), 2);
                        assert_eq!(turns[0].role, "assistant");
                        assert_eq!(turns[0].content, "hello from rig");
                        assert_eq!(turns[0].tool_name, None);
                        assert_eq!(turns[1].role, "tool");
                        assert_eq!(turns[1].tool_name.as_deref(), Some("read_file"));

                        // A second session's turns do not leak into the first's.
                        let other = log.start_session("other-agent").await.expect("a session");
                        assert!(
                            log.list_turns(&other)
                                .await
                                .expect("the turns list")
                                .is_empty(),
                            "a fresh session has no turns"
                        );
                    })
            })
            .expect("test thread")
            .join()
            .expect("test body panicked");
    }

    // The full vector round trip: write documents with their embeddings into
    // the store, then rank them back — all through the deterministic mock
    // embedding model, so no API key exists anywhere in the test.
    #[tokio::test]
    async fn vector_store_roundtrip_on_memory() {
        let store = open_vector_store_from_url(
            "memory",
            "phoenix",
            "rig_vector_test",
            MockEmbeddings::model(),
            Some("rig_documents".to_string()),
            SurrealDistanceFunction::Cosine,
        )
        .await
        .expect("the in-memory vector store opens");

        let mock_embedding = MockEmbeddings::embed(vec!["x".to_string()])
            .embeddings
            .into_iter()
            .next()
            .expect("the mock embeds one text");
        let documents = vec!["alpha document".to_string(), "beta document".to_string()];
        let rows: Vec<(String, Vec<Embedding>)> = documents
            .iter()
            .map(|text| (text.clone(), vec![mock_embedding.clone()]))
            .collect();
        store
            .insert_documents(rows)
            .await
            .expect("the documents insert");

        let request = VectorSearchRequest::builder()
            .query("alpha")
            .samples(10)
            .build();
        let hits = store
            .top_n::<String>(request)
            .await
            .expect("the search runs");
        assert_eq!(hits.len(), 2, "both stored documents rank");
        for hit in &hits {
            assert!(hit.score >= 0.0, "cosine similarity is non-negative");
            assert!(
                documents.contains(&hit.document),
                "the stored document deserializes back: {:?}",
                hit.document
            );
        }
    }
}
