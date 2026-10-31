// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\pagerank.rs
// original inline module name: tests

    use super::*;

    fn edge(src: usize, dst: usize) -> RankEdge {
        RankEdge {
            src,
            dst,
            weight: 1.0,
        }
    }

    #[test]
    fn hub_dominates_global_rank() {
        // 0 is pointed at by everyone; 1 is pointed at only by 0.
        let edges: Vec<RankEdge> = vec![edge(1, 0), edge(2, 0), edge(3, 0), edge(0, 1)];
        let rank = pagerank(4, &edges);
        let top = top_k(&rank, 4);
        assert_eq!(top[0].0, 0, "the hub should lead: {rank:?}");
        let sum: f64 = rank.iter().sum();
        assert!((sum - 1.0).abs() < 1e-3, "rank must sum to 1, was {sum}");
    }

    #[test]
    fn personalized_stays_near_its_seeds() {
        // Two pairs, weakly linked: 0-1 and 2-3.
        let edges: Vec<RankEdge> = vec![
            edge(0, 1),
            edge(1, 0),
            edge(2, 3),
            edge(3, 2),
            edge(0, 2),
            edge(2, 0),
        ];
        let mut seeds = HashMap::new();
        seeds.insert(0usize, 1.0);
        let rank = personalized(4, &edges, &seeds);
        assert!(rank[1] > rank[3], "seed's partner should outrank the far pair: {rank:?}");
        assert!(rank[0] >= rank[2]);
    }

    #[test]
    fn multi_hop_activation_spreads() {
        // Chain 0 -> 1 -> 2 -> 3 (both directions).
        let edges: Vec<RankEdge> = vec![
            edge(0, 1),
            edge(1, 0),
            edge(1, 2),
            edge(2, 1),
            edge(2, 3),
            edge(3, 2),
        ];
        let mut seeds = HashMap::new();
        seeds.insert(0usize, 1.0);
        let rank = personalized(4, &edges, &seeds);
        assert!(rank[1] > rank[2] && rank[2] > rank[3], "chain decay: {rank:?}");
        assert!(rank[3] > 0.0, "two hops away still activates");
    }
