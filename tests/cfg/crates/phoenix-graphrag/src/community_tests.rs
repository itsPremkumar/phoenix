// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\community.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn two_dense_clusters_are_separated() {
        // Two 5-cliques joined by one weak edge.
        let mut edges = Vec::new();
        for a in 0..5 {
            for b in (a + 1)..5 {
                edges.push(Edge { src: a, dst: b, weight: 1.0 });
            }
