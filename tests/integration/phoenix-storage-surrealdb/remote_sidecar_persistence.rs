//! Persistence across an engine restart against the isolated external
//! SurrealDB test store.
//!
//! This test used to spawn its own loopback SurrealDB server backed by
//! `surrealkv://` storage. Phoenix no longer ships an embedded storage engine,
//! and every DB-backed test runs against the store started by
//! `powershell/tests/Run-IsolatedDbTests.ps1`, so the test now reuses one
//! isolated database from that store and re-opens the engine to prove a
//! written memory survives a client restart.

use phoenix_storage_surrealdb::memory_substrate::{MemorySubstrate, RememberRequest};
use phoenix_storage_surrealdb::{SurrealConfig, SurrealRepositories, LOCAL_OWNER_SCOPE};

#[test]
fn remote_loopback_surreal_persists_across_engine_restart() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("build tokio runtime");
            rt.block_on(async move {
                let config = SurrealConfig::isolated_for_tests()
                    .expect("the isolated SurrealDB test store is configured");
                let repos1 = SurrealRepositories::open(&config, LOCAL_OWNER_SCOPE)
                    .await
                    .expect("open phase 1 repositories");
                let substrate1 = MemorySubstrate::new(repos1.engine.clone());
                substrate1
                    .apply_schema()
                    .await
                    .expect("apply substrate schema");

                let req = RememberRequest::new(
                    LOCAL_OWNER_SCOPE,
                    "phoenix-remote-sidecar-persistence-marker",
                );
                let id = substrate1.remember(&req).await.expect("write record");
                let read1 = substrate1
                    .get_record(LOCAL_OWNER_SCOPE, &id)
                    .await
                    .expect("read record phase 1")
                    .expect("record must exist in phase 1");
                assert_eq!(read1.content, "phoenix-remote-sidecar-persistence-marker");

                repos1
                    .engine
                    .shutdown()
                    .await
                    .expect("shutdown phase 1 engine");
                drop(repos1);

                let repos2 = SurrealRepositories::open(&config, LOCAL_OWNER_SCOPE)
                    .await
                    .expect("open phase 2 repositories");
                let substrate2 = MemorySubstrate::new(repos2.engine.clone());
                let read2 = substrate2
                    .get_record(LOCAL_OWNER_SCOPE, &id)
                    .await
                    .expect("read record phase 2")
                    .expect("record must persist across engine restart");
                assert_eq!(read2.content, "phoenix-remote-sidecar-persistence-marker");
                repos2
                    .engine
                    .shutdown()
                    .await
                    .expect("shutdown phase 2 engine");
            });
        })
        .expect("spawn test thread")
        .join()
        .expect("test thread panicked");
}
