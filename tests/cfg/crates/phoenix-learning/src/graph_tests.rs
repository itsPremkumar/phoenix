// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-learning\src\graph.rs
// original inline module name: tests

    use super::*;

    fn skill(name: &str, body: &str) -> SkillCard {
        SkillCard {
            name: name.to_string(),
            category: "devops".to_string(),
            agent_created: true,
            use_count: 1,
            related: Vec::new(),
            body: body.to_string(),
        }
    }

    #[test]
    fn an_unused_bundled_skill_is_not_a_learning_signal() {
        let skills = vec![SkillCard {
            name: "bundled".to_string(),
            category: "misc".to_string(),
            agent_created: false,
            use_count: 0,
            related: Vec::new(),
            body: "text".to_string(),
        }];
        let graph = build_learning_graph(&skills, &[]);
        assert!(graph.nodes.is_empty());
    }

    #[test]
    fn an_agent_created_skill_is_a_node() {
        let graph = build_learning_graph(&[skill("release", "cut a release")], &[]);
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.nodes[0].id, "skill:release");
        assert_eq!(graph.nodes[0].kind, NodeKind::Skill);
    }

    #[test]
    fn a_declared_relation_is_an_edge() {
        let mut first = skill("release", "cut a release");
        first.related = vec!["changelog".to_string()];
        let second = skill("changelog", "write the changelog");
        let graph = build_learning_graph(&[first, second], &[]);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].relation, "related");
    }

    #[test]
    fn a_memory_is_a_node_with_a_text_identity() {
        let memories = vec![MemoryCard {
            source: "MEMORY.md".to_string(),
            content: "The release script lives in scripts/release.sh".to_string(),
            kind: Some("procedural".to_string()),
        }];
        let graph = build_learning_graph(&[], &memories);
        assert_eq!(graph.nodes.len(), 1);
        assert!(graph.nodes[0].id.starts_with("memory:MEMORY.md:0:"));
        assert_eq!(graph.nodes[0].memory_kind.as_deref(), Some("procedural"));
    }

    #[test]
    fn a_memory_identity_survives_a_removal_before_it() {
        let memories = vec![
            MemoryCard {
                source: "MEMORY.md".to_string(),
                content: "first".to_string(),
                kind: None,
            },
            MemoryCard {
                source: "MEMORY.md".to_string(),
                content: "second".to_string(),
                kind: None,
            },
        ];
        let graph = build_learning_graph(&[], &memories);
        let second = graph
            .nodes
            .iter()
            .find(|node| node.content.as_deref() == Some("second"))
            .unwrap();
        // The fingerprint is the text, so the identity does not depend on the index.
        assert!(second.id.ends_with(&fingerprint("second")));
    }

    #[test]
    fn a_memory_that_names_a_skill_links_to_it() {
        let memories = vec![MemoryCard {
            source: "MEMORY.md".to_string(),
            content: "The release skill handles the tagging".to_string(),
            kind: None,
        }];
        let graph = build_learning_graph(&[skill("release", "cut a release")], &memories);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].relation, "mentions");
        assert_eq!(graph.edges[0].weight, NAME_HIT_WEIGHT);
    }

    #[test]
    fn the_stats_report_the_shape_of_the_graph() {
        let memories = vec![MemoryCard {
            source: "MEMORY.md".to_string(),
            content: "The release skill handles the tagging".to_string(),
            kind: None,
        }];
        let graph = build_learning_graph(&[skill("release", "cut a release")], &memories);
        assert_eq!(graph.stats.nodes, 2);
        assert_eq!(graph.stats.edges, 1);
        assert_eq!(graph.stats.linked_nodes, 2);
        assert_eq!(graph.stats.agent_created, 1);
    }

    #[test]
    fn an_empty_graph_reports_zeroes() {
        let graph = build_learning_graph(&[], &[]);
        assert_eq!(graph.stats.nodes, 0);
        assert_eq!(graph.stats.edges_per_node, 0.0);
        assert_eq!(graph.stats.isolated_pct, 0.0);
    }

    #[test]
    fn a_long_memory_is_summarised() {
        let label = summarise(&"x".repeat(200));
        assert!(label.chars().count() <= 80);
        assert!(label.ends_with('…'));
    }
