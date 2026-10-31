// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-memory\advanced-source\memory_types\affective\tests.rs
// original inline module name: tests

    use super::*;
    use crate::core::MemoryContext;
    use std::sync::Arc;

    #[tokio::test]
    async fn put_and_get_affective() {
        let backend = crate::backends::surrealdb::SurrealDbBackend::in_memory(None);
        let ctx = MemoryContext::new("owner-1", "scope-1");
        backend.open(&ctx).await.unwrap();
        let store = AffectiveStore::new(Arc::new(backend));
        let rec = store.put(&ctx, Affective { content: "test".into(), detail: None }).await.unwrap();
        let got = store.get(&ctx, &rec.id).await.unwrap();
        assert!(got.is_some());
    }
