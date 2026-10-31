// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\topology.rs
// original inline module name: tests

    use super::*;

    fn graph(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(key, deps)| {
                (
                    (*key).to_string(),
                    deps.iter().map(|dep| (*dep).to_string()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn a_pure_chain_routes_hierarchical_without_a_swarm_claim() {
        let deps = graph(&[("a", &[]), ("b", &["a"]), ("c", &["b"]), ("d", &["c"])]);
        let features = compute_dag_features(&deps);
        assert_eq!(features.depth, 4);
        assert_eq!(features.max_width, 1);
        assert!(!features.cyclic);
        let route = route_topology(features, None);
        assert_eq!(route.mode, "hierarchical");
        assert!(!route.should_swarm);
        assert!((route.confidence - 0.95).abs() < 1e-9);
    }

    #[test]
    fn a_single_sink_fan_in_routes_map_reduce_only_with_items() {
        let deps = graph(&[
            ("a", &[]),
            ("b", &[]),
            ("c", &[]),
            ("reduce", &["a", "b", "c"]),
        ]);
        let features = compute_dag_features(&deps);
        assert_eq!(features.depth, 2);
        assert_eq!(features.leaf_count, 1);
        assert_eq!(features.root_count, 3);
        let with_items = route_topology(features.clone(), Some(&["x".to_string()]));
        assert_eq!(with_items.mode, "map_reduce");
        let without_items = route_topology(features, None);
        assert_eq!(without_items.mode, "scatter_gather");
        assert!(without_items.should_swarm);
    }

    #[test]
    fn disjoint_components_route_scatter_gather() {
        let deps = graph(&[
            ("a", &[]),
            ("b", &["a"]),
            ("c", &[]),
            ("d", &["c"]),
            ("e", &[]),
        ]);
        let features = compute_dag_features(&deps);
        assert_eq!(features.component_count, 3);
        let route = route_topology(features, None);
        assert_eq!(route.mode, "scatter_gather");
        assert!(route.should_swarm);
    }

    #[test]
    fn a_sub_minimal_graph_never_claims_a_benefit() {
        let deps = graph(&[("a", &[]), ("b", &["a"])]);
        let features = compute_dag_features(&deps);
        assert_eq!(features.task_count, 2);
        let route = route_topology(features, Some(&["x".to_string()]));
        assert!(!route.should_swarm);
        assert_eq!(route.mode, "parallel");
    }

    #[test]
    fn a_cycle_reports_cyclic_and_falls_back_to_parallel() {
        let deps = graph(&[("a", &["b"]), ("b", &["c"]), ("c", &["a"]), ("d", &[])]);
        let features = compute_dag_features(&deps);
        assert!(features.cyclic);
        let route = route_topology(features, Some(&["x".to_string()]));
        assert_eq!(route.mode, "parallel");
        assert!(!route.should_swarm);
    }

    #[test]
    fn a_dense_acyclic_mesh_routes_hierarchical() {
        // K3,3-shaped: coupling 18/(6*5) = 0.60 >= 0.30.
        let deps = graph(&[
            ("a", &["d", "e", "f"]),
            ("b", &["d", "e", "f"]),
            ("c", &["d", "e", "f"]),
            ("d", &[]),
            ("e", &[]),
            ("f", &[]),
        ]);
        let features = compute_dag_features(&deps);
        assert!(
            features.coupling >= COUPLING_THRESHOLD,
            "coupling {}",
            features.coupling
        );
        let route = route_topology(features, None);
        assert_eq!(route.mode, "hierarchical");
        assert!(route.should_swarm);
    }

    #[test]
    fn fan_out_fan_in_routes_by_item_presence() {
        // Wide and shallow: 4 roots, one shared sink, depth 2.
        let deps = graph(&[
            ("a", &[]),
            ("b", &[]),
            ("c", &[]),
            ("d", &[]),
            ("sink", &["a", "b", "c", "d"]),
        ]);
        let features = compute_dag_features(&deps);
        let with_items = route_topology(features.clone(), Some(&["x".to_string()]));
        assert_eq!(with_items.mode, "map_reduce");
        let without_items = route_topology(features, None);
        assert_eq!(without_items.mode, "scatter_gather");
    }
