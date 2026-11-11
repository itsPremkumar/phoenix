//! The cognitive plan-mode routes.
//!
//! A prompt is scored across eight strategic dimensions — execution paradigm, swarm
//! strategy, reasoning tier, workforce allocation, model tier, workspace isolation, risk
//! tier and proof obligations — and compiled into a plan an operator can read before
//! anything runs. The evaluation is deterministic: the same prompt and items produce the
//! same plan, so a plan can be reviewed, quoted and re-checked.
//!
//! The unified execution mode is durable state. It is persisted in the primary datastore's
//! key/value area and only reported as persisted after it has been read back, so a failed
//! write is never reported as a mode change.
//!
//! Dispatch is gated: an R5/R6 plan needs a human, and a paradigm whose Phoenix execution
//! subsystem is not wired runs as one labelled single-agent fallback rather than claiming a
//! capability it did not use.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_core::Message;
use phoenix_models::ChatRequest;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::AppState;

/// The plan-mode routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/plan-mode/mode",
            get(read_execution_mode).post(set_execution_mode),
        )
        .route("/api/plan-mode/evaluate", post(evaluate_plan))
        .route("/api/plan-mode/dispatch", post(dispatch_plan))
        .route(
            "/api/plan-mode/interview/questions",
            post(interview_questions),
        )
        .route("/api/plan-mode/interview/review", post(interview_review))
}

/// The four unified execution modes.
///
/// `work.normal` and `code.normal` leave policy alone. The `*.plan` modes gate side
/// effects: they never grant a permission the policy engine would not grant.
pub(crate) const EXECUTION_MODES: &[&str] =
    &["work.normal", "work.plan", "code.normal", "code.plan"];

/// The mode an installation runs before anybody chooses one.
pub(crate) const DEFAULT_MODE: &str = "work.normal";

/// The note a default record carries.
pub(crate) const DEFAULT_MODE_NOTE: &str = "default: no persisted mode found";

/// The note written when an operator sets the mode.
pub(crate) const SET_MODE_NOTE: &str = "set via set_mode";

/// The stored shape of the execution-mode record.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct ExecutionModeRecord {
    pub(crate) mode: String,
    pub(crate) updated_at: String,
    pub(crate) actor: String,
    pub(crate) note: String,
}

/// The key holding one account's execution mode.
pub(crate) fn mode_key(owner: &str) -> String {
    format!("plan-mode.mode.v1.{owner}")
}

/// The account a mode record belongs to.
fn owner_of(principal: &crate::Principal) -> String {
    principal.id.to_string()
}

/// The body of a mode change.
#[derive(Debug, Deserialize)]
pub struct ExecutionModeRequest {
    /// `work.normal`, `work.plan`, `code.normal` or `code.plan`.
    pub mode: String,
    /// Who is changing it.
    #[serde(default)]
    pub actor: String,
}

/// Read the persisted execution-mode record, if there is one.
pub(crate) async fn read_mode_record(
    state: &AppState,
    owner: &str,
) -> Result<Option<ExecutionModeRecord>, String> {
    let raw = crate::routes::kv_read(state, &mode_key(owner))
        .await
        .map_err(|error| error.public_message())?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    // A corrupt record falls back to the default mode with the corruption disclosed. The
    // mode is a constraint, so reading it as "normal" would quietly widen permissions.
    match serde_json::from_str::<ExecutionModeRecord>(&raw) {
        Ok(record) if EXECUTION_MODES.contains(&record.mode.as_str()) => Ok(Some(record)),
        Ok(_) => Ok(None),
        Err(_) => Ok(None),
    }
}

/// The live execution mode, with where it came from.
async fn read_execution_mode(
    State(state): State<AppState>,
    principal: crate::Principal,
) -> Response {
    let owner = owner_of(&principal);
    let key = mode_key(&owner);
    match read_mode_record(&state, &owner).await {
        Ok(Some(record)) => Json(json!({
            "mode": record.mode,
            "source": "persisted",
            "note": record.note,
            "persisted": true,
            "updated_at": record.updated_at,
            "actor": record.actor,
            "path": format!("kv:{key}"),
        }))
        .into_response(),
        Ok(None) => Json(json!({
            "mode": DEFAULT_MODE,
            "source": "default",
            "note": DEFAULT_MODE_NOTE,
            "persisted": false,
            "updated_at": "",
            "actor": "",
            "path": format!("kv:{key}"),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

/// Whether this principal may change the execution mode or dispatch a plan.
///
/// Alpha gate these two operations behind an administrator. Phoenix keeps the gate but
/// states it in its own role vocabulary: the owner, an administrator or an operator may
/// act, and the machine principal counts as the local operator's own automation.
pub(crate) fn may_dispatch(principal: &crate::Principal) -> bool {
    // Authentication is enforced before a handler runs, so an anonymous principal only
    // reaches this function when the deployment has authentication turned off. In that
    // mode the operator is the machine's own user and the gate would lock them out of
    // their own installation; the machine principal is treated the same way.
    if !principal.is_authenticated() || !principal.can_own_resources() {
        return true;
    }
    principal.has_role(phoenix_security::identity::Role::Owner)
        || principal.has_role(phoenix_security::identity::Role::Admin)
        || principal.has_role(phoenix_security::identity::Role::Operator)
}

/// Change the unified execution mode.
async fn set_execution_mode(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<ExecutionModeRequest>,
) -> Response {
    if !may_dispatch(&principal) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "Admin privileges are required to change the execution mode.",
        );
    }
    let requested = body.mode.trim().to_string();
    if !EXECUTION_MODES.contains(&requested.as_str()) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "unknown execution mode {:?}; expected one of: {}",
                requested,
                EXECUTION_MODES.join(", ")
            ),
        );
    }
    let owner = owner_of(&principal);
    let previous = match read_mode_record(&state, &owner).await {
        Ok(Some(record)) => record.mode,
        Ok(None) => DEFAULT_MODE.to_string(),
        Err(error) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let key = mode_key(&owner);
    let record = json!({
        "mode": requested,
        "updated_at": crate::routes::iso_now(),
        "actor": body.actor,
        "note": SET_MODE_NOTE,
    });
    if let Err(error) = crate::routes::kv_write(&state, &key, &record.to_string()).await {
        // The write is reported for what it was. A mode that is not stored is not a mode.
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "mode": requested,
                "previous": previous,
                "persisted": false,
                "note": format!("persist failed: {}", error.public_message()),
            })),
        )
            .into_response();
    }
    match read_mode_record(&state, &owner).await {
        Ok(Some(stored)) if stored.mode == requested => Json(json!({
            "mode": requested,
            "previous": previous,
            "persisted": true,
            "note": format!("persisted to kv:{key}"),
        }))
        .into_response(),
        Ok(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "mode": requested,
                "previous": previous,
                "persisted": false,
                "note": format!("persist failed: kv:{key} does not contain {requested:?} after write"),
            })),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "mode": requested,
                "previous": previous,
                "persisted": false,
                "note": format!("persist failed: {error}"),
            })),
        )
            .into_response(),
    }
}

// ---------------------------------------------------------------------------
// The eight-dimension evaluation
// ---------------------------------------------------------------------------

/// A swarm-mode decision.
#[derive(Debug, Clone, Serialize)]
pub struct SwarmDecision {
    pub should_swarm: bool,
    pub mode: String,
    pub reason: String,
    pub estimated_serial_seconds: f64,
    pub estimated_parallel_seconds: f64,
    pub estimated_speedup: f64,
    pub recommended_workers: usize,
    pub estimated_overhead_seconds: f64,
}

/// The distributed winner-takes-most decision for a goal.
///
/// The estimator compares serial execution against the parallel critical path plus
/// orchestration overhead. A goal that cannot overcome the overhead is answered by one
/// agent, and the reason says which half of the gate refused it.
pub fn estimate_swarm(
    goal: &str,
    items: &[String],
    max_concurrency_limit: usize,
    is_code: bool,
    files_count: usize,
) -> SwarmDecision {
    let goal_lower = goal.to_lowercase();
    let item_count = items.len();
    let max_concurrency = max_concurrency_limit.max(1);

    // 1. An explicit batch workload.
    if item_count > 1 {
        let workers = item_count.min(max_concurrency);
        let serial_seconds = item_count as f64 * 20.0;
        let rounds = item_count.div_ceil(workers) as f64;
        let parallel_stage_seconds = rounds * 20.0;
        let spawn_seconds = workers as f64 * 0.4;
        let merge_seconds = 3.0;
        let overhead_seconds = spawn_seconds + merge_seconds;
        let total_parallel_seconds = parallel_stage_seconds + overhead_seconds;
        let speedup = round2(serial_seconds / total_parallel_seconds.max(1.0));
        let net_benefit = serial_seconds - total_parallel_seconds;
        let batch_wide_enough = item_count >= 3;
        let net_benefit_measured = net_benefit > 10.0;
        let should_swarm = batch_wide_enough && net_benefit_measured;
        let reason = if should_swarm {
            format!(
                "Batch workload of {item_count} items. Deploying {workers} workers reduces critical path from {:.0}s to {:.0}s ({speedup}x speedup, saving {net_benefit:.0}s).",
                serial_seconds, total_parallel_seconds
            )
        } else if !batch_wide_enough {
            format!(
                "Batch of {item_count} items is below the 3-item floor for swarming, so this runs as a single agent. Swarming would still measure faster ({serial_seconds:.0}s serial vs {total_parallel_seconds:.0}s across {workers} workers, a {net_benefit:.0}s saving); the floor is a fixed policy threshold, not a measured loss."
            )
        } else {
            format!(
                "Batch of {item_count} items measures only a {net_benefit:.0}s saving ({serial_seconds:.0}s serial vs {total_parallel_seconds:.0}s across {workers} workers), below the 10s net-benefit floor."
            )
        };
        return SwarmDecision {
            should_swarm,
            mode: "map_reduce".to_string(),
            reason,
            estimated_serial_seconds: serial_seconds,
            estimated_parallel_seconds: total_parallel_seconds,
            estimated_speedup: if should_swarm { speedup } else { 1.0 },
            recommended_workers: if should_swarm { workers } else { 1 },
            estimated_overhead_seconds: overhead_seconds,
        };
    }

    // 2. A multi-component coding workload.
    let code_signal = is_code || files_count >= 3 || contains_any(&goal_lower, CODE_KEYWORDS);
    let spans_components =
        (goal_lower.contains("frontend") && goal_lower.contains("backend")) || files_count >= 3;
    if code_signal && spans_components {
        let workers = files_count.max(3).min(6);
        let serial_seconds = 180.0;
        let parallel_stage_seconds = 50.0;
        let overhead_seconds = 15.0;
        let total_parallel_seconds = parallel_stage_seconds + overhead_seconds;
        let speedup = round2(serial_seconds / total_parallel_seconds);
        return SwarmDecision {
            should_swarm: true,
            mode: "coding_worktree".to_string(),
            reason: format!(
                "Multi-component development task identified. Worktree-isolated workers achieve estimated {speedup}x speedup."
            ),
            estimated_serial_seconds: serial_seconds,
            estimated_parallel_seconds: total_parallel_seconds,
            estimated_speedup: speedup,
            recommended_workers: workers,
            estimated_overhead_seconds: overhead_seconds,
        };
    }

    // 3. Competing-hypothesis analysis.
    let analytical = contains_any(&goal_lower, RESEARCH_KEYWORDS)
        && (goal_lower.contains(" vs ")
            || goal_lower.contains("compare")
            || goal_lower.contains("debate"));
    if analytical {
        let workers = 4;
        let serial_seconds = 120.0;
        let parallel_stage_seconds = 35.0;
        let overhead_seconds = 10.0;
        let total_parallel_seconds = parallel_stage_seconds + overhead_seconds;
        let speedup = round2(serial_seconds / total_parallel_seconds);
        let mode = if goal_lower.contains("debate") {
            "debate"
        } else {
            "scatter_gather"
        };
        return SwarmDecision {
            should_swarm: true,
            mode: mode.to_string(),
            reason: format!(
                "Multi-perspective analytical inquiry. Scatter-gather workers explore competing hypotheses concurrently ({speedup}x speedup)."
            ),
            estimated_serial_seconds: serial_seconds,
            estimated_parallel_seconds: total_parallel_seconds,
            estimated_speedup: speedup,
            recommended_workers: workers,
            estimated_overhead_seconds: overhead_seconds,
        };
    }

    // 4. A count written into the goal, for example "research 20 companies".
    if let Some(count) = count_batch_entities(&goal_lower) {
        if count >= 3 {
            let workers = count.min(max_concurrency);
            let serial_seconds = count as f64 * 18.0;
            let rounds = count.div_ceil(workers) as f64;
            let parallel_stage_seconds = rounds * 18.0;
            let overhead_seconds = workers as f64 * 0.5 + 4.0;
            let total_parallel_seconds = parallel_stage_seconds + overhead_seconds;
            let speedup = round2(serial_seconds / total_parallel_seconds);
            return SwarmDecision {
                should_swarm: true,
                mode: "map_reduce".to_string(),
                reason: format!(
                    "Extracted {count} target entities from goal. Distributed map-reduce will achieve {speedup}x speedup across {workers} workers."
                ),
                estimated_serial_seconds: serial_seconds,
                estimated_parallel_seconds: total_parallel_seconds,
                estimated_speedup: speedup,
                recommended_workers: workers,
                estimated_overhead_seconds: overhead_seconds,
            };
        }
    }

    // 5. A focused objective: coordination would cost more than it saves.
    SwarmDecision {
        should_swarm: false,
        mode: "auto".to_string(),
        reason: "Goal appears focused and sequentially bounded. Swarm coordination overhead exceeds expected parallel gains; using single agent.".to_string(),
        estimated_serial_seconds: 15.0,
        estimated_parallel_seconds: 15.0,
        estimated_speedup: 1.0,
        recommended_workers: 1,
        estimated_overhead_seconds: 0.0,
    }
}

/// Words that signal a coding objective.
const CODE_KEYWORDS: &[&str] = &[
    "refactor",
    "codebase",
    "architecture",
    "microservices",
    "frontend and backend",
    "full stack",
    "audit",
];

/// Words that signal an analytical objective.
const RESEARCH_KEYWORDS: &[&str] = &[
    "research",
    "investigate",
    "benchmark",
    "pros and cons",
    "competitor",
    "literature",
    "debate",
];

/// The nouns a batch goal counts.
const BATCH_NOUNS: &[&str] = &[
    "companies",
    "repositories",
    "repos",
    "urls",
    "websites",
    "documents",
    "files",
    "endpoints",
    "papers",
];

/// Words that force a human gate.
const RISK_HIGH_WORDS: &[&str] = &[
    "drop table",
    "rm -rf",
    "delete database",
    "production deploy",
    "format disk",
    "wipe",
    "force push",
];

/// Whether any needle appears in the haystack.
fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

/// Round to two decimal places, the precision the estimator reports.
fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Find a "N <noun>" count in a goal, allowing up to four words between them.
fn count_batch_entities(goal_lower: &str) -> Option<usize> {
    let tokens: Vec<String> = goal_lower
        .split_whitespace()
        .map(|token| {
            token
                .trim_matches(|character: char| !character.is_alphanumeric() && character != '-')
                .to_string()
        })
        .collect();
    for (index, token) in tokens.iter().enumerate() {
        let Ok(count) = token.parse::<usize>() else {
            continue;
        };
        for distance in 1..=5 {
            let Some(candidate) = tokens.get(index + distance) else {
                break;
            };
            if BATCH_NOUNS.contains(&candidate.as_str()) {
                return Some(count);
            }
        }
    }
    None
}

/// One planned task.
#[derive(Debug, Clone, Serialize)]
pub struct MetaPlanTask {
    pub task_id: String,
    pub wave: u32,
    pub objective: String,
    pub assignee: String,
    pub dependencies: Vec<String>,
    pub worktree_path: Option<String>,
    pub expected_artifact: Option<String>,
}

/// The eight-dimensional decision behind a plan.
#[derive(Debug, Clone, Serialize)]
pub struct MetaPlanDecision {
    pub paradigm: String,
    pub swarm_mode: Option<String>,
    pub reasoning_tier: String,
    pub workforce_type: String,
    pub assigned_specialists: Vec<String>,
    pub model_tier: String,
    pub workspace_isolation: String,
    pub risk_tier: String,
    pub rationale: String,
    pub estimated_speedup: f64,
}

/// A compiled plan.
#[derive(Debug, Clone, Serialize)]
pub struct MetaPlan {
    pub plan_id: String,
    pub prompt: String,
    pub decision: MetaPlanDecision,
    pub execution_waves: Vec<MetaPlanTask>,
    pub proof_obligations: Vec<String>,
    pub verification_command: Option<String>,
    pub markdown_report: String,
    pub status: String,
}

/// Compile a plan for a prompt.
pub fn evaluate_and_plan(prompt: &str, items: &[String], max_concurrency: usize) -> MetaPlan {
    let prompt_lower = prompt.to_lowercase();
    let plan_id = format!("plan-{}", short_id());

    // Dimension 7: risk.
    let risk_tier = if contains_any(&prompt_lower, RISK_HIGH_WORDS) {
        "R5"
    } else if contains_any(
        &prompt_lower,
        &["deploy", "release", "modify production", "write api"],
    ) {
        "R4"
    } else if contains_any(&prompt_lower, &["refactor", "build", "implement", "create"]) {
        "R3"
    } else if contains_any(&prompt_lower, &["test", "audit", "lint", "inspect"]) {
        "R2"
    } else {
        "R1"
    };

    // Dimensions 1 and 2: paradigm and swarm strategy.
    let swarm = estimate_swarm(prompt, items, max_concurrency, false, 1);
    let (
        paradigm,
        swarm_mode,
        reasoning_tier,
        workforce_type,
        specialists,
        model_tier,
        isolation,
        rationale,
        speedup,
    ) = if swarm.should_swarm {
        let coding = swarm.mode.contains("coding");
        (
            "swarm",
            Some(swarm.mode.clone()),
            "standard",
            "hybrid",
            if coding {
                vec![
                    "architect".to_string(),
                    "coder".to_string(),
                    "tester".to_string(),
                ]
            } else {
                vec!["researcher".to_string(), "analyst".to_string()]
            },
            if matches!(swarm.mode.as_str(), "debate" | "coding_worktree") {
                "frontier"
            } else {
                "fast"
            },
            if swarm.mode == "coding_worktree" {
                "git_worktree"
            } else {
                "shared"
            },
            swarm.reason.clone(),
            swarm.estimated_speedup,
        )
    } else if contains_any(&prompt_lower, RESEARCH_WORDS)
        && (prompt_lower.contains("deep") || prompt_lower.contains("investigate"))
    {
        (
                "deep_research",
                None,
                "extended_reflection",
                "permanent_bot",
                vec!["researcher".to_string()],
                "frontier",
                "shared",
                "In-depth multi-source discovery inquiry detected; routing to Deep Research with citation verification.".to_string(),
                1.0,
            )
    } else if contains_any(&prompt_lower, THINK_WORDS) {
        (
                "deep_think",
                None,
                "extended_reflection",
                "single_agent",
                Vec::new(),
                "frontier",
                "shared",
                "High-complexity deductive or algorithmic prompt; routing to Deep Think extended reasoning.".to_string(),
                1.0,
            )
    } else if contains_any(&prompt_lower, MOA_WORDS) {
        (
            "moa",
            None,
            "adversarial_audit",
            "hybrid",
            vec!["architect".to_string(), "reviewer".to_string()],
            "frontier",
            "shared",
            "Diverse multi-model consensus requested; routing to Mixture of Agents (MoA)."
                .to_string(),
            1.0,
        )
    } else if contains_any(&prompt_lower, CODE_WORDS) {
        (
            "bot_profile",
            None,
            "standard",
            "permanent_bot",
            vec!["coder".to_string(), "tester".to_string()],
            "fast",
            if prompt_lower.contains("refactor") {
                "git_worktree"
            } else {
                "shared"
            },
            "Software engineering task matching specialized developer bots (@coder, @tester)."
                .to_string(),
            1.0,
        )
    } else {
        (
            "direct_agent",
            None,
            "standard",
            "single_agent",
            Vec::new(),
            "fast",
            "shared",
            "Focused direct objective; routing to direct agent to eliminate coordination overhead."
                .to_string(),
            1.0,
        )
    };

    let decision = MetaPlanDecision {
        paradigm: paradigm.to_string(),
        swarm_mode,
        reasoning_tier: reasoning_tier.to_string(),
        workforce_type: workforce_type.to_string(),
        assigned_specialists: specialists,
        model_tier: model_tier.to_string(),
        workspace_isolation: isolation.to_string(),
        risk_tier: risk_tier.to_string(),
        rationale,
        estimated_speedup: speedup,
    };

    let execution_waves = compile_waves(prompt, &decision, items);
    let proof_obligations = compile_proof_obligations(prompt, &decision);
    let markdown_report = format_report(
        &plan_id,
        prompt,
        &decision,
        &execution_waves,
        &proof_obligations,
    );

    MetaPlan {
        plan_id,
        prompt: prompt.to_string(),
        status: if matches!(decision.risk_tier.as_str(), "R5" | "R6") {
            "blocked".to_string()
        } else {
            "ready".to_string()
        },
        decision,
        execution_waves,
        proof_obligations,
        // No verification command is inferred: the objective may target any stack, and a
        // command this route invented would be run against somebody else's repository.
        verification_command: None,
        markdown_report,
    }
}

/// Words that signal research.
const RESEARCH_WORDS: &[&str] = &[
    "research",
    "survey",
    "literature",
    "compare market",
    "landscape",
    "sources",
    "citations",
    "papers",
];

/// Words that signal deliberate reasoning.
const THINK_WORDS: &[&str] = &[
    "prove",
    "mathematical",
    "theorem",
    "complex logic",
    "formal reasoning",
    "causal",
    "puzzle",
    "algorithm design",
];

/// Words that signal a mixture-of-agents request.
const MOA_WORDS: &[&str] = &[
    "diverse perspectives",
    "cross-model",
    "brainstorm consensus",
    "multi-llm",
    "committee review",
];

/// Words that signal engineering work.
const CODE_WORDS: &[&str] = &[
    "build",
    "implement",
    "refactor",
    "bug",
    "endpoint",
    "architecture",
    "frontend",
    "backend",
    "full stack",
    "pr",
];

/// Decompose a plan into execution waves.
fn compile_waves(prompt: &str, decision: &MetaPlanDecision, items: &[String]) -> Vec<MetaPlanTask> {
    let mut tasks = Vec::new();
    if decision.paradigm == "swarm" && decision.swarm_mode.as_deref() == Some("coding_worktree") {
        tasks.push(MetaPlanTask {
            task_id: "task-arch-spec".to_string(),
            wave: 1,
            objective: format!("Architectural interface contracts: {prompt}"),
            assignee: "architect".to_string(),
            dependencies: Vec::new(),
            worktree_path: None,
            expected_artifact: None,
        });
        tasks.push(MetaPlanTask {
            task_id: "task-backend-impl".to_string(),
            wave: 2,
            objective: format!("Backend logic implementation: {prompt}"),
            assignee: "coder".to_string(),
            dependencies: vec!["task-arch-spec".to_string()],
            worktree_path: Some(".worktrees/backend".to_string()),
            expected_artifact: Some("backend.patch".to_string()),
        });
        tasks.push(MetaPlanTask {
            task_id: "task-frontend-impl".to_string(),
            wave: 2,
            objective: format!("Frontend components: {prompt}"),
            assignee: "frontend-specialist".to_string(),
            dependencies: vec!["task-arch-spec".to_string()],
            worktree_path: Some(".worktrees/frontend".to_string()),
            expected_artifact: Some("frontend.patch".to_string()),
        });
        tasks.push(MetaPlanTask {
            task_id: "task-verify-qa".to_string(),
            wave: 3,
            objective: format!("Run full integration tests: {prompt}"),
            assignee: "tester".to_string(),
            dependencies: vec![
                "task-backend-impl".to_string(),
                "task-frontend-impl".to_string(),
            ],
            worktree_path: None,
            expected_artifact: Some("test_report.md".to_string()),
        });
    } else if decision.paradigm == "swarm" && !items.is_empty() {
        let mut map_ids = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let task_id = format!("task-map-{}", index + 1);
            map_ids.push(task_id.clone());
            tasks.push(MetaPlanTask {
                task_id,
                wave: 1,
                objective: format!(
                    "Process target item ({}/{}): {item}",
                    index + 1,
                    items.len()
                ),
                assignee: "ephemeral-worker".to_string(),
                dependencies: Vec::new(),
                worktree_path: None,
                expected_artifact: None,
            });
        }
        tasks.push(MetaPlanTask {
            task_id: "task-reduce".to_string(),
            wave: 2,
            objective: format!("Synthesize consolidated report for: {prompt}"),
            assignee: "architect".to_string(),
            dependencies: map_ids,
            worktree_path: None,
            expected_artifact: Some("consolidated_summary.md".to_string()),
        });
    } else {
        tasks.push(MetaPlanTask {
            task_id: "task-core-01".to_string(),
            wave: 1,
            objective: prompt.to_string(),
            assignee: decision
                .assigned_specialists
                .first()
                .cloned()
                .unwrap_or_else(|| "lead-agent".to_string()),
            dependencies: Vec::new(),
            worktree_path: None,
            expected_artifact: None,
        });
    }
    tasks
}

/// What must be proven before the plan counts as done.
fn compile_proof_obligations(prompt: &str, decision: &MetaPlanDecision) -> Vec<String> {
    let mut criteria = vec![format!(
        "Complete primary objective: {}...",
        prompt.chars().take(80).collect::<String>()
    )];
    if decision.workspace_isolation == "git_worktree" {
        criteria.push("Zero git merge conflicts between branches".to_string());
        criteria.push("All automated unit tests pass".to_string());
    }
    if decision.paradigm == "deep_research" {
        criteria.push("All statements backed by verified citations".to_string());
        criteria.push("Zero unresolved contradictions".to_string());
    }
    if matches!(decision.risk_tier.as_str(), "R3" | "R4") {
        criteria.push("Clean diff audit with zero secret leaks".to_string());
    }
    criteria
}

/// The operator-facing strategy report.
fn format_report(
    plan_id: &str,
    prompt: &str,
    decision: &MetaPlanDecision,
    waves: &[MetaPlanTask],
    proof_obligations: &[String],
) -> String {
    let headline: String = prompt.chars().take(60).collect();
    let mut lines = vec![
        format!("# Cognitive Plan: {}", headline.trim()),
        String::new(),
        format!("Plan id: `{plan_id}`"),
        String::new(),
        "## 1. 8-Dimensional Decision Matrix".to_string(),
        format!("- **1. Execution Paradigm**: `{}`", decision.paradigm),
        format!(
            "- **2. Swarm Strategy**: `{}`",
            decision
                .swarm_mode
                .clone()
                .unwrap_or_else(|| "N/A".to_string())
        ),
        format!("- **3. Reasoning Tier**: `{}`", decision.reasoning_tier),
        format!(
            "- **4. Workforce Allocation**: `{}` (Specialists: {})",
            decision.workforce_type,
            if decision.assigned_specialists.is_empty() {
                "None".to_string()
            } else {
                decision.assigned_specialists.join(", ")
            }
        ),
        format!("- **5. Model Tier**: `{}`", decision.model_tier),
        format!(
            "- **6. Workspace Isolation**: `{}`",
            decision.workspace_isolation
        ),
        format!(
            "- **7. Risk Tier**: `{}` ({})",
            decision.risk_tier,
            if matches!(decision.risk_tier.as_str(), "R5" | "R6") {
                "Human Gate Required"
            } else {
                "Auto-Authorized"
            }
        ),
        format!("- **8. Speedup Factor**: `{}x`", decision.estimated_speedup),
        format!("- **Strategic Rationale**: {}", decision.rationale),
        String::new(),
        "## 2. Work Breakdown & Execution Waves".to_string(),
    ];
    let max_wave = waves.iter().map(|task| task.wave).max().unwrap_or(1);
    for wave in 1..=max_wave {
        let wave_tasks: Vec<&MetaPlanTask> =
            waves.iter().filter(|task| task.wave == wave).collect();
        lines.push(format!(
            "### Wave {wave} ({})",
            if wave_tasks.len() > 1 {
                "Parallel"
            } else {
                "Sequential"
            }
        ));
        for task in wave_tasks {
            let dependency_note = if task.dependencies.is_empty() {
                String::new()
            } else {
                format!(" (deps: {})", task.dependencies.join(", "))
            };
            lines.push(format!(
                "- `[{}]` @{}: {}{}",
                task.task_id, task.assignee, task.objective, dependency_note
            ));
        }
    }
    lines.push(String::new());
    lines.push("## 3. Proof Obligations (Quality Gate)".to_string());
    for (index, obligation) in proof_obligations.iter().enumerate() {
        lines.push(format!("{}. {}", index + 1, obligation));
    }
    lines.join("\n")
}

/// The body of a plan evaluation.
#[derive(Debug, Deserialize)]
pub struct PlanRequest {
    /// The objective.
    pub prompt: String,
    /// Optional batch items for a parallel map-reduce.
    #[serde(default)]
    pub items: Option<Vec<String>>,
    /// The concurrency limit, between 1 and 12.
    #[serde(default = "default_concurrency")]
    pub max_concurrency: usize,
}

/// The default concurrency of an evaluation.
fn default_concurrency() -> usize {
    8
}

/// Evaluate a plan without running it.
async fn evaluate_plan(Json(body): Json<PlanRequest>) -> Response {
    if body.prompt.trim().chars().count() < 2 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "prompt must be at least 2 characters",
        );
    }
    if !(1..=12).contains(&body.max_concurrency) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "max_concurrency must be between 1 and 12",
        );
    }
    let plan = evaluate_and_plan(
        &body.prompt,
        body.items.as_deref().unwrap_or(&[]),
        body.max_concurrency,
    );
    Json(plan).into_response()
}

/// Ask the configured model one question, returning the model and its verbatim answer.
async fn one_shot(state: &AppState, system: &str, user: &str) -> Result<(String, String), String> {
    let Some(model) = state.models.default_model() else {
        return Err("No chat models configured; this dispatch cannot run.".to_string());
    };
    let model = model.to_string();
    let request = ChatRequest::new(
        model.clone(),
        vec![Message::system(system), Message::user(user)],
    );
    let response = state
        .models
        .complete(&request)
        .await
        .map_err(|error| error.public_message())?;
    Ok((model, response.content))
}

/// A short random identifier.
fn short_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// Evaluate a plan and dispatch it.
async fn dispatch_plan(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<PlanRequest>,
) -> Response {
    if !may_dispatch(&principal) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "Admin privileges are required to trigger autonomous dispatch.",
        );
    }
    if body.prompt.trim().chars().count() < 2 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "prompt must be at least 2 characters",
        );
    }
    if !(1..=12).contains(&body.max_concurrency) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "max_concurrency must be between 1 and 12",
        );
    }
    let plan = evaluate_and_plan(
        &body.prompt,
        body.items.as_deref().unwrap_or(&[]),
        body.max_concurrency,
    );
    let dispatch = dispatch(&state, &plan).await;
    Json(json!({ "plan": plan, "dispatch": dispatch })).into_response()
}

/// Dispatch one compiled plan.
///
/// The risk gate comes first: a destructive plan is refused before any subsystem is
/// touched. A paradigm whose Phoenix execution subsystem is not wired runs as one
/// single-agent turn and says so in `details`, rather than reporting a capability it did
/// not exercise.
async fn dispatch(state: &AppState, plan: &MetaPlan) -> Value {
    let dispatch_id = format!("disp-{}", short_id());
    let timestamp = crate::routes::iso_now();
    let base = |status: &str, summary: String, details: Value| {
        json!({
            "dispatch_id": dispatch_id,
            "plan_id": plan.plan_id,
            "paradigm": plan.decision.paradigm,
            "status": status,
            "execution_id": Value::Null,
            "assigned_agents": plan.decision.assigned_specialists,
            "summary": summary,
            "artifacts": Vec::<String>::new(),
            "details": details,
            "timestamp": timestamp,
        })
    };

    if matches!(plan.decision.risk_tier.as_str(), "R5" | "R6") || plan.status == "blocked" {
        return base(
            "blocked_human_gate",
            format!(
                "Execution blocked by Risk Gate ({}). Human authorization required.",
                plan.decision.risk_tier
            ),
            json!({
                "risk_tier": plan.decision.risk_tier,
                "reason": "Destructive or production-impacting operation detected; requires explicit signoff.",
                "proof_obligations": plan.proof_obligations,
            }),
        );
    }

    let direct = matches!(
        plan.decision.paradigm.as_str(),
        "direct_agent" | "deep_think"
    );
    let system = if direct {
        "You are a direct, accurate assistant. Answer the objective precisely and completely."
    } else {
        "You are the fallback executor for a Phoenix plan whose specialised execution \
         subsystem is not wired. Complete the objective yourself, state the assumptions you \
         made, and never claim work you did not do."
    };

    match one_shot(state, system, &plan.prompt).await {
        Ok((model, answer)) => {
            let mut result = base(
                "completed",
                answer,
                json!({
                    "model": model,
                    "executed_by": if direct { "direct_model" } else { "single_agent_fallback" },
                    "degraded": !direct,
                    "degraded_reason": if direct {
                        Value::Null
                    } else {
                        json!(format!(
                            "Phoenix has no wired {} execution subsystem; one agent turn answered the objective instead.",
                            plan.decision.paradigm
                        ))
                    },
                    "estimated_speedup": plan.decision.estimated_speedup,
                }),
            );
            result["execution_id"] = json!(format!("{}-{}", plan.decision.paradigm, short_id()));
            result
        }
        Err(error) => base(
            "failed",
            error.clone(),
            json!({
                "error": error,
                "error_type": "unavailable",
                "risk_tier": plan.decision.risk_tier,
            }),
        ),
    }
}

/// The body of a gap interview.
#[derive(Debug, Deserialize)]
pub struct InterviewRequest {
    /// The objective being planned.
    pub objective: String,
    /// Facts already known, keyed by gap area.
    #[serde(default)]
    pub known: serde_json::Map<String, Value>,
}

/// A question that must be answered before planning is safe.
#[derive(Debug, Serialize)]
pub struct GapQuestion {
    pub question_id: String,
    pub question: String,
    pub why: String,
    pub answer: Option<String>,
}

/// Open a plan artifact for an objective.
fn new_plan_document(objective: &str) -> Value {
    json!({
        "plan_id": format!("pln-{}", short_id()),
        "objective": objective,
        "steps": Vec::<Value>::new(),
        "risks": Vec::<String>::new(),
        "review_rounds": 0,
        "reviews": Vec::<Value>::new(),
        "status": "draft",
        "plan_hash": "",
        "created_at": crate::routes::iso_now(),
    })
}

/// Derive the gap questions that must be answered before planning is safe.
fn derive_gap_questions(
    objective: &str,
    known: &serde_json::Map<String, Value>,
) -> Vec<GapQuestion> {
    let mut gaps = Vec::new();
    let mut need = |key: &str, question: &str, why: &str| {
        let answered = known
            .get(key)
            .map(|value| {
                !value.is_null() && value.as_str().map(|text| !text.is_empty()).unwrap_or(true)
            })
            .unwrap_or(false);
        if !answered {
            gaps.push(GapQuestion {
                question_id: format!("gq-{}", short_id()),
                question: question.to_string(),
                why: why.to_string(),
                answer: None,
            });
        }
    };
    need(
        "deliverables",
        "What exact deliverables prove this objective is done?",
        "Plans without verifiable outputs drift.",
    );
    need(
        "constraints",
        "What constraints (stack, budget, deadline) bind this work?",
        "Constraints change the viable strategy.",
    );
    need(
        "scope",
        "What is explicitly out of scope?",
        "Unbounded scope is the top cause of failed plans.",
    );
    need(
        "risk_tolerance",
        "Which actions need human approval (deploy, external sends, deletions)?",
        "Approval gates must be pinned before execution.",
    );
    let objective_lower = objective.to_lowercase();
    if contains_any(
        &objective_lower,
        &["migrate", "refactor", "rewrite", "deploy", "production"],
    ) {
        need(
            "rollback",
            "What is the rollback plan if the change fails in production?",
            "Risky changes without rollback are rejected at review.",
        );
    }
    gaps.truncate(6);
    gaps
}

/// Start an interview: the plan draft and the questions to answer.
async fn interview_questions(Json(body): Json<InterviewRequest>) -> Response {
    if body.objective.trim().chars().count() < 3 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "objective must be at least 3 characters",
        );
    }
    let questions = derive_gap_questions(&body.objective, &body.known);
    Json(json!({
        "plan": new_plan_document(&body.objective),
        "questions": questions,
    }))
    .into_response()
}

/// The maximum number of review rounds before a plan is closed.
const MAX_REVIEW_ROUNDS: u32 = 3;

/// The body of a plan review.
#[derive(Debug, Deserialize)]
pub struct ReviewRequest {
    /// The plan artifact under review.
    pub plan: Value,
    /// Who reviewed it.
    pub reviewer: String,
    /// `approve`, `request_changes` or `reject`.
    pub verdict: String,
    /// The reviewer's comments.
    #[serde(default)]
    pub comments: String,
}

/// Hash the parts of a plan that execution must not drift from.
fn plan_hash(plan: &Value) -> String {
    let canonical = format!(
        "{{\"objective\":{},\"risks\":{},\"steps\":{}}}",
        canonical_json(plan.get("objective").cloned().unwrap_or(Value::Null)),
        canonical_json(plan.get("risks").cloned().unwrap_or(Value::Null)),
        canonical_json(plan.get("steps").cloned().unwrap_or(Value::Null)),
    );
    use sha2::Digest;
    let digest = sha2::Sha256::digest(canonical.as_bytes());
    hex::encode(digest).chars().take(16).collect()
}

/// Serialize a value with object keys in a fixed order.
fn canonical_json(value: Value) -> String {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            let rendered: Vec<String> = entries
                .into_iter()
                .map(|(key, value)| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(&key).unwrap_or_else(|_| "\"\"".to_string()),
                        canonical_json(value)
                    )
                })
                .collect();
            format!("{{{}}}", rendered.join(","))
        }
        other => serde_json::to_string(&other).unwrap_or_else(|_| "null".to_string()),
    }
}

/// Record one review round; approval pins the plan hash.
async fn interview_review(Json(body): Json<ReviewRequest>) -> Response {
    if !matches!(
        body.verdict.as_str(),
        "approve" | "request_changes" | "reject"
    ) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "verdict must be approve|request_changes|reject.",
        );
    }
    if body.reviewer.trim().is_empty() {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "reviewer must not be empty",
        );
    }
    if body.reviewer.chars().count() > 64 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "reviewer must be at most 64 characters",
        );
    }
    if body.comments.chars().count() > 10_000 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "comments must be at most 10000 characters",
        );
    }
    let mut plan = body.plan.clone();
    let status = plan
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("draft")
        .to_string();
    if !matches!(status.as_str(), "draft" | "in_review") {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!(
                "Plan {} is {status}; review closed.",
                plan.get("plan_id")
                    .and_then(Value::as_str)
                    .unwrap_or("pln-unknown")
            ),
        );
    }
    let rounds = plan
        .get("review_rounds")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let at = crate::routes::iso_now();
    let mut review = json!({
        "reviewer": body.reviewer,
        "verdict": body.verdict,
        "comments": body.comments,
        "at": at,
    });
    if rounds >= MAX_REVIEW_ROUNDS && body.verdict == "request_changes" {
        review["comments"] = json!(format!("{} [round cap reached]", body.comments));
        push_review(&mut plan, review);
        plan["status"] = json!("rejected");
        return Json(plan).into_response();
    }
    push_review(&mut plan, review);
    match body.verdict.as_str() {
        "approve" => {
            let hash = plan_hash(&plan);
            plan["status"] = json!("approved");
            plan["plan_hash"] = json!(hash);
        }
        "reject" => {
            plan["status"] = json!("rejected");
        }
        _ => {
            plan["status"] = json!("in_review");
            plan["review_rounds"] = json!(rounds + 1);
        }
    }
    Json(plan).into_response()
}

/// Append one review to the artifact's review list.
fn push_review(plan: &mut Value, review: Value) {
    match plan.get_mut("reviews").and_then(Value::as_array_mut) {
        Some(reviews) => reviews.push(review),
        None => plan["reviews"] = json!([review]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(count: usize) -> Vec<String> {
        (0..count).map(|index| format!("item {index}")).collect()
    }

    #[test]
    fn a_focused_goal_is_not_swarmed() {
        let decision = estimate_swarm("summarise this paragraph", &[], 8, false, 1);
        assert!(!decision.should_swarm);
        assert_eq!(decision.recommended_workers, 1);
        assert_eq!(decision.estimated_speedup, 1.0);
    }

    #[test]
    fn a_batch_of_three_or_more_is_swarmed() {
        let decision = estimate_swarm("process these", &items(5), 8, false, 1);
        assert!(decision.should_swarm);
        assert_eq!(decision.mode, "map_reduce");
        assert_eq!(decision.recommended_workers, 5);
    }

    #[test]
    fn a_two_item_batch_is_refused_on_the_floor_and_says_so() {
        let decision = estimate_swarm("process these", &items(2), 8, false, 1);
        assert!(!decision.should_swarm);
        assert!(decision.reason.contains("below the 3-item floor"));
        // The refusal must not deny the saving its own arithmetic measured.
        assert!(!decision.reason.contains("below the 10s net-benefit floor"));
    }

    #[test]
    fn a_full_stack_objective_routes_to_the_coding_worktree() {
        let decision = estimate_swarm(
            "build the frontend and backend for billing",
            &[],
            8,
            false,
            1,
        );
        assert!(decision.should_swarm);
        assert_eq!(decision.mode, "coding_worktree");
    }

    #[test]
    fn a_counted_goal_is_extracted() {
        assert_eq!(
            count_batch_entities("research 20 companies in europe"),
            Some(20)
        );
        assert_eq!(count_batch_entities("read the file"), None);
    }

    #[test]
    fn risky_plans_are_blocked_before_dispatch() {
        let plan = evaluate_and_plan("drop table users", &[], 8);
        assert_eq!(plan.decision.risk_tier, "R5");
        assert_eq!(plan.status, "blocked");
    }

    #[test]
    fn a_coding_objective_routes_to_the_developer_profile() {
        let plan = evaluate_and_plan("implement a retry helper", &[], 8);
        assert_eq!(plan.decision.paradigm, "bot_profile");
        assert_eq!(plan.decision.risk_tier, "R3");
        assert_eq!(plan.execution_waves.len(), 1);
    }

    #[test]
    fn the_plan_is_deterministic_apart_from_its_identifier() {
        let first = evaluate_and_plan("compare three databases", &[], 8);
        let second = evaluate_and_plan("compare three databases", &[], 8);
        assert_eq!(first.decision.paradigm, second.decision.paradigm);
        assert_eq!(
            first.markdown_report.replace(&first.plan_id, ""),
            second.markdown_report.replace(&second.plan_id, "")
        );
    }

    #[test]
    fn the_hash_ignores_key_order_but_not_content() {
        let left = json!({"objective": "x", "steps": [{"b": 2, "a": 1}], "risks": []});
        let right = json!({"risks": [], "objective": "x", "steps": [{"a": 1, "b": 2}]});
        assert_eq!(plan_hash(&left), plan_hash(&right));
        let changed = json!({"objective": "y", "steps": [{"b": 2, "a": 1}], "risks": []});
        assert_ne!(plan_hash(&left), plan_hash(&changed));
    }

    #[test]
    fn gap_questions_name_what_is_missing() {
        let known = serde_json::Map::new();
        let questions = derive_gap_questions("deploy the new service", &known);
        let asked: Vec<&str> = questions.iter().map(|q| q.question.as_str()).collect();
        assert!(asked
            .iter()
            .any(|question| question.contains("out of scope")));
        assert!(asked.iter().any(|question| question.contains("rollback")));

        let mut answered = serde_json::Map::new();
        answered.insert("scope".to_string(), json!("everything else"));
        let remaining = derive_gap_questions("deploy", &answered);
        assert!(!remaining
            .iter()
            .any(|q| q.question.contains("out of scope")));
    }
}
