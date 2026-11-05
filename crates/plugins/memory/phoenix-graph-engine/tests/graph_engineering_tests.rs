//! Comprehensive Integration Test Suite for Phoenix Graph Engineering.

use phoenix_graph_engine::{
    domains::{
        execution::{TaskExecutionState, TaskNode},
        knowledge::{ClaimStatus, EntityKind, KnowledgeClaim, KnowledgeEntity},
    },
    AstGraphExtractor, AstSymbolKind, ChangefeedEvent, DriftSeverity, DurableWorkflowManager,
    EntityResolutionEngine, HippoMemoryGraph, InProcessGraph, MatchTier, PcstEdge, PcstNode,
    PcstPruner, ProactiveChangefeedWatcher, ProactiveTriggerType, RawEvidenceCandidate,
    SourceDriftWatcher, StagedHybridGraphRag, ThoughtGraph, ThoughtState,
};
use serde_json::json;

#[test]
fn test_in_process_graph_cycle_detection_tarjan() {
    let mut graph = InProcessGraph::new();

    graph.add_node("A", "Task A", "task", 1.0, 10);
    graph.add_node("B", "Task B", "task", 1.0, 20);
    graph.add_node("C", "Task C", "task", 1.0, 15);

    graph.add_edge("A", "B", "depends_on", 1.0);
    graph.add_edge("B", "C", "depends_on", 1.0);

    // Currently acyclic A -> B -> C
    let (has_cycle, cycles) = graph.detect_cycles();
    assert!(!has_cycle);
    assert!(cycles.is_empty());

    // Introduce cycle C -> A
    graph.add_edge("C", "A", "depends_on", 1.0);
    let (has_cycle, cycles) = graph.detect_cycles();
    assert!(has_cycle);
    assert_eq!(cycles.len(), 1);
    assert_eq!(cycles[0].len(), 3);
}

#[test]
fn test_in_process_graph_topological_sort() {
    let mut graph = InProcessGraph::new();

    graph.add_node("compile", "Compile Rust", "build", 1.0, 30);
    graph.add_node("test", "Run Unit Tests", "test", 1.0, 45);
    graph.add_node("package", "Package Tauri Binary", "release", 1.0, 60);

    graph.add_edge("compile", "test", "depends_on", 1.0);
    graph.add_edge("test", "package", "depends_on", 1.0);

    let order = graph.topological_sort().expect("valid DAG");
    assert_eq!(order, vec!["compile", "test", "package"]);
}

#[test]
fn test_in_process_graph_shortest_path_dijkstra() {
    let mut graph = InProcessGraph::new();

    graph.add_node("Start", "Origin", "point", 1.0, 0);
    graph.add_node("MidA", "Mid A", "point", 1.0, 0);
    graph.add_node("MidB", "Mid B", "point", 1.0, 0);
    graph.add_node("Goal", "Destination", "point", 1.0, 0);

    // Path 1: Start -> MidA -> Goal (cost 1.0 + 4.0 = 5.0)
    graph.add_edge("Start", "MidA", "link", 1.0);
    graph.add_edge("MidA", "Goal", "link", 4.0);

    // Path 2: Start -> MidB -> Goal (cost 2.0 + 1.0 = 3.0)
    graph.add_edge("Start", "MidB", "link", 2.0);
    graph.add_edge("MidB", "Goal", "link", 1.0);

    let (cost, path) = graph.shortest_path("Start", "Goal").expect("path exists");
    assert!((cost - 3.0).abs() < 1e-4);
    assert_eq!(path, vec!["Start", "MidB", "Goal"]);
}

#[test]
fn test_in_process_graph_pagerank() {
    let mut graph = InProcessGraph::new();

    graph.add_node("Hub", "Central Hub", "hub", 1.0, 0);
    graph.add_node("Leaf1", "Leaf 1", "leaf", 1.0, 0);
    graph.add_node("Leaf2", "Leaf 2", "leaf", 1.0, 0);

    graph.add_edge("Leaf1", "Hub", "references", 1.0);
    graph.add_edge("Leaf2", "Hub", "references", 1.0);

    let ranks = graph.pagerank(0.85, 50, 1e-5);
    assert!(ranks.get("Hub").unwrap() > ranks.get("Leaf1").unwrap());
    assert!(ranks.get("Hub").unwrap() > ranks.get("Leaf2").unwrap());
}

#[test]
fn test_in_process_graph_critical_path_method() {
    let mut graph = InProcessGraph::new();

    // Task 1 (10s) -> Task 2 (20s) -> Task 4 (10s) => Total = 40s (Critical)
    // Task 1 (10s) -> Task 3 (5s)  -> Task 4 (10s) => Total = 25s (Non-critical, slack = 15s)
    graph.add_node("T1", "Task 1", "task", 1.0, 10);
    graph.add_node("T2", "Task 2 (Long)", "task", 1.0, 20);
    graph.add_node("T3", "Task 3 (Short)", "task", 1.0, 5);
    graph.add_node("T4", "Task 4", "task", 1.0, 10);

    graph.add_edge("T1", "T2", "depends_on", 1.0);
    graph.add_edge("T1", "T3", "depends_on", 1.0);
    graph.add_edge("T2", "T4", "depends_on", 1.0);
    graph.add_edge("T3", "T4", "depends_on", 1.0);

    let cpm = graph.critical_path_analysis().expect("cpm analysis");
    assert_eq!(cpm.total_duration_seconds, 40);
    assert_eq!(cpm.critical_path_nodes, vec!["T1", "T2", "T4"]);
    assert_eq!(*cpm.slack.get("T3").unwrap(), 15);
}

#[test]
fn test_in_process_graph_impact_propagation() {
    let mut graph = InProcessGraph::new();

    graph.add_node("core.rs", "Core Module", "file", 1.0, 0);
    graph.add_node("api.rs", "API Layer", "file", 1.0, 0);
    graph.add_node("cli.rs", "CLI Client", "file", 1.0, 0);

    graph.add_edge("core.rs", "api.rs", "imported_by", 1.0);
    graph.add_edge("api.rs", "cli.rs", "imported_by", 1.0);

    let impacted = graph.impact_propagation("core.rs", 3);
    assert_eq!(impacted.len(), 2);
    assert_eq!(impacted[0], ("api.rs".into(), 1));
    assert_eq!(impacted[1], ("cli.rs".into(), 2));
}

#[test]
fn test_entity_resolution_staged_matching() {
    let mut engine = EntityResolutionEngine::new();

    engine.register_canonical(
        "ent_phoenix",
        "Phoenix Platform",
        vec!["Phoenix Agent".into(), "Phoenix Superagent".into()],
        Some(vec![1.0, 0.0, 0.0]),
    );

    // 1. Exact deterministic
    let cand1 = engine.resolve("phoenix platform", None);
    assert_eq!(cand1.canonical_id, "ent_phoenix");
    assert_eq!(cand1.tier, MatchTier::ExactDeterministic);

    // 2. Fuzzy surface
    let cand2 = engine.resolve("phoenix superagnt", None); // typo
    assert_eq!(cand2.canonical_id, "ent_phoenix");
    assert_eq!(cand2.tier, MatchTier::FuzzySurface);

    // 3. Semantic embedding verification
    let cand3 = engine.resolve("completely different label", Some(&[0.98, 0.02, 0.0]));
    assert_eq!(cand3.canonical_id, "ent_phoenix");
    assert_eq!(cand3.tier, MatchTier::SemanticEmbedding);
}

#[test]
fn test_staged_hybrid_graphrag_rrf_and_scoring() {
    let bm25_hits = vec![("ent_a".to_string(), 12.5), ("ent_b".to_string(), 8.0)];
    let vector_hits = vec![("ent_b".to_string(), 0.95), ("ent_a".to_string(), 0.82)];

    let merged_seeds = StagedHybridGraphRag::reciprocal_rank_fusion(&bm25_hits, &vector_hits, 60);
    assert_eq!(merged_seeds.len(), 2);

    let raw_evidence = vec![RawEvidenceCandidate {
        chunk_id: "chk-1".into(),
        source_id: "doc-arch".into(),
        chunk_hash: "a1b2c3d4e5f6".into(),
        text_excerpt: "SurrealDB stores multi-model documents and native graph relations.".into(),
        vector_similarity: 0.92,
        bm25_score: 0.85,
        graph_relevance: 0.90,
        source_trust: 1.0,
        recency_score: 0.95,
        has_contradiction: false,
    }];

    let result = StagedHybridGraphRag::build_evidence_bundle(
        "What does SurrealDB store?",
        merged_seeds,
        raw_evidence,
    );

    assert_eq!(result.evidence_items.len(), 1);
    assert!(result.evidence_items[0].final_score > 0.8);
    assert!(result.formatted_context.contains("[doc-arch:a1b2c3d4]"));
}

#[test]
fn test_durable_workflow_dag_leases_and_idempotency() {
    let mut manager = DurableWorkflowManager::new();

    let task = TaskNode {
        id: "task-build-kernel".into(),
        goal_id: "goal-deploy".into(),
        title: "Build WASM Kernel".into(),
        capability: "cargo.wasm".into(),
        state: TaskExecutionState::Planned,
        idempotency_key: "idem-key-kernel-build-v1".into(),
        retry_count: 0,
        max_retries: 3,
        estimated_duration_seconds: 60,
        assigned_agent_id: None,
        checkpoint: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };

    let tid1 = manager.submit_task(task.clone()).expect("submit task 1");
    // Duplicate submission with same idempotency key
    let tid2 = manager.submit_task(task).expect("submit duplicate task");
    assert_eq!(tid1, tid2);

    // Acquire lease
    let lease = manager
        .acquire_task_lease(&tid1, "worker-agent-1", 30)
        .expect("acquire lease");
    assert_eq!(lease.worker_id, "worker-agent-1");

    // Checkpoint
    manager
        .checkpoint_task(&tid1, json!({"compiled_objects": 42}))
        .expect("checkpoint");

    // Complete task
    manager.complete_task(&tid1).expect("complete task");
}

#[test]
fn test_proactive_changefeed_watcher_triggers() {
    let mut watcher = ProactiveChangefeedWatcher::new(100);

    let events = vec![
        ChangefeedEvent {
            sequence_id: 101,
            table_name: "graph_claim".into(),
            action: "UPDATE".into(),
            record_id: "claim:release_year".into(),
            data: json!({"status": "contradicted"}),
            timestamp: chrono::Utc::now(),
        },
        ChangefeedEvent {
            sequence_id: 102,
            table_name: "task".into(),
            action: "UPDATE".into(),
            record_id: "task:compile_kernel".into(),
            data: json!({"status": "completed"}),
            timestamp: chrono::Utc::now(),
        },
    ];

    let suggestions = watcher.process_events(events);
    assert_eq!(suggestions.len(), 2);
    assert_eq!(
        suggestions[0].trigger_type,
        ProactiveTriggerType::ClaimContradicted
    );
    assert!(suggestions[0].requires_human_approval);
    assert_eq!(
        suggestions[1].trigger_type,
        ProactiveTriggerType::WorkflowDependencyUnblocked
    );
    assert!(!suggestions[1].requires_human_approval);
}

#[test]
fn test_knowledge_graph_entity_and_claim_domain() {
    let entity = KnowledgeEntity {
        id: "ent-1".into(),
        canonical_id: "canonical-phoenix".into(),
        name: "Phoenix".into(),
        kind: EntityKind::Project,
        description: Some("Autonomous Agent Platform".into()),
        properties: json!({ "language": "rust" }),
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    assert_eq!(entity.kind, EntityKind::Project);

    let claim = KnowledgeClaim {
        id: "claim-1".into(),
        subject_entity_id: entity.id.clone(),
        predicate: "implements".into(),
        object_value: "Graph Engineering".into(),
        confidence: 0.99,
        status: ClaimStatus::UserConfirmed,
        valid_from: None,
        valid_until: None,
        source_chunk_hash: "hash1234".into(),
        contradiction_notes: None,
        created_at: chrono::Utc::now(),
    };
    assert_eq!(claim.status, ClaimStatus::UserConfirmed);
}

#[test]
fn test_graph_of_thoughts_branching_merging_and_loops() {
    let mut got = ThoughtGraph::new("goal_distributed_kv");

    // 1. Root thought
    let root = got.create_root("Design fault-tolerant KV store");

    // 2. Branching two independent hypotheses
    let branch_raft = got
        .branch_thought(&root, "Hypothesis A: Raft consensus algorithm", 0.85)
        .expect("branch");
    let branch_paxos = got
        .branch_thought(&root, "Hypothesis B: Multi-Paxos consensus", 0.78)
        .expect("branch");

    // 3. Merging both hypotheses into a synthesized hybrid approach
    let merged = got
        .merge_thoughts(
            vec![branch_raft.clone(), branch_paxos],
            "Synthesized: Raft for metadata, Paxos leases for data partitions",
            0.92,
        )
        .expect("merge");

    // 4. Feedback loop: Self-correction from critique
    let refined = got
        .feedback_loop(
            &merged,
            "Critique: Paxos leases introduce recovery latency",
            "Refinement: Use Raft state machine with bounded lease timeouts",
            0.96,
        )
        .expect("feedback loop");

    // 5. Pruning dead branch
    got.prune_branch(&branch_raft);
    assert_eq!(
        got.nodes.get(&branch_raft).unwrap().state,
        ThoughtState::Pruned
    );

    let top = got.top_active_thoughts();
    assert_eq!(top[0].id, refined);
    assert_eq!(top[0].score, 0.96);
}

#[test]
fn test_pcst_subgraph_pruning() {
    let nodes = vec![
        PcstNode {
            id: "n1".into(),
            label: "Query Seed (Rust)".into(),
            prize: 0.95,
        },
        PcstNode {
            id: "n2".into(),
            label: "SurrealDB Engine".into(),
            prize: 0.80,
        },
        PcstNode {
            id: "n3".into(),
            label: "Unrelated Cooking Recipe".into(),
            prize: 0.05,
        },
        PcstNode {
            id: "n4".into(),
            label: "Vector Indexing".into(),
            prize: 0.75,
        },
    ];

    let edges = vec![
        PcstEdge {
            source: "n1".into(),
            target: "n2".into(),
            cost: 0.10,
        },
        PcstEdge {
            source: "n2".into(),
            target: "n4".into(),
            cost: 0.15,
        },
        PcstEdge {
            source: "n2".into(),
            target: "n3".into(),
            cost: 0.50,
        }, // High cost, low prize
    ];

    let pruned = PcstPruner::extract_steiner_tree(&nodes, &edges, &["n1".into()], 3);

    // Should include n1, n2, n4 and exclude n3!
    assert_eq!(pruned.nodes.len(), 3);
    assert!(pruned.nodes.iter().any(|n| n.id == "n1"));
    assert!(pruned.nodes.iter().any(|n| n.id == "n2"));
    assert!(pruned.nodes.iter().any(|n| n.id == "n4"));
    assert!(!pruned.nodes.iter().any(|n| n.id == "n3"));
    assert!(pruned.net_utility > 1.5);
}

#[test]
fn test_hipporag_personalized_pagerank_associative_memory() {
    let mut hippo = HippoMemoryGraph::new();

    hippo.add_entity("Albert Einstein");
    hippo.add_entity("Principle of Relativity");
    hippo.add_entity("Quantum Mechanics");

    hippo.add_passage("doc_1905_annus_mirabilis");
    hippo.add_passage("doc_solvay_conference");

    // Einstein linked to 1905 paper and Relativity
    hippo.link_entity_to_passage("Albert Einstein", "doc_1905_annus_mirabilis");
    hippo.link_entity_to_passage("Principle of Relativity", "doc_1905_annus_mirabilis");

    // Einstein linked to Solvay and Quantum Mechanics
    hippo.link_entity_to_passage("Albert Einstein", "doc_solvay_conference");
    hippo.link_entity_to_passage("Quantum Mechanics", "doc_solvay_conference");

    // Seed query focused on "Principle of Relativity"
    let hits = hippo.personalized_pagerank(&["Principle of Relativity".into()], 0.85, 40, 1e-5);

    assert!(!hits.is_empty());
    // Seed has high mass
    assert_eq!(hits[0].node_id, "Principle of Relativity");
    // Multi-hop associative bridge discovers the passage and Einstein
    assert!(hits.iter().any(|h| h.node_id == "doc_1905_annus_mirabilis"));
    assert!(hits.iter().any(|h| h.node_id == "Albert Einstein"));
}

#[test]
fn test_ast_code_graph_extractor() {
    let sample_rust = r#"
pub struct EngineConfig {
    pub max_threads: usize,
}

pub enum EngineMode {
    InMemory,
    Persistent,
}

impl EngineConfig {
    pub fn new() -> Self {
        Self { max_threads: 4 }
    }
}

pub async fn run_pipeline(cfg: EngineConfig) {
    println!("Running");
}
"#;

    let graph = AstGraphExtractor::extract_rust_symbols("src/engine.rs", sample_rust);
    assert_eq!(graph.symbols.len(), 4);

    let struct_sym = graph
        .symbols
        .iter()
        .find(|s| s.name == "EngineConfig")
        .unwrap();
    assert_eq!(struct_sym.kind, AstSymbolKind::Struct);

    let enum_sym = graph
        .symbols
        .iter()
        .find(|s| s.name == "EngineMode")
        .unwrap();
    assert_eq!(enum_sym.kind, AstSymbolKind::Enum);

    let fn_sym = graph
        .symbols
        .iter()
        .find(|s| s.name == "run_pipeline")
        .unwrap();
    assert_eq!(fn_sym.kind, AstSymbolKind::Function);
}

#[test]
fn test_source_drift_watcher() {
    let mut watcher = SourceDriftWatcher::new();

    watcher.track_source(
        "git-repo-main",
        "https://github.com/phoenix/core.git",
        "hash_commit_1111",
        vec!["ent_kernel".into(), "ent_storage".into()],
    );

    // 1. Identical check
    let rep1 = watcher.check_drift("git-repo-main", Some("hash_commit_1111"));
    assert_eq!(rep1.severity, DriftSeverity::Identical);
    assert!(rep1.invalidated_entity_ids.is_empty());

    // 2. Diverged check
    let rep2 = watcher.check_drift("git-repo-main", Some("hash_commit_2222"));
    assert_eq!(rep2.severity, DriftSeverity::MajorDivergence);
    assert_eq!(
        rep2.invalidated_entity_ids,
        vec!["ent_kernel", "ent_storage"]
    );

    // 3. Deleted source
    let rep3 = watcher.check_drift("git-repo-main", None);
    assert_eq!(rep3.severity, DriftSeverity::Deleted);
}

#[tokio::test]
async fn test_graph_compute_tool_operations() {
    use phoenix_graph_engine::GraphComputeTool;
    use phoenix_plugin_sdk::PhoenixTool;

    let tool = GraphComputeTool::new();
    assert_eq!(tool.spec().name, "graph_compute");

    // Test cycle check via tool
    let args = json!({
        "operation": "cycle_check",
        "nodes": [
            {"id": "A"},
            {"id": "B"}
        ],
        "edges": [
            {"source": "A", "target": "B"},
            {"source": "B", "target": "A"}
        ]
    });

    let output = tool.execute(&args).await;
    assert!(!output.is_error);
    assert!(output.content.contains("true")); // has_cycle is true
}

#[tokio::test]
async fn test_graph_of_thoughts_tool_operations() {
    use phoenix_graph_engine::GraphOfThoughtsTool;
    use phoenix_plugin_sdk::PhoenixTool;

    let tool = GraphOfThoughtsTool::new("goal_ai_agent");
    assert_eq!(tool.spec().name, "graph_of_thoughts");

    // Create root
    let root_out = tool
        .execute(&json!({
            "action": "create_root",
            "content": "Root hypothesis"
        }))
        .await;
    assert!(!root_out.is_error);
    assert!(root_out.content.contains("thought_root_"));
}
