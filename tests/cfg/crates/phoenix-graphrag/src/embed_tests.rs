// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\embed.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn embedding_is_deterministic_and_normalized() {
        let embedder = HashingEmbedder::default();
        let a = embedder.embed_sync("Phoenix is a Rust rebuild of Alpha");
        let b = embedder.embed_sync("Phoenix is a Rust rebuild of Alpha");
        assert_eq!(a, b);
        assert_eq!(a.len(), GRAPH_EMBEDDING_DIMENSION);
        let norm: f32 = a.iter().map(|value| value * value).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "norm was {norm}");
        let different = embedder.embed_sync("SurrealDB stores the knowledge graph");
        let dot: f32 = a.iter().zip(&different).map(|(x, y)| x * y).sum();
        assert!(dot < 1.0);
    }
