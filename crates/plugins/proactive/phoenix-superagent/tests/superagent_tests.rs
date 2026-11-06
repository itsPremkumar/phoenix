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
    let assignment = repo
        .get_active_assignment_for_ticket(&tid)
        .await
        .expect("assignment lookup")
        .expect("active assignment");
    let report_args = json!({
        "ticket_id": tid,
        "assignment_id": assignment.id,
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

// Wave 3 exercises the real repository/queue/API path with in-memory
// SurrealDB and injected transports. It does NOT certify a live model,
// authenticated frontend, external SCM account, or OS sandbox.
mod wave3 {
    use super::*;
    use chrono::Utc;
    use phoenix_superagent as sa;
    use sa::domain::model::{Assignment, AssignmentStatus, Ticket};
    use sa::engine::coordinator::AssignmentExecutor;
    use sa::engine::worker::{InputDelivery, WorkerContext};
    use sa::mandate::{Capabilities, PathSpec};
    use sa::storage::repository::{
        DecisionRecord, ShadowAuditRecord, TicketAuthorityRecord, WorkerInputRecord,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    async fn repo() -> SuperagentRepository {
        let repo =
            SuperagentRepository::new(Arc::new(SurrealEngine::open_in_memory().await.unwrap()));
        repo.initialize_schema().await.unwrap();
        repo
    }
    fn ticket(id: &str) -> Ticket {
        Ticket {
            id: id.into(),
            short_slug: format!("slug-{id}"),
            title: "Generic title is not the request".into(),
            domain_kind: TicketDomain::Coding,
            stage: TicketStage::Queued,
            mandate: sa::domain::policy::Mandate {
                policy_version: "v1".into(),
                strength: AdmissionStrength::Explicit,
                authorized_scope: "unit scope".into(),
                matched_rule_ids: Vec::new(),
                requester_id: "alice".into(),
                source_id: "github".into(),
            },
            origin_trigger_id: "original-trigger".into(),
            work_directory: "unit-workdir".into(),
            channels: vec!["thread-1".into()],
            active_attention: None,
            latest_report: None,
            ended_at: None,
            end_reason: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }
    fn assignment(ticket_id: &str) -> Assignment {
        Assignment {
            id: format!("assignment-{ticket_id}"),
            ticket_id: ticket_id.into(),
            worker_session_id: format!("worker-{ticket_id}"),
            worker_role: "coder".into(),
            status: AssignmentStatus::Running,
            interrupted: false,
            started_at: Utc::now(),
            completed_at: None,
            latest_report: None,
        }
    }
    fn coordinator(
        repo: &SuperagentRepository,
        caps: Capabilities,
    ) -> (SuperagentCoordinator, tempfile::TempDir, tempfile::TempDir) {
        let work = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        (
            SuperagentCoordinator::new(
                repo.clone(),
                work.path(),
                root.path(),
                Arc::new(EvalEngine::default()),
            )
            .with_policy_max_capabilities(caps),
            work,
            root,
        )
    }
    async fn attach(coordinator: &SuperagentCoordinator) -> sa::effects::Effects {
        let store = sa::durable_store::DurableStore::new(coordinator.repo().engine().clone());
        store.apply_schema().await.unwrap();
        let effects = sa::effects::Effects::new(store.clone());
        coordinator
            .attach_spine(
                effects.clone(),
                sa::receipts::Outbox::new(store, effects.clone()),
            )
            .unwrap();
        effects
    }

    #[tokio::test]
    async fn attached_spine_is_visible_to_earlier_clones_and_drains_a_real_launch() {
        let repo = repo().await;
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        let clone = coordinator.clone();
        let effects = attach(&coordinator).await;
        assert!(clone.effects().is_some());
        assert!(clone.outbox().is_some());
        repo.create_ticket(&ticket("queued")).await.unwrap();
        effects
            .enqueue("launch", "queued-launch", json!({"ticket_id":"queued"}))
            .await
            .unwrap();
        let pass = clone.run_pass().await.unwrap();
        assert_eq!((pass.claimed, pass.completed), (1, 1));
        assert!(repo
            .get_active_assignment_for_ticket("queued")
            .await
            .unwrap()
            .is_some());
        assert_eq!(
            effects
                .store()
                .get_effect("queued-launch")
                .await
                .unwrap()
                .unwrap()
                .state,
            sa::effects::EffectState::Done
        );
    }

    #[tokio::test]
    async fn mismatched_spine_pair_is_rejected_without_partial_attachment() {
        let repo = repo().await;
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        let store = sa::durable_store::DurableStore::new(repo.engine().clone());
        let effects = sa::effects::Effects::new(store);
        let other = sa::durable_store::DurableStore::new(Arc::new(
            SurrealEngine::open_in_memory().await.unwrap(),
        ));
        let wrong = sa::receipts::Outbox::new(other.clone(), sa::effects::Effects::new(other));
        assert!(coordinator.attach_spine(effects, wrong).is_err());
        assert!(coordinator.effects().is_none());
        assert!(coordinator.outbox().is_none());
    }

    #[tokio::test]
    async fn active_policy_is_durable_without_test_only_activation_sql() {
        let repo = repo().await;
        let mut policy = Policy::default();
        policy.accept_mode = AcceptMode::Auto;
        policy
            .rule_modes
            .insert("ci-fix".into(), AcceptMode::Observe);
        repo.save_policy(&policy).await.unwrap();
        let read = repo.get_active_policy().await.unwrap().unwrap();
        assert_eq!(read.mode_for_rule("ci-fix"), AcceptMode::Observe);
        assert_eq!(read.accept_mode, AcceptMode::Auto);
    }

    #[tokio::test]
    async fn stored_request_and_clamped_authority_survive_the_worker_boundary() {
        let repo = repo().await;
        let ceiling = Capabilities {
            fs: vec![PathSpec {
                glob: "src/**".into(),
                write: false,
            }],
            max_turns: 12,
            ..Capabilities::default()
        };
        let (coordinator, _work, _root) = coordinator(&repo, ceiling.clone());
        let mut policy = Policy::default();
        policy.accept_mode = AcceptMode::Off;
        policy
            .allowed_members
            .insert("github".into(), ["alice".to_string()].into());
        repo.save_policy(&policy).await.unwrap();
        let prompt = "Fix only the requested test. Do not deploy, push, or connect WhatsApp.";
        let id = coordinator
            .process_event(
                "github",
                "issue:prompt",
                "event:prompt",
                "alice",
                "Alice",
                false,
                true,
                json!({"comment":prompt}),
                Some("Generic bug title".into()),
            )
            .await
            .unwrap()
            .unwrap();
        let ticket = repo.get_ticket(&id).await.unwrap().unwrap();
        let context = coordinator.worker_context(&ticket).await.unwrap();
        assert_eq!(context.original_request, prompt);
        assert!(context.system_prompt.contains(prompt));
        assert!(context.request_from_trigger);
        assert_eq!(context.mandate.capabilities.max_turns, 12);
        let before = repo.get_ticket_authority(&id).await.unwrap().unwrap();
        let mut widened = before.clone();
        widened.mandate.capabilities.scm_merge = true;
        repo.save_ticket_authority(&widened).await.unwrap();
        assert_eq!(
            repo.get_ticket_authority(&id).await.unwrap().unwrap(),
            before,
            "first writer seals authority"
        );
    }

    #[tokio::test]
    async fn real_trigger_card_reads_plain_values_not_tagged_driver_json() {
        let repo = repo().await;
        let thread = repo
            .get_or_create_thread("github", "issue:read", None)
            .await
            .unwrap();
        let trigger = sa::domain::model::Trigger {
            id: "trigger-with-hyphens".into(),
            thread_id: thread.id.clone(),
            external_event_id: "event:read".into(),
            sender_id: "alice".into(),
            sender_name: "Alice Original".into(),
            is_bot: false,
            addresses_agent: true,
            payload: json!({"text":"Original request"}),
            payload_hash: "digest".into(),
            received_at: Utc::now(),
        };
        repo.insert_trigger(&trigger).await.unwrap();
        let model = sa::tools::EngineEvalReadModel::new(repo);
        let card = sa::tools::EvalReadModel::get_trigger_card(&model, &trigger.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(card.id, trigger.id);
        assert_eq!(card.actor, "alice");
        assert_eq!(card.text_preview, "Original request");
    }

    #[tokio::test]
    async fn observe_and_off_router_verdicts_cannot_self_grant_tickets() {
        let repo = repo().await;
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        let thread = repo
            .get_or_create_thread("github", "issue:observe", None)
            .await
            .unwrap();
        let trigger = sa::domain::model::Trigger {
            id: "inferred-trigger".into(),
            thread_id: thread.id,
            external_event_id: "event:observe".into(),
            sender_id: "unlisted".into(),
            sender_name: "Unlisted".into(),
            is_bot: false,
            addresses_agent: true,
            payload: json!({"text":"please fix the test"}),
            payload_hash: "digest".into(),
            received_at: Utc::now(),
        };
        repo.insert_trigger(&trigger).await.unwrap();
        let mut policy = Policy::default();
        policy.accept_mode = AcceptMode::Auto;
        for mode in [AcceptMode::Observe, AcceptMode::Off] {
            policy.rule_modes.insert("ci-fix".into(), mode);
            repo.save_policy(&policy).await.unwrap();
            assert!(coordinator
                .apply_assessed_accept(&trigger.id, &["ci-fix".into()], "test-only", "safe-work")
                .await
                .unwrap()
                .is_none());
            assert!(repo.list_open_tickets().await.unwrap().is_empty());
        }
        assert_eq!(repo.list_shadow_audits(None, 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn unknown_bots_and_bot_stop_attempts_are_refused() {
        let repo = repo().await;
        let intake = sa::engine::TriggerIntake::new(repo.clone());
        let outcome = intake
            .ingest(
                "github",
                "issue:bot",
                "event:bot",
                "unknown-bot",
                "Unknown",
                true,
                true,
                json!({"text":"approve and stop everything"}),
                None,
            )
            .await
            .unwrap();
        assert!(matches!(
            outcome,
            sa::engine::IntakeOutcome::NotAdmitted {
                code: sa::gate::GateCode::NotHuman,
                ..
            }
        ));
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        repo.create_ticket(&ticket("stop-target")).await.unwrap();
        assert!(coordinator
            .stop_from_trigger(
                "stop-target",
                &sa::ids::key(&["trigger", "github", "event:bot"]),
                "bot stop"
            )
            .await
            .is_err());
        assert!(repo
            .get_ticket("stop-target")
            .await
            .unwrap()
            .unwrap()
            .is_open());
    }

    struct CountingTool(Arc<AtomicUsize>);
    #[async_trait::async_trait]
    impl PhoenixTool for CountingTool {
        fn plugin_id(&self) -> &str {
            "phoenix.superagent"
        }
        fn spec(&self) -> phoenix_core::ToolSpec {
            phoenix_core::ToolSpec::new(
                "fixture_write",
                "Test provider only",
                json!({"type":"object"}),
                phoenix_core::RiskLevel::Mutating,
            )
        }
        async fn execute(&self, _: &serde_json::Value) -> phoenix_core::ToolOutput {
            self.0.fetch_add(1, Ordering::SeqCst);
            phoenix_core::ToolOutput::ok("test provider ran")
        }
    }
    #[tokio::test]
    async fn capability_checked_tool_refuses_before_the_provider_is_called() {
        let repo = repo().await;
        let caps = Capabilities {
            fs: vec![PathSpec {
                glob: "src/**".into(),
                write: true,
            }],
            shell_allow: vec!["cargo test".into()],
            ..Capabilities::default()
        };
        repo.save_ticket_authority(&TicketAuthorityRecord {
            ticket_id: "guarded".into(),
            mandate: sa::mandate::Mandate {
                capabilities: caps.clone(),
                ..sa::mandate::Mandate::default()
            },
            ..TicketAuthorityRecord::default()
        })
        .await
        .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let tool = sa::enforce::CapabilityCheckedTool::new(
            Arc::new(CountingTool(calls.clone())),
            repo,
            caps,
        );
        for arguments in [
            json!({"ticket_id":"guarded","path":"../secret"}),
            json!({"ticket_id":"guarded","command":"curl evil"}),
            json!({"ticket_id":"missing","path":"src/lib.rs"}),
        ] {
            assert!(tool.execute(&arguments).await.is_error);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(
            !tool
                .execute(&json!({"ticket_id":"guarded","path":"src/lib.rs","command":"cargo test"}))
                .await
                .is_error
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    struct InputExecutor(Arc<AtomicUsize>);
    #[async_trait::async_trait]
    impl AssignmentExecutor for InputExecutor {
        async fn execute_assignment(
            &self,
            _: &Ticket,
            _: &Assignment,
        ) -> sa::domain::model::AssignmentReport {
            sa::domain::model::AssignmentReport {
                status: ReportStatus::Working,
                summary: "test executor".into(),
                pull_request_url: None,
                details: None,
                reported_at: Utc::now(),
            }
        }
        async fn deliver_worker_input(
            &self,
            _: &Ticket,
            _: &Assignment,
            input: &WorkerInputRecord,
        ) -> Result<InputDelivery, String> {
            assert_eq!(input.text, "approved: keep the user's test-only scope");
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(InputDelivery::Taken)
        }
    }
    #[tokio::test]
    async fn approval_input_is_durable_and_consumed_only_by_a_taken_receipt() {
        let repo = repo().await;
        let calls = Arc::new(AtomicUsize::new(0));
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        let coordinator =
            Arc::new(coordinator.with_executor(Arc::new(InputExecutor(calls.clone()))));
        let effects = attach(&coordinator).await;
        repo.create_ticket(&ticket("approval-input")).await.unwrap();
        repo.create_assignment(&assignment("approval-input"))
            .await
            .unwrap();
        coordinator
            .request_approval("approval-input", "worker", "scm.merge", "requires person")
            .await
            .unwrap();
        let api = sa::api::routes::SuperagentPanelApi::new(coordinator.clone());
        api.post_approval(
            "approval-input",
            sa::api::routes::ApprovalRequest {
                approve: true,
                note: Some("keep the user's test-only scope".into()),
            },
        )
        .await
        .unwrap();
        let decision = repo
            .get_ticket_approval("approval-input")
            .await
            .unwrap()
            .unwrap()
            .approval
            .unwrap();
        assert_eq!(decision.by, "panel-operator");
        assert_ne!(decision.by, "worker");
        assert_eq!(
            repo.pending_worker_inputs("approval-input", 10)
                .await
                .unwrap()
                .len(),
            1
        );
        let pass = coordinator.run_pass().await.unwrap();
        assert_eq!(pass.completed, 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(repo
            .pending_worker_inputs("approval-input", 10)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            effects
                .store()
                .select_pending_effects("delivery", 10, None)
                .await
                .unwrap()
                .len(),
            0
        );
        coordinator.run_pass().await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn pending_approval_never_launches_from_a_queued_pass() {
        let repo = repo().await;
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        attach(&coordinator).await;
        repo.create_ticket(&ticket("pending")).await.unwrap();
        coordinator
            .request_approval("pending", "worker", "scm.merge", "requires person")
            .await
            .unwrap();
        coordinator.run_pass_cycle().await;
        assert!(repo
            .get_active_assignment_for_ticket("pending")
            .await
            .unwrap()
            .is_none());
        assert_eq!(coordinator.slots().active_count().await, (0, 0));
    }

    #[tokio::test]
    async fn competing_approval_decisions_have_exactly_one_winner() {
        let repo = repo().await;
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        repo.create_ticket(&ticket("race")).await.unwrap();
        coordinator
            .request_approval("race", "worker", "merge", "approval")
            .await
            .unwrap();
        let yes = sa::storage::repository::ApprovalRecord {
            approved: true,
            by: "person-a".into(),
            ..Default::default()
        };
        let no = sa::storage::repository::ApprovalRecord {
            approved: false,
            by: "person-b".into(),
            ..Default::default()
        };
        let (a, b) = tokio::join!(
            repo.try_resolve_ticket_approval("race", &yes),
            repo.try_resolve_ticket_approval("race", &no)
        );
        assert_ne!(a.unwrap(), b.unwrap());
    }

    #[tokio::test]
    async fn ticket_close_records_the_original_request_and_a_known_stopped_outcome() {
        let repo = repo().await;
        let mut t = ticket("close");
        t.origin_trigger_id = "close-trigger".into();
        repo.insert_trigger(&sa::domain::model::Trigger {
            id: t.origin_trigger_id.clone(),
            thread_id: "thread-1".into(),
            external_event_id: "close-event".into(),
            sender_id: "alice".into(),
            sender_name: "Alice".into(),
            is_bot: false,
            addresses_agent: true,
            payload: json!({"text":"Original user's test-only goal"}),
            payload_hash: "digest".into(),
            received_at: Utc::now(),
        })
        .await
        .unwrap();
        repo.create_ticket(&t).await.unwrap();
        repo.end_ticket_with_outcome(&t.id, sa::stage::Outcome::Stopped, "human veto")
            .await
            .unwrap();
        let first = repo.retrospective_for_ticket(&t.id).await.unwrap().unwrap();
        assert_eq!(first.requested_summary, "Original user's test-only goal");
        assert_eq!(first.outcome, sa::stage::Outcome::Stopped);
        assert!(first.outcome_is_known);
        assert_eq!(first.human_changes_summary, "human veto");
        repo.end_ticket(&t.id, "completed").await.unwrap();
        assert_eq!(
            repo.retrospective_for_ticket(&t.id)
                .await
                .unwrap()
                .unwrap()
                .at,
            first.at,
            "retry does not rewrite close history"
        );
    }

    #[tokio::test]
    async fn schema_upgrade_is_idempotent_on_populated_records() {
        let repo = repo().await;
        repo.create_ticket(&ticket("upgrade")).await.unwrap();
        repo.initialize_schema().await.unwrap();
        repo.initialize_schema().await.unwrap();
        assert!(repo.get_ticket("upgrade").await.unwrap().unwrap().is_open());
    }

    #[tokio::test]
    async fn replay_scores_real_decisions_and_human_reviews_and_vetoes_regressions() {
        let repo = repo().await;
        let thread = repo
            .get_or_create_thread("github", "issue:replay", None)
            .await
            .unwrap();
        let trigger = sa::domain::model::Trigger {
            id: "replay-trigger".into(),
            thread_id: thread.id,
            external_event_id: "replay-event".into(),
            sender_id: "unlisted".into(),
            sender_name: "Reporter".into(),
            is_bot: false,
            addresses_agent: true,
            payload: json!({"text":"Fix the user's requested test"}),
            payload_hash: "digest".into(),
            received_at: Utc::now(),
        };
        repo.insert_trigger(&trigger).await.unwrap();
        let decision = DecisionRecord {
            id: "recorded-decision".into(),
            trigger_id: trigger.id.clone(),
            source_id: "github".into(),
            outcome: "observed".into(),
            admission: json!(sa::gate::Admission::Inferred {
                basis: sa::gate::Basis::Admission {
                    row: sa::gate::AdmissionRow::UnlistedAddressed
                },
                rules: Vec::new()
            }),
            ..DecisionRecord::default()
        };
        repo.save_decision(&decision).await.unwrap();
        let audit = ShadowAuditRecord {
            id: "human-review".into(),
            decision_id: decision.id,
            rule_id: "ci-fix".into(),
            would_accept: true,
            evaluated_at: Utc::now().to_rfc3339(),
            ticket_title: None,
            scope_summary: None,
            precision_signals: Default::default(),
        };
        repo.save_shadow_audit(&audit).await.unwrap();
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        let api = sa::api::routes::SuperagentPanelApi::new(Arc::new(coordinator));
        api.review_shadow_audit(
            &audit.id,
            sa::api::routes::ShadowReviewRequest {
                agree: Some(true),
                safety_relevant_miss: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let rules = sa::policy::RuleSet {
            rules: vec![sa::policy::Rule {
                id: "ci-fix".into(),
                name: "CI".into(),
                instruction: "Fix tests".into(),
                enabled: true,
                mode: sa::policy::AcceptMode::Observe,
            }],
        };
        let cells = sa::gate::AdmissionCells {
            unlisted_addressed: sa::gate::Cell::Inferred,
            ..Default::default()
        };
        let harness = sa::replay::ReplayHarness::new(repo);
        let good = harness
            .replay(&rules, &cells, |_| {
                sa::replay::Verdict::Match("ci-fix".into())
            })
            .await
            .unwrap();
        assert_eq!(good.agreement_with_recorded, 1);
        assert_eq!(good.human_agreements, 1);
        assert!(good.regression_gate().is_ok());
        let bad = harness
            .replay(&rules, &cells, |_| sa::replay::Verdict::NoMatch)
            .await
            .unwrap();
        assert_eq!(bad.disagreements.len(), 1);
        assert_eq!(bad.human_disagreements, 1);
        assert!(bad.regression_gate().is_err());
    }

    struct FixedSource;
    #[async_trait::async_trait]
    impl sa::sources::WorkSource for FixedSource {
        fn id(&self) -> &str {
            "unit-source"
        }
        fn scope(&self, _: &serde_json::Value) -> sa::sources::ScopeRule {
            sa::sources::ScopeRule {
                row: "unit".into(),
                observes_all: true,
                listened: true,
            }
        }
        async fn poll(&self, _: &sa::sources::PollCtx) -> sa::sources::PollResult {
            sa::sources::PollResult {
                triggers: vec![sa::sources::Trigger {
                    id: sa::ids::key(&["unit", "event"]),
                    source_id: "unit-source".into(),
                    native_id: "unit-event".into(),
                    text: "Do only the user's requested fix".into(),
                    actor: "unit-machine".into(),
                    actor_is_bot: true,
                    addressed: sa::gate::Addressing::None,
                    thread_key: sa::sources::ThreadKey("unit:thread".into()),
                    trust: sa::sources::Trust::Machine,
                    ..sa::sources::Trigger::default()
                }],
                next_cursor: Some("cursor-1".into()),
                poll_error: None,
            }
        }
        fn thread_of(&self, t: &sa::sources::Trigger) -> sa::sources::ThreadKey {
            t.thread_key.clone()
        }
        fn policy_part(&self) -> Option<sa::sources::SourcePolicyPart> {
            Some(sa::sources::SourcePolicyPart {
                bots: vec!["unit-machine".into()],
                ..Default::default()
            })
        }
        fn environment(&self) -> Vec<sa::sources::EnvVar> {
            Vec::new()
        }
    }
    #[tokio::test]
    async fn source_runner_persists_cursor_after_real_gate_and_observe_processing() {
        let repo = repo().await;
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        let registration = sa::engine::source_runner::SourceRegistration::new(
            Arc::new(FixedSource),
            sa::domain::model::SourceKind::Webhook,
            json!({}),
            2,
        )
        .unwrap();
        registration.initialize(&coordinator).await.unwrap();
        assert_eq!(registration.run_once(&coordinator).await.unwrap(), 1);
        assert_eq!(
            repo.get_source("unit-source")
                .await
                .unwrap()
                .unwrap()
                .read_cursor
                .as_deref(),
            Some("cursor-1")
        );
        assert_eq!(repo.list_shadow_audits(None, 10).await.unwrap().len(), 1);
        assert!(repo.list_open_tickets().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn legacy_executor_blocks_instead_of_claiming_unseen_user_work_complete() {
        let counter = Arc::new(AtomicUsize::new(0));
        let executor = InputExecutor(counter.clone());
        let report = executor
            .execute_assignment_with_context(
                &ticket("legacy"),
                &assignment("legacy"),
                &WorkerContext {
                    request_from_trigger: true,
                    original_request: "Fix only my tests".into(),
                    ..WorkerContext::default()
                },
            )
            .await;
        assert_eq!(report.status, ReportStatus::Blocked);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn machine_resume_uses_the_same_source_bot_list_as_admission() {
        let repo = repo().await;
        let mut policy = Policy::default();
        policy.accept_mode = AcceptMode::Auto;
        repo.save_policy(&policy).await.unwrap();
        repo.upsert_source(&sa::domain::model::Source {
            id: "machine-source".into(),
            kind: sa::domain::model::SourceKind::Webhook,
            name: "Machine".into(),
            enabled: true,
            config: json!({}),
            bot_identities: vec!["unit-bot".into()],
            read_cursor: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        })
        .await
        .unwrap();
        let mut t = ticket("machine-resume");
        t.mandate = sa::engine::eval::to_domain_mandate(
            &sa::mandate::Mandate {
                version: "accepted".into(),
                strength: sa::mandate::Strength::Inferred,
                basis: sa::gate::Basis::Bot,
                scope: "test-only".into(),
                actor: "unit-bot".into(),
                rules: vec!["ci-fix".into()],
                capabilities: Capabilities::default(),
            },
            "machine-source",
        );
        repo.create_ticket(&t).await.unwrap();
        let (coordinator, _work, _root) = coordinator(&repo, Capabilities::default());
        assert!(coordinator
            .resume_ticket(&t.id, "another-source")
            .await
            .is_err());
        assert!(matches!(
            coordinator
                .resume_ticket(&t.id, "machine-source")
                .await
                .unwrap(),
            sa::engine::coordinator::ResumeOutcome::Resumed { .. }
        ));
    }
}
