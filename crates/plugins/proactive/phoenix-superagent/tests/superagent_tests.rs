//! Comprehensive Integration Test Suite for Phoenix Superagent Plugin.

use phoenix_plugin_sdk::PhoenixTool;
use phoenix_storage_surrealdb::SurrealEngine;
use serde_json::json;
use std::sync::Arc;

use phoenix_superagent::{
    autopilot::{
        CouncilOpinion, CouncilReviewSession, CouncilRole, CouncilVerdict, GoalDecomposer,
        GoalStatus, SwarmPool, SwarmWorker,
    },
    domain::{
        model::TicketDomain,
        policy::{AcceptMode, AdmissionStrength, Policy},
        stage::{compute_ticket_stage, ReportStatus, TicketStage},
    },
    engine::{coordinator::SuperagentCoordinator, dispatch::SlotManager, eval::EvalEngine},
    evolution::{EvolutionEvaluator, FrictionSeverity, PluginScaffolder, SkillSynthesizer},
    graph::{
        dag::ExecutionDag,
        knowledge::{EntityType, KnowledgeGraphManager, VerificationStatus},
    },
    memory::{
        EpisodeOutcome, ExecutionEpisode, ProceduralRecipe, ProceduralRegistry, ProceduralStep,
        ReflectionEngine, VectorIndex, WorkingMemory,
    },
    outbox::{ChannelSender, OutboxDeliveryWorker, OutboxQueue},
    plugins::{
        catalog::UNIVERSAL_CATALOGUE,
        manifest::{PluginRuntimeType, RiskLevel},
    },
    prompts::{DiffStatus, PromptAssembler, PromptDiffEngine, PromptRole},
    storage::SuperagentRepository,
    tools::SuperagentWorkerReportTool,
};

#[test]
fn test_eight_tier_stage_priority_resolution() {
    // 1. Delivery failure wins over everything
    assert_eq!(
        compute_ticket_stage(true, true, Some(ReportStatus::Ready), true),
        TicketStage::DeliveryFailed
    );

    // 2. Attention wins over reports
    assert_eq!(
        compute_ticket_stage(false, true, Some(ReportStatus::Ready), true),
        TicketStage::AwaitingAnswer
    );

    // 3. Ready report gives AwaitingReview
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Ready), true),
        TicketStage::AwaitingReview
    );

    // 4. Blocked gives Blocked
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Blocked), true),
        TicketStage::Blocked
    );

    // 5. Failed gives Failed
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Failed), true),
        TicketStage::Failed
    );

    // 6. Inactive assignment gives Queued
    assert_eq!(
        compute_ticket_stage(false, false, None, false),
        TicketStage::Queued
    );

    // 7. Waiting report gives Idle
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Waiting), true),
        TicketStage::Idle
    );

    // 8. Default active execution gives Working
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Working), true),
        TicketStage::Working
    );
}

#[test]
fn test_admission_policy_gate() {
    let mut policy = Policy::default();
    policy
        .allowed_members
        .insert("github".into(), ["alice".to_string()].into());
    policy
        .bot_whitelist
        .insert("github".into(), ["dependabot[bot]".to_string()].into());

    // Alice mentioning agent -> Explicit
    assert_eq!(
        policy.evaluate_gate(
            "github",
            "alice",
            false,
            phoenix_superagent::domain::policy::AddressingMode::DirectMention
        ),
        AdmissionStrength::Explicit
    );

    // Bob (unlisted) mentioning agent -> Inferred (under Observe mode)
    assert_eq!(
        policy.evaluate_gate(
            "github",
            "bob",
            false,
            phoenix_superagent::domain::policy::AddressingMode::DirectMention
        ),
        AdmissionStrength::Inferred
    );

    // Bob unaddressed -> NotAdmitted
    assert_eq!(
        policy.evaluate_gate(
            "github",
            "bob",
            false,
            phoenix_superagent::domain::policy::AddressingMode::Unaddressed
        ),
        AdmissionStrength::NotAdmitted
    );

    // Dependabot -> Inferred
    assert_eq!(
        policy.evaluate_gate(
            "github",
            "dependabot[bot]",
            true,
            phoenix_superagent::domain::policy::AddressingMode::DirectMention
        ),
        AdmissionStrength::Inferred
    );
}

#[tokio::test]
async fn test_slot_manager_concurrency_and_human_reserve() {
    // 2 worker slots, 1 reserved human slot
    let slots = SlotManager::new(2, 1);

    // Allocate 2 worker slots
    assert!(slots.try_acquire_slot("t1", false).await);
    assert!(slots.try_acquire_slot("t2", false).await);

    // 3rd worker slot rejected
    assert!(!slots.try_acquire_slot("t3", false).await);

    // Human wake can use the dedicated reserved slot!
    assert!(slots.try_acquire_slot("t3", true).await);

    // 2nd human wake rejected (reserved pool capacity = 1)
    assert!(!slots.try_acquire_slot("t4", true).await);

    // Release t1
    slots.release_slot("t1").await;

    // Now t4 can acquire standard worker slot
    assert!(slots.try_acquire_slot("t4", false).await);
}

#[tokio::test]
async fn test_surrealdb_repository_lifecycle() {
    let engine = Arc::new(
        SurrealEngine::open_in_memory()
            .await
            .expect("in-memory surreal open failed"),
    );
    let repo = SuperagentRepository::new(engine);

    // 1. Initialize schema
    repo.initialize_schema().await.expect("schema init failed");

    // 2. Thread creation and deduplication
    let thread = repo
        .get_or_create_thread("github", "issue:101", Some("Fix flaky test".into()))
        .await
        .expect("thread create");
    assert_eq!(thread.external_id, "issue:101");

    // 3. Ticket creation
    let ticket = phoenix_superagent::domain::model::Ticket {
        id: "ticket-123".into(),
        short_slug: "fix-flaky".into(),
        title: "Fix Flaky Test".into(),
        domain_kind: TicketDomain::Coding,
        stage: TicketStage::Queued,
        mandate: phoenix_superagent::domain::policy::Mandate {
            policy_version: "1.0.0".into(),
            strength: AdmissionStrength::Explicit,
            authorized_scope: "issue:101".into(),
            matched_rule_ids: vec!["ci-fix".into()],
            requester_id: "alice".into(),
            source_id: "github".into(),
        },
        origin_trigger_id: "trig-1".into(),
        work_directory: "/tmp/work/fix-flaky".into(),
        channels: vec![thread.id.clone()],
        active_attention: None,
        latest_report: None,
        ended_at: None,
        end_reason: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    repo.create_ticket(&ticket)
        .await
        .expect("create ticket failed");

    let loaded = repo
        .get_ticket("ticket-123")
        .await
        .expect("get ticket")
        .expect("ticket not found");
    assert_eq!(loaded.short_slug, "fix-flaky");
    assert_eq!(loaded.stage, TicketStage::Queued);

    // 4. Subscriptions
    repo.add_subscription("ticket-123", &thread.id, false)
        .await
        .expect("subscribe failed");
    let subs = repo
        .get_subscribed_tickets_for_thread(&thread.id)
        .await
        .expect("get subs");
    assert_eq!(subs, vec!["ticket-123".to_string()]);
}

#[tokio::test]
async fn test_end_to_end_coordinator_processing() {
    let engine = Arc::new(
        SurrealEngine::open_in_memory()
            .await
            .expect("in-memory surreal"),
    );
    let repo = SuperagentRepository::new(engine);
    repo.initialize_schema().await.expect("schema");

    let temp_work = tempfile::tempdir().expect("tempdir");
    let temp_repo = tempfile::tempdir().expect("tempdir");

    // Initialize git repo for worktree
    let _ = std::process::Command::new("git")
        .current_dir(temp_repo.path())
        .args(["init"])
        .output();

    let eval = Arc::new(EvalEngine::default());
    let coordinator = Arc::new(SuperagentCoordinator::new(
        repo.clone(),
        temp_work.path(),
        temp_repo.path(),
        eval,
    ));

    // Save active policy with Alice allowed. `save_policy` deliberately
    // leaves `is_active` to the schema default (false) — see the lib test
    // fixtures, which activate explicitly — so activate it here too, or the
    // gate sees no active policy and refuses Alice as unlisted.
    let mut policy = Policy::default();
    policy
        .allowed_members
        .insert("github".into(), ["alice".to_string()].into());
    policy.accept_mode = AcceptMode::Auto;
    repo.save_policy(&policy).await.expect("save policy");
    repo.engine()
        .execute("UPDATE superagent_policy SET is_active = true;")
        .await
        .expect("activate policy");

    // Process event from Alice (Explicit request)
    let ticket_id = coordinator
        .process_event(
            "github",
            "issue:500",
            "evt:1",
            "alice",
            "Alice Smith",
            false,
            true, // addresses agent
            json!({ "comment": "Please fix this bug" }),
            Some("Bug 500".into()),
        )
        .await
        .expect("process event");

    assert!(
        ticket_id.is_some(),
        "expected ticket to be created for explicit request"
    );
    let tid = ticket_id.unwrap();

    // Verify ticket in storage
    let ticket = repo
        .get_ticket(&tid)
        .await
        .expect("get ticket")
        .expect("must exist");
    assert_eq!(ticket.stage, TicketStage::Working);

    // Test Worker Report Tool
    let report_tool = SuperagentWorkerReportTool::new(coordinator.clone());
    let report_args = json!({
        "ticket_id": tid,
        "assignment_id": "assign-1",
        "status": "ready",
        "summary": "Fix completed and tested",
        "pull_request_url": "https://github.com/org/repo/pull/42"
    });
    let out = report_tool.execute(&report_args).await;
    assert!(!out.is_error, "report tool should succeed: {}", out.content);

    // Stage should now be AwaitingReview
    let updated = repo.get_ticket(&tid).await.expect("get").expect("exists");
    assert_eq!(updated.stage, TicketStage::AwaitingReview);
}

#[tokio::test]
async fn test_outbox_exponential_backoff() {
    let engine = Arc::new(
        SurrealEngine::open_in_memory()
            .await
            .expect("in-memory surreal"),
    );
    let repo = SuperagentRepository::new(engine);
    repo.initialize_schema().await.expect("schema");

    let outbox = OutboxQueue::new(repo.clone());
    let _item_id = outbox
        .enqueue(
            Some("ticket-1".into()),
            "github",
            "issue:42",
            json!({ "body": "Hello from agent" }),
        )
        .await
        .expect("enqueue");

    // Sender that always fails
    struct FailingSender;
    #[async_trait::async_trait]
    impl ChannelSender for FailingSender {
        async fn send_message(
            &self,
            _: &str,
            _: &str,
            _: &serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            Err("network timeout 504".into())
        }
    }

    let worker = OutboxDeliveryWorker::new(repo.clone(), Arc::new(FailingSender));
    let processed = worker.process_due_entries(10).await;
    assert_eq!(processed, 1);

    // Check item updated with attempt = 1 and error
    let items = repo.fetch_due_outbox(10).await.expect("fetch");
    // Should be 0 now because next_attempt_at is moved to future!
    assert_eq!(items.len(), 0);
}

#[test]
fn test_prompt_assembler_and_diff_engine() {
    let assembler = PromptAssembler::new();
    let prompt = assembler.assemble(PromptRole::Router, &std::collections::HashMap::new(), None);
    assert!(prompt.contains("Attention Conservation"));

    // Diff engine
    let current = "Custom team instructions";
    let default = "Builtin team instructions";
    let base = "Old builtin instructions";

    let diff = PromptDiffEngine::compute_diff("team/comm", current, default, Some(base));
    assert_eq!(diff.status, DiffStatus::DefaultUpdated);
}

#[test]
fn test_strategic_goal_decomposition_and_dag() {
    let mut goal = GoalDecomposer::decompose(
        "Migrate to SurrealDB 3.x",
        "Perform full persistence layer upgrade",
        TicketDomain::Coding,
        vec![
            ("step1", "Audit queries", vec!["coding.analyze"], vec![]),
            (
                "step2",
                "Run migrations",
                vec!["coding.execute"],
                vec!["step1"],
            ),
            (
                "step3",
                "Run verification suite",
                vec!["coding.test"],
                vec!["step2"],
            ),
        ],
    );

    assert_eq!(goal.milestones.len(), 3);
    assert_eq!(goal.status, GoalStatus::Draft);

    let dag = goal.to_execution_dag();
    assert_eq!(dag.total_nodes(), 3);
    assert!(dag.dependencies.get("step2").unwrap().contains("step1"));
    assert!(dag.dependencies.get("step3").unwrap().contains("step2"));

    // Evaluate progress
    goal.milestones[0].completed = true;
    goal.milestones[1].completed = true;
    goal.milestones[2].completed = true;
    assert_eq!(goal.evaluate_progress(), GoalStatus::Achieved);
}

#[test]
fn test_multi_agent_council_deliberation() {
    let mut session = CouncilReviewSession::new(
        "task-deploy-prod",
        "Deploy v2 kernel to production cluster",
        0.75,
    );

    // Auditor 1: Security approved
    session.submit_opinion(CouncilOpinion {
        reviewer_id: "agent-sec".into(),
        role: CouncilRole::SecurityAuditor,
        verdict: CouncilVerdict::Approve,
        confidence_score: 0.9,
        critique: "No egress violations found".into(),
        conditions: vec![],
        created_at: chrono::Utc::now(),
    });

    // Auditor 2: Performance approved with conditions
    session.submit_opinion(CouncilOpinion {
        reviewer_id: "agent-perf".into(),
        role: CouncilRole::PerformanceArchitect,
        verdict: CouncilVerdict::ApproveWithConditions,
        confidence_score: 0.8,
        critique: "Memory bounds tight under peak load".into(),
        conditions: vec!["Ensure max memory limit is 512MB".into()],
        created_at: chrono::Utc::now(),
    });

    let verdict = session.evaluate_verdict();
    assert_eq!(verdict, CouncilVerdict::ApproveWithConditions);
    assert!(session.is_approved());
}

#[test]
fn test_dynamic_bounded_swarm_pool() {
    let mut pool = SwarmPool::new(5, 30);

    let worker1 = SwarmWorker::new(
        "w-1",
        "Coding Agent 1",
        vec!["coding.rust".into(), "git.worktree".into()],
    );
    let worker2 = SwarmWorker::new(
        "w-2",
        "Research Agent",
        vec!["web.search".into(), "claim.verify".into()],
    );

    pool.register_worker(worker1).expect("register w1");
    pool.register_worker(worker2).expect("register w2");

    assert_eq!(pool.total_workers(), 2);
    assert_eq!(pool.active_workers(), 0);

    // Match worker for coding
    let matched = pool
        .match_worker(&["coding.rust".into()])
        .expect("match worker");
    assert_eq!(matched.id, "w-1");

    pool.assign_task("w-1", "ticket-42").expect("assign");
    assert_eq!(pool.active_workers(), 1);

    pool.release_task("w-1");
    assert_eq!(pool.active_workers(), 0);
}

#[test]
fn test_working_memory_token_budget_spill() {
    let mut wm = WorkingMemory::new("ticket-wm-1", 100);
    wm.set_goal("Refactor parser");

    // Add lots of scratch notes to trigger spill
    for i in 0..50 {
        wm.put_scratch(
            format!("note_{i}"),
            "Detailed debugging trace line content here that consumes tokens",
        );
    }

    assert!(
        wm.needs_spill(),
        "working memory should signal spill when tokens exceed budget"
    );

    let spilled = wm.spill_entries(50);
    assert!(!spilled.is_empty(), "spilled entries should not be empty");
    assert!(wm.estimated_tokens <= 50);
}

#[test]
fn test_vector_similarity_search() {
    let mut index = VectorIndex::new();

    index.insert(
        "doc-rust",
        "Rust ownership and borrowing guarantees memory safety",
        vec![1.0, 0.0, 0.0],
        std::collections::HashMap::new(),
    );
    index.insert(
        "doc-python",
        "Python dynamic typing and GIL interpreter behavior",
        vec![0.0, 1.0, 0.0],
        std::collections::HashMap::new(),
    );

    let results = index.search(&[0.9, 0.1, 0.0], 1);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, "doc-rust");
    assert!(results[0].score > 0.85);
}

#[test]
fn test_procedural_memory_registry() {
    let mut registry = ProceduralRegistry::new();

    let mut recipe = ProceduralRecipe::new(
        "sop-git-pr",
        "Standard Pull Request Workflow",
        "Creates a feature branch, commits changes, and opens PR",
        "coding",
    );
    recipe.add_step(ProceduralStep {
        name: "Create Branch".into(),
        capability: "git.branch".into(),
        description: "git checkout -b <name>".into(),
        input_template: json!({}),
        required: true,
    });

    recipe.record_success();
    recipe.record_success();
    recipe.record_failure();

    registry.register(recipe);

    let retrieved = registry.get("sop-git-pr").expect("found");
    assert_eq!(retrieved.success_count, 2);
    assert_eq!(retrieved.failure_count, 1);
    assert!((retrieved.reliability_rate() - 0.666).abs() < 0.01);
}

#[test]
fn test_reflection_engine_post_mortem() {
    let mut episode =
        ExecutionEpisode::new("ticket-post-mortem", "coding", "Fix network retry logic");
    episode.record_step(
        Some("Calling remote service".into()),
        "http.request",
        json!({"url": "http://api.internal/endpoint"}),
        json!({"error": "ConnectionRefused"}),
        Some("ConnectionRefused: Port 8080 unreachable".into()),
        450,
    );
    episode.finish(
        EpisodeOutcome::Failed,
        "Failed to reach internal endpoint",
        vec!["Check service reachability before issuing request".into()],
    );

    let pm = ReflectionEngine::reflect(&episode);
    assert_eq!(pm.outcome, EpisodeOutcome::Failed);
    assert!(pm.root_cause.is_some());
    assert!(!pm.proposed_guidelines.is_empty());
}

#[test]
fn test_evolution_evaluator_and_synthesizer() {
    let mut evaluator = EvolutionEvaluator::new();

    // Trigger multiple friction records
    for i in 0..6 {
        evaluator.record_friction(
            "Missing tool: git.cherry_pick",
            format!("ticket-{i}"),
            "Scaffold git cherry-pick plugin",
        );
    }

    let critical = evaluator.get_critical_points();
    assert_eq!(critical.len(), 1);
    assert_eq!(critical[0].severity, FrictionSeverity::Critical);

    // Synthesize a skill to resolve this friction
    let skill = SkillSynthesizer::synthesize_skill(
        "git-cherry-pick-skill",
        "Executes isolated git cherry-pick on worktree",
        "coding",
        vec!["git.worktree".into(), "git.cli".into()],
        &[
            "Locate commit hash",
            "Check working tree clean",
            "Execute cherry-pick",
        ],
        Some(critical[0].id.clone()),
    );

    assert_eq!(skill.name, "git-cherry-pick-skill");
    assert!(skill
        .instruction_markdown
        .contains("## Workflow Instructions"));
}

#[test]
fn test_knowledge_graph_claims_and_contradictions() {
    let mut kg = KnowledgeGraphManager::new();

    let entity_id = kg.add_entity(
        "Project Phoenix",
        EntityType::System,
        "Autonomous Agent System",
    );

    // Source A asserts release year 2026
    let _claim1_id = kg.add_claim(
        &entity_id,
        "release_year",
        "2026",
        0.95,
        "https://docs.phoenix.io",
        "Official Docs",
    );

    // Source B agrees
    let claim2_id = kg.add_claim(
        &entity_id,
        "release_year",
        "2026",
        0.90,
        "https://github.com/phoenix",
        "GitHub Repo",
    );
    let c2 = kg.get_claim(&claim2_id).unwrap();
    assert_eq!(c2.status, VerificationStatus::Verified);

    // Source C contradicts!
    let claim3_id = kg.add_claim(
        &entity_id,
        "release_year",
        "2024",
        0.80,
        "https://legacy.blog",
        "Outdated Blog",
    );
    let c3 = kg.get_claim(&claim3_id).unwrap();
    assert_eq!(c3.status, VerificationStatus::Contradicted);
    assert!(c3.contradiction_notes.is_some());

    assert_eq!(kg.total_entities(), 1);
    assert_eq!(kg.total_claims(), 3);
}

#[test]
fn test_execution_dag_cycle_detection() {
    let mut dag = ExecutionDag::new("dag-cycle-test");

    dag.add_node("A", "Task A", "cap.a");
    dag.add_node("B", "Task B", "cap.b");
    dag.add_node("C", "Task C", "cap.c");

    dag.add_dependency("A", "B").expect("A -> B");
    dag.add_dependency("B", "C").expect("B -> C");

    // Attempting C -> A forms a cycle and must be rejected!
    let res = dag.add_dependency("C", "A");
    assert!(
        res.is_err(),
        "Cycle C -> A must be rejected by cycle detector"
    );

    let ready = dag.get_ready_nodes();
    assert_eq!(ready, vec!["A"]);
}

#[test]
fn test_universal_catalogue_and_plugin_scaffolder() {
    // Check catalogue contains all major families
    assert!(UNIVERSAL_CATALOGUE.len() >= 10);
    assert!(UNIVERSAL_CATALOGUE
        .iter()
        .any(|c| c.id == "phoenix.research.web_search"));
    assert!(UNIVERSAL_CATALOGUE
        .iter()
        .any(|c| c.id == "phoenix.browser.session"));

    // Scaffold a new plugin manifest
    let manifest = PluginScaffolder::scaffold_manifest(
        "phoenix.data.duckdb",
        "DuckDB Analytics Engine",
        "Local vectorized SQL analytics over parquet and CSV files",
        "data_analytics",
        PluginRuntimeType::Wasm,
        vec![("data.sql_query", "Run analytical SQL query", RiskLevel::Low)],
    );

    assert_eq!(manifest.metadata.name, "DuckDB Analytics Engine");
    assert_eq!(manifest.spec.category, "data_analytics");
    assert_eq!(manifest.spec.capabilities.len(), 1);

    let template = PluginScaffolder::scaffold_rust_wasm_template("phoenix.data.duckdb");
    assert!(template.contains("#[phoenix_plugin]"));
}
