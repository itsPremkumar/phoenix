// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-memory\advanced-source\backends\surrealdb\tests.rs
// original inline module name: tests

    use super::*;
    use crate::core::{CognitiveTier, MemoryContext, MemoryKind, MemoryRecord};

    #[tokio::test]
    async fn put_and_get_roundtrip() {
        let backend = SurrealDbBackend::in_memory(None);
        let ctx = MemoryContext::new("owner-1", "scope-1");
        backend.open(&ctx).await.unwrap();

        let rec: MemoryRecord<String> = MemoryRecord {
            id: "m1".into(),
            owner: "owner-1".into(),
            scope: "scope-1".into(),
            kind: MemoryKind::Semantic,
            tier: CognitiveTier::Semantic,
            value: "The sky is blue.".into(),
            ..Default::default()
        };
        // Note: Default::default() leaves temporal timestamps at 0; real code sets them.
        backend.put(&ctx, &rec).await.unwrap();
        let got = backend.get::<String>(&ctx, "m1").await.unwrap();
        assert!(got.is_some());
    }
