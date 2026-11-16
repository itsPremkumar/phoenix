use super::error::{Result, ToolError};
use super::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolResult};
use crate::tools::subagent::agent_type::ALWAYS_EXCLUDED;
use crate::shim::tui::plan::{
    ApprovalSource, PlanDocument, PlanStatus, PlanTask, SpecCheck, SpecCheckSource, TaskDep,
    TaskScope, TaskStatus, TaskType, extract_check_commands, is_acceptable_check_command,
};
use async_trait::async_trait;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct PlanTool;

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum PlanOperation {
    Init {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        file_path: Option<String>,
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        tasks: Vec<InlineTask>,
        #[serde(default)]
        working_directory: Option<String>,
    },
    AddTasks {
        tasks: Vec<InlineTask>,
        #[serde(default)]
        insert_before: Option<serde_json::Value>,
        #[serde(default)]
        insert_after: Option<serde_json::Value>,
    },
    AddTask {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default = "default_task_type")]
        task_type: String,
        #[serde(default)]
        dependencies: Vec<usize>,
        #[serde(default = "default_complexity")]
        complexity: u8,
        #[serde(default)]
        acceptance_criteria: Vec<String>,
        #[serde(default)]
        insert_before: Option<serde_json::Value>,
        #[serde(default)]
        insert_after: Option<serde_json::Value>,
    },
    Start {
        #[serde(default)]
        task_order: Option<usize>,
        #[serde(default)]
        confirm_spec_check: bool,
        #[serde(default)]
        isolated: Option<bool>,
    },
    Complete {
        task_order: usize,
        #[serde(default = "default_action")]
        action: String,
        #[serde(default)]
        output: String,
    },
    Approve,
    GrantAutonomy,
    RevokeAutonomy,
    Discard,
    ShowPlan {
        #[serde(default)]
        full: Option<bool>,
    },
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct InlineTask {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_task_type")]
    pub task_type: String,
    #[serde(default)]
    pub dependencies: Vec<usize>,
    #[serde(default = "default_complexity")]
    pub complexity: u8,
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
}

pub(crate) fn default_complexity() -> u8 {
    3
}

fn plan_require_approval_enabled() -> bool {
    crate::utils::plan_files::plan_require_approval_enabled()
}

fn default_task_type() -> String {
    "other".to_string()
}

fn default_action() -> String {
    "success".to_string()
}

fn parse_task_type(s: &str) -> TaskType {
    match s.to_lowercase().as_str() {
        "research" => TaskType::Research,
        "edit" => TaskType::Edit,
        "create" => TaskType::Create,
        "delete" => TaskType::Delete,
        "test" => TaskType::Test,
        "refactor" => TaskType::Refactor,
        "documentation" => TaskType::Documentation,
        "configuration" => TaskType::Configuration,
        "build" => TaskType::Build,
        "other" => TaskType::Other("other".to_string()),
        unknown => {
            tracing::debug!("Unknown task_type '{unknown}' mapped to the 'other' category");
            TaskType::Other(unknown.to_string())
        }
    }
}

fn requires_checkable_criteria(task_type: &TaskType) -> bool {
    matches!(
        task_type,
        TaskType::Test
            | TaskType::Build
            | TaskType::Refactor
            | TaskType::Edit
            | TaskType::Delete
            | TaskType::Create
            | TaskType::Configuration
    )
}

#[cfg(feature = "telegram")]
fn format_mermaid_plan_error(context: &str, errors: &[String]) -> String {
    let err = crate::channels::telegram::rich::mermaid::format_mermaid_error(context, errors);
    format!(
        "PLAN TASK REFUSED: {err}

Please fix the Mermaid diagram syntax in the task description and try again."
    )
}

fn validate_task_criteria_at_creation(
    task_order: usize,
    task_title: &str,
    task_type: &TaskType,
    acceptance_criteria: &[String],
    policy: CriteriaPolicy,
) -> Result<()> {
    if policy == CriteriaPolicy::Off || !requires_checkable_criteria(task_type) {
        return Ok(());
    }

    if acceptance_criteria.is_empty() {
        if policy == CriteriaPolicy::Strict {
            return Err(ToolError::InvalidInput(format!(
                "Task #{task_order} '{task_title}' (type={task_type}) has no acceptance criteria. \
                 Under `criteria_policy = \"strict\"`, required task types must have checkable \
                 criteria naming a runnable command and expected outcome. \
                 Rewrite the criteria or change task_type to an exempt type (documentation, research, other)."
            )));
        }
        tracing::info!(
            "Task #{task_order} '{task_title}' (type={task_type}) has no acceptance criteria — \
             logged as belief under downgrade policy"
        );
        return Ok(());
    }

    let has_verifiable = acceptance_criteria
        .iter()
        .any(|c| crate::tui::plan::is_verifiable(c));

    if !has_verifiable {
        if policy == CriteriaPolicy::Strict {
            let prose_examples: Vec<&str> = acceptance_criteria
                .iter()
                .take(2)
                .map(|s| s.as_str())
                .collect();
            return Err(ToolError::InvalidInput(format!(
                "Task #{task_order} '{task_title}' (type={task_type}) has prose-only criteria: \
                 {:?}. Under `criteria_policy = \"strict\"`, required task types must have at \
                 least one checkable criterion naming a runnable command (e.g., 'cargo test --lib \
                 <filter> reports 0 failed'). Rewrite the criteria or change task_type to an \
                 exempt type (documentation, research, other).",
                prose_examples
            )));
        }
        tracing::info!(
            "Task #{task_order} '{task_title}' (type={task_type}) has prose-only criteria — \
             logged as belief under downgrade policy"
        );
    }

    Ok(())
}

fn resolve_insertion_index(
    plan: &PlanDocument,
    insert_before: Option<&serde_json::Value>,
    insert_after: Option<&serde_json::Value>,
) -> std::result::Result<usize, String> {
    if insert_before.is_some() && insert_after.is_some() {
        return Err(
            "Cannot specify both 'insert_before' and 'insert_after'. Choose one.".to_string(),
        );
    }

    let total = plan.tasks.len();
    if total == 0 {
        return Ok(0);
    }

    let max_completed_order = plan
        .tasks
        .iter()
        .filter(|t| matches!(t.status, TaskStatus::Completed | TaskStatus::Skipped))
        .map(|t| t.order)
        .max()
        .unwrap_or(0);

    let target_idx = if let Some(val) = insert_before {
        let order = if let Some(n) = val.as_u64() {
            n as usize
        } else if let Some(s) = val.as_str() {
            match s.to_lowercase().trim() {
                "final" | "last" => total,
                other => {
                    return Err(format!(
                        "Invalid 'insert_before' token '{other}'. Use a 1-based task number, 'final', or 'last'."
                    ));
                }
            }
        } else {
            return Err(
                "'insert_before' must be an integer (1-based task number) or string ('final' / 'last').".to_string(),
            );
        };

        if order == 0 {
            return Err("Task numbers start at 1, not 0.".to_string());
        }

        if order > total {
            total
        } else {
            if order <= max_completed_order {
                return Err(format!(
                    "Cannot insert before task #{order}: task #{order} is already completed/skipped. Earliest valid insertion slot is after task #{max_completed_order}."
                ));
            }
            order - 1
        }
    } else if let Some(val) = insert_after {
        let order = if let Some(n) = val.as_u64() {
            n as usize
        } else if let Some(s) = val.as_str() {
            match s.to_lowercase().trim() {
                "current" => {
                    plan.tasks
                        .iter()
                        .find(|t| matches!(t.status, TaskStatus::InProgress))
                        .map(|t| t.order)
                        .or_else(|| {
                            plan.tasks
                                .iter()
                                .find(|t| matches!(t.status, TaskStatus::Pending))
                                .map(|t| t.order)
                        })
                        .unwrap_or(max_completed_order)
                }
                other => {
                    return Err(format!(
                        "Invalid 'insert_after' token '{other}'. Use a 1-based task number or 'current'."
                    ));
                }
            }
        } else {
            return Err(
                "'insert_after' must be an integer (1-based task number) or string ('current')."
                    .to_string(),
            );
        };

        if order == 0 {
            return Err("Task numbers start at 1, not 0.".to_string());
        }

        if order < max_completed_order {
            return Err(format!(
                "Cannot insert after task #{order}: tasks through #{max_completed_order} are already completed/skipped. Earliest valid insertion slot is after task #{max_completed_order}."
            ));
        }

        order.min(total)
    } else {
        total
    };

    Ok(target_idx)
}

#[allow(clippy::too_many_arguments)]
fn insert_task_to_plan(
    plan: &mut PlanDocument,
    target_idx: usize,
    title: String,
    description: String,
    task_type: &str,
    dependencies: &[usize],
    complexity: u8,
    acceptance_criteria: Vec<String>,
) -> Result<usize> {
    validate_string(&title, MAX_TITLE_LENGTH, "Task title")?;
    validate_string(&description, MAX_DESCRIPTION_LENGTH, "Task description")?;

    let insert_idx = target_idx.min(plan.tasks.len());
    let order = insert_idx + 1;
    let mut task = PlanTask::new(order, title, description, parse_task_type(task_type));
    task.complexity = complexity.clamp(1, 5);
    task.acceptance_criteria = acceptance_criteria;

    for dep_order in dependencies {
        if *dep_order == 0 {
            return Err(ToolError::InvalidInput(
                "Task numbers start at 1, not 0".to_string(),
            ));
        }
        let dep_task = plan.tasks.get(*dep_order - 1).ok_or_else(|| {
            ToolError::InvalidInput(format!(
                "Invalid dependency: task {dep_order} does not exist"
            ))
        })?;
        task.dependencies.push(TaskDep::Id(dep_task.id));
    }

    plan.insert_task(insert_idx, task);
    Ok(order)
}

fn add_task_to_plan(
    plan: &mut PlanDocument,
    title: String,
    description: String,
    task_type: &str,
    dependencies: &[usize],
    complexity: u8,
    acceptance_criteria: Vec<String>,
) -> Result<usize> {
    insert_task_to_plan(
        plan,
        plan.tasks.len(),
        title,
        description,
        task_type,
        dependencies,
        complexity,
        acceptance_criteria,
    )
}

fn checklist_blocked_reason(state: crate::utils::plan_files::PlanModeState) -> Option<String> {
    use crate::shim::utils::plan_files::PlanModeState;
    match state {
        PlanModeState::NoPlan | PlanModeState::Active => None,
        PlanModeState::PreInitEditing => Some(
            "No plan yet: the session is in Plan mode (pre-init Editing). Call 'init' \
             first: mode=\"checklist\" with inline tasks to execute now, or \
             mode=\"design\" to draft the plan for user Approve."
                .to_string(),
        ),
        PlanModeState::PostInitEditing => Some(
            "Checklist operations are blocked while the plan is being designed \
             (Editing). Refine the session plan .md and wait for the user to approve \
             the plan; the checklist goes live on Approve."
                .to_string(),
        ),
    }
}

pub(crate) fn task_outcome_confidence(verb: &str) -> super::epistemic::Confidence {
    match verb {
        "completed" => super::epistemic::Confidence::Verified,
        "failed" => super::epistemic::Confidence::Contradicted,
        _ => super::epistemic::Confidence::Uncertain,
    }
}

pub(crate) fn plan_belief_prefix(plan_id: uuid::Uuid) -> String {
    format!("plan:{plan_id}:task:")
}

pub(crate) fn task_outcome_key(plan_id: uuid::Uuid, task_order: usize, title: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    title.hash(&mut hasher);
    format!(
        "{}{}:{:016x}",
        plan_belief_prefix(plan_id),
        task_order,
        hasher.finish()
    )
}

fn log_task_outcome_belief(
    plan_id: uuid::Uuid,
    task_order: usize,
    title: &str,
    verb: &str,
    output: &Option<String>,
    confidence_override: Option<super::epistemic::Confidence>,
) {
    let key = task_outcome_key(plan_id, task_order, title);
    let confidence = confidence_override.unwrap_or_else(|| task_outcome_confidence(verb));

    let mut value = verb.to_string();
    if let Some(o) = output {
        let snippet: String = o.trim().chars().take(120).collect();
        if !snippet.is_empty() {
            value.push_str(&format!(" — {snippet}"));
        }
    }

    let result = super::epistemic::add_belief(&key, &value, confidence, "plan_tool:complete");
    if let super::epistemic::ContradictionResult::Contradicted {
        old_value,
        new_value,
    } = result
    {
        tracing::info!(
            "plan_tool: task #{task_order} outcome superseded — was '{old_value}', now '{new_value}'"
        );
    }
}

async fn clear_task_goal(context: &ToolExecutionContext, session_id: uuid::Uuid) {
    let Some(svc) = context.service_context.as_ref() else {
        return;
    };
    if let Err(e) = crate::goal::GoalManager::new(svc.clone())
        .clear_goal(session_id)
        .await
    {
        tracing::warn!("Failed to clear plan-task goal: {e}");
    }
}

fn render_task_list(plan: &PlanDocument) -> String {
    plan.tasks
        .iter()
        .map(|t| {
            let verification_badge = t
                .verification
                .map(|v| format!(" {}", v.badge()))
                .unwrap_or_default();
            format!(
                "  {}. {} [{}]{}{}",
                t.order,
                t.title,
                t.task_type,
                crate::tui::plan::quality_glyph_suffix(t),
                verification_badge
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn render_task_details(plan: &PlanDocument, task: &PlanTask) -> String {
    let criteria = if task.acceptance_criteria.is_empty() {
        String::new()
    } else {
        let lines = task
            .acceptance_criteria
            .iter()
            .map(|c| format!("  • {c}"))
            .collect::<Vec<_>>()
            .join("\n");
        format!("\nAcceptance Criteria:\n{lines}")
    };
    let check = match &task.spec_check {
        Some(check) if !check.commands.is_empty() => format!(
            "\nLocked spec check (runs at 'complete'): {}",
            describe_commands(&check.commands)
        ),
        _ => String::new(),
    };
    let deps = if task.dependencies.is_empty() {
        String::new()
    } else {
        let parts = task
            .dependencies
            .iter()
            .filter_map(|d| d.as_uuid())
            .filter_map(|id| plan.get_task(&id))
            .map(|t| {
                let mark = if matches!(t.status, TaskStatus::Completed | TaskStatus::Skipped) {
                    "✓"
                } else {
                    "✗"
                };
                format!("Task {} {}", t.order, mark)
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("\nDependencies: {parts}")
    };
    format!(
        "Type: {} | Complexity: {}\nDescription: {}{}{}{}\nStatus: {:?}",
        task.task_type,
        task.complexity_stars(),
        task.description,
        criteria,
        check,
        deps,
        task.status
    )
}

pub(crate) fn validate_plan_working_directory(dir: &str) -> Result<()> {
    let path = std::path::Path::new(dir);
    if !path.is_absolute() {
        return Err(ToolError::InvalidInput(format!(
            "working_directory must be an absolute path (got '{dir}')"
        )));
    }
    if !path.is_dir() {
        return Err(ToolError::InvalidInput(format!(
            "working_directory does not exist or is not a directory: {dir}"
        )));
    }
    Ok(())
}

pub(crate) fn receipt_binding_dir(
    plan_working_directory: Option<&str>,
    session_working_dir: &Path,
) -> PathBuf {
    plan_working_directory
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| session_working_dir.to_path_buf())
}

pub(crate) fn validate_plan_file_path(path: &Path, base_dir: &Path) -> Result<()> {
    if !path.starts_with(base_dir) {
        return Err(ToolError::InvalidInput(
            "Plan file must be within the session directory".to_string(),
        ));
    }

    if path.exists() {
        let metadata = std::fs::symlink_metadata(path).map_err(ToolError::Io)?;
        if metadata.is_symlink() {
            return Err(ToolError::InvalidInput(
                "Plan file cannot be a symlink (security restriction)".to_string(),
            ));
        }
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| ToolError::InvalidInput("Invalid plan filename".to_string()))?;

    if !file_name.starts_with(".opencrabs_plan_") || !file_name.ends_with(".json") {
        return Err(ToolError::InvalidInput(
            "Plan filename must match pattern .opencrabs_plan_{session_id}.json".to_string(),
        ));
    }

    let uuid_part = &file_name[16..file_name.len() - 5];
    uuid::Uuid::parse_str(uuid_part).map_err(|_| {
        ToolError::InvalidInput("Plan filename must contain a valid UUID".to_string())
    })?;

    Ok(())
}

pub(crate) const MAX_PLAN_FILE_SIZE: u64 = 10 * 1024 * 1024;

pub(crate) const MAX_TITLE_LENGTH: usize = 200;
pub(crate) const MAX_DESCRIPTION_LENGTH: usize = 5000;

use std::sync::OnceLock;

#[derive(Debug, Deserialize)]
pub(crate) struct RalphLoopConfig {
    #[serde(default)]
    pub(crate) forward: RalphForward,
    #[serde(default)]
    pub(crate) verification: RalphVerification,
    #[serde(default)]
    pub(crate) epistemic: EpistemicConfig,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RalphForward {
    #[serde(default = "default_max_iterations")]
    pub(crate) max_iterations: u32,
    #[serde(default = "default_true")]
    fresh_context: bool,
    #[serde(default = "default_true")]
    state_on_disk: bool,
}

impl Default for RalphForward {
    fn default() -> Self {
        Self {
            max_iterations: default_max_iterations(),
            fresh_context: true,
            state_on_disk: true,
        }
    }
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RalphVerification {
    #[serde(default)]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) require_all_pass: bool,
    #[serde(default)]
    pub(crate) task_type_commands: Vec<TaskTypeCommands>,
    #[serde(default)]
    pub(crate) criteria_policy: CriteriaPolicy,
    #[serde(default)]
    pub(crate) spec_checks: SpecCheckPolicy,
    #[serde(default = "default_true")]
    pub(crate) spec_check_generation: bool,
}

#[derive(Debug, Deserialize, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CriteriaPolicy {
    #[default]
    Downgrade,
    Strict,
    Off,
}

impl std::fmt::Display for CriteriaPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CriteriaPolicy::Downgrade => write!(f, "downgrade"),
            CriteriaPolicy::Strict => write!(f, "strict"),
            CriteriaPolicy::Off => write!(f, "off"),
        }
    }
}

#[derive(Debug, Deserialize, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SpecCheckPolicy {
    #[default]
    Advisory,
    Block,
    Off,
}

impl std::fmt::Display for SpecCheckPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpecCheckPolicy::Advisory => write!(f, "advisory"),
            SpecCheckPolicy::Block => write!(f, "block"),
            SpecCheckPolicy::Off => write!(f, "off"),
        }
    }
}

static LAST_OBSERVED_POLICY: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, CriteriaPolicy>>,
> = std::sync::OnceLock::new();

pub(crate) fn audit_criteria_policy_flip(
    working_dir: &std::path::Path,
    current: CriteriaPolicy,
) -> CriteriaPolicy {
    let lock = LAST_OBSERVED_POLICY
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let Ok(mut map) = lock.lock() else {
        tracing::warn!("Failed to acquire criteriaPolicy audit lock");
        return current;
    };

    let last = map.get(working_dir).copied();
    map.insert(working_dir.to_path_buf(), current);

    if let Some(prev) = last
        && prev != current
    {
        let timestamp = chrono::Utc::now().to_rfc3339();
        super::epistemic::add_belief(
            &format!("ralph_loop:criteria_policy:{}", working_dir.display()),
            &format!("{prev} → {current} (flipped at {timestamp})"),
            super::epistemic::Confidence::Verified,
            "plan_tool:criteria_policy_audit",
        );
        tracing::info!(
            "criteria_policy flipped: {prev} → {current} at {timestamp} (working_dir: {})",
            working_dir.display()
        );
    }

    current
}

#[derive(Debug, Deserialize)]
pub(crate) struct TaskTypeCommands {
    pub(crate) task_type: String,
    pub(crate) commands: Vec<String>,
}

fn default_max_iterations() -> u32 {
    20
}

fn default_true() -> bool {
    true
}

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
pub(crate) struct EpistemicConfig {
    #[serde(default = "default_true")]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) confidence_levels: Vec<String>,
    #[serde(default = "default_true")]
    pub(crate) decay_enabled: bool,
    #[serde(default = "default_decay_interval_hours")]
    pub(crate) decay_interval_hours: u64,
    #[serde(default = "default_true")]
    pub(crate) contradiction_detection: bool,
    #[serde(default = "default_true")]
    pub(crate) source_required: bool,
}

impl Default for EpistemicConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            confidence_levels: vec![
                "verified".into(),
                "inferred".into(),
                "uncertain".into(),
                "contradicted".into(),
            ],
            decay_enabled: true,
            decay_interval_hours: default_decay_interval_hours(),
            contradiction_detection: true,
            source_required: true,
        }
    }
}

fn default_decay_interval_hours() -> u64 {
    720
}

pub(crate) fn ralph_config_path(working_dir: &Path) -> Option<PathBuf> {
    let project = working_dir.join("ralph_loop.toml");
    if project.is_file() {
        return Some(project);
    }
    super::toml_hot_reload::safety_path("ralph_loop.toml")
}

pub(crate) fn ralph_loop_config(working_dir: &Path) -> Option<std::sync::Arc<RalphLoopConfig>> {
    static CONFIG: OnceLock<
        std::sync::Mutex<
            std::collections::HashMap<PathBuf, super::toml_hot_reload::HotToml<RalphLoopConfig>>,
        >,
    > = OnceLock::new();
    let path = ralph_config_path(working_dir)?;
    let cache = CONFIG.get_or_init(Default::default);
    let Ok(mut guard) = cache.lock() else {
        return None;
    };
    guard
        .entry(path.clone())
        .or_insert_with(|| super::toml_hot_reload::HotToml::new(path, "Ralph loop config"))
        .get()
}

pub(crate) fn run_verification_command(cmd: &str, working_dir: &std::path::Path) -> (i32, String) {
    let output = {
        use crate::shim::utils::shell::PushShellCommand;
        let (shell, shell_arg) = crate::utils::shell::shell_pair();
        std::process::Command::new(shell)
            .push_shell_command(shell_arg, cmd)
            .current_dir(working_dir)
            .output()
    };

    match output {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let combined = format!("{stdout}{stderr}");
            (out.status.code().unwrap_or(-1), combined)
        }
        Err(e) => (-1, format!("Failed to execute verification command: {e}")),
    }
}

pub(crate) fn truncate_output(output: &str, max_bytes: usize) -> String {
    if output.len() <= max_bytes {
        return output.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !output.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...[truncated]", &output[..end])
}

pub(crate) fn parse_test_pass_count(output: &str) -> Option<usize> {
    parse_cargo_test_pass_count(output)
        .or_else(|| parse_jest_style_pass_count(output))
        .or_else(|| parse_pytest_pass_count(output))
        .or_else(|| parse_dart_pass_count(output))
        .or_else(|| parse_go_pass_count(output))
}

fn parse_jest_style_pass_count(output: &str) -> Option<usize> {
    let lower = output.to_lowercase();
    let line = lower
        .lines()
        .find(|l| l.trim_start().starts_with("tests:") || l.trim_start().starts_with("tests "))?;
    let idx = line.find("passed")?;
    digits_before(&line[..idx])
}

fn parse_pytest_pass_count(output: &str) -> Option<usize> {
    let lower = output.to_lowercase();
    if lower.contains("no tests ran") {
        return Some(0);
    }
    let line = lower
        .lines()
        .find(|l| l.contains(" passed") && (l.contains("=====") || l.contains(" in ")))?;
    let idx = line.find(" passed")?;
    digits_before(&line[..idx])
}

fn parse_dart_pass_count(output: &str) -> Option<usize> {
    let lower = output.to_lowercase();
    if !lower.contains("all tests passed") {
        return None;
    }
    let line = lower.lines().find(|l| l.contains("all tests passed"))?;
    let plus = line.rfind('+')?;
    let after: String = line[plus + 1..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    after.parse().ok()
}

fn parse_go_pass_count(output: &str) -> Option<usize> {
    let lower = output.to_lowercase();
    if lower.contains("[no test files]") || lower.contains("no test files") {
        return Some(0);
    }
    lower.lines().any(|l| l.starts_with("ok  ")).then_some(1)
}

fn digits_before(haystack: &str) -> Option<usize> {
    let num: String = haystack
        .chars()
        .rev()
        .skip_while(|c| c.is_whitespace())
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    num.parse().ok()
}

pub(crate) fn parse_cargo_test_pass_count(output: &str) -> Option<usize> {
    let lower = output.to_lowercase();
    let marker = "test result:";
    let pos = lower.find(marker)?;
    let after = &lower[pos + marker.len()..];
    let passed_pos = after.find("passed")?;
    let before_passed = &after[..passed_pos];
    let num_str: String = before_passed
        .chars()
        .rev()
        .skip_while(|c| c.is_whitespace())
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    num_str.parse::<usize>().ok()
}

pub(crate) fn commands_for_type(
    verification: &RalphVerification,
    task_type: &str,
) -> Option<Vec<String>> {
    if !verification.enabled {
        return None;
    }
    let type_lower = task_type.to_lowercase();
    verification
        .task_type_commands
        .iter()
        .find(|tc| tc.task_type.to_lowercase() == type_lower)
        .filter(|tc| !tc.commands.is_empty())
        .map(|tc| tc.commands.clone())
}

pub(crate) fn verify_with(
    task_type: &str,
    task_order: usize,
    commands: &[String],
    require_all: bool,
    run: &mut dyn FnMut(&str) -> (i32, String),
) -> std::result::Result<(), String> {
    let mut failures: Vec<String> = Vec::new();

    for cmd in commands {
        let (exit_code, output) = run(cmd);
        if exit_code == 0 {
            if let Some(passed) = parse_test_pass_count(&output)
                && passed == 0
            {
                let truncated = truncate_output(&output, 500);
                failures.push(format!(
                    "`{cmd}` exited 0 but ran 0 tests (vacuous pass)\n{truncated}"
                ));
                tracing::warn!(
                    "Verification vacuous for task #{task_order}: {cmd} exited 0 with 0 tests passed"
                );
                if !require_all {
                    return Err(format!(
                        "Verification gate REJECTED for task #{task_order} (type={task_type}):\n\
                         The command `{cmd}` exited with code 0 but ran 0 tests. A filter \
                         that matches nothing, or a disabled test suite, is not a verified \
                         completion. Fix the filter or re-enable the tests and try again.\n\n\
                         {truncated}"
                    ));
                }
            }
            continue;
        }
        let truncated = truncate_output(&output, 500);
        failures.push(format!("`{cmd}` exited {exit_code}\n{truncated}"));
        tracing::warn!("Verification failed for task #{task_order}: {cmd} exited {exit_code}");
        if !require_all {
            return Err(format!(
                "Verification gate REJECTED for task #{task_order} (type={task_type}):\n{truncated}\n\n\
                 The command `{cmd}` exited with code {exit_code}. Fix the issue and try \
                 completing again. The Ralph loop does not accept self-reported success \
                 when verification commands fail."
            ));
        }
    }

    if failures.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Verification gate REJECTED for task #{task_order} (type={task_type}):\n{}\n\n\
         Fix the issues and try completing again. The Ralph loop does not accept \
         self-reported success when verification commands fail.",
        failures.join("\n\n")
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VerificationOutcome {
    Verified,
    NotConfigured,
    Disabled,
}

fn verify_task_completion(
    task_type: &str,
    task_order: usize,
    working_dir: &std::path::Path,
) -> std::result::Result<VerificationOutcome, String> {
    let Some(config) = ralph_loop_config(working_dir) else {
        return Ok(VerificationOutcome::Disabled);
    };
    if !config.verification.enabled {
        return Ok(VerificationOutcome::Disabled);
    }
    let commands = match commands_for_type(&config.verification, task_type) {
        Some(cmds) => cmds,
        None => match super::project_runner::fallback_commands(working_dir, task_type) {
            Some(cmds) => {
                tracing::info!(
                    "Ralph loop: no configured commands for type={task_type}; verifying with \
                     the project's own runner instead of skipping: {cmds:?}"
                );
                cmds
            }
            None => return Ok(VerificationOutcome::NotConfigured),
        },
    };

    tracing::info!(
        "Ralph loop verification for task #{task_order} (type={task_type}) in {}: {} commands",
        working_dir.display(),
        commands.len()
    );

    verify_with(
        task_type,
        task_order,
        &commands,
        config.verification.require_all_pass,
        &mut |cmd| run_verification_command(cmd, working_dir),
    )
    .map(|()| VerificationOutcome::Verified)
}

#[derive(Debug, Default)]
pub(crate) struct SpecCheckResult {
    pub(crate) passed: bool,
    pub(crate) note: Option<String>,
    pub(crate) rejected: bool,
    pub(crate) commands: Vec<String>,
}

fn describe_commands(commands: &[String]) -> String {
    if commands.is_empty() {
        return "(none)".to_string();
    }
    commands
        .iter()
        .map(|c| format!("`{c}`"))
        .collect::<Vec<_>>()
        .join(" then ")
}

pub(crate) fn build_spec_check_prompt(task: &PlanTask) -> String {
    let criteria = if task.acceptance_criteria.is_empty() {
        "(none stated)".to_string()
    } else {
        task.acceptance_criteria
            .iter()
            .map(|c| format!("- {c}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "A software task is about to start. Write the shell command that would prove \
         its acceptance criteria were met, so that command can be run when the task \
         finishes.\n\n\
         Title: {title}\nDescription: {description}\nAcceptance criteria:\n{criteria}\n\n\
         Rules:\n\
         - One command per line, and nothing else on the line. No numbering, no \
         bullets, no commentary.\n\
         - One simple command. No pipes, no redirects, no `&&`, no `;`, no command \
         substitution.\n\
         - The command must exit non-zero when the criterion is not met and 0 when \
         it is.\n\
         - The command must be runnable in the project root as it stands today, \
         before any of this work is done.\n\
         - If a criterion cannot be checked by running a command, answer none for it.\n\
         - If none of the criteria can be checked by running a command, answer NONE.\n\n\
         Answer with the commands, one per line, or NONE.",
        title = task.title,
        description = task.description,
    )
}

pub(crate) fn parse_generated_commands(reply: &str) -> Vec<String> {
    let mut commands: Vec<String> = Vec::new();
    for raw in reply.lines() {
        let line = raw.trim();
        let line = line.trim_start_matches(['-', '*', '>']).trim();
        let line = match line.split_once(". ") {
            Some((head, tail)) if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) => {
                tail.trim()
            }
            _ => line,
        };
        let line = line.trim().trim_matches('`').trim();
        if line.is_empty() || line.eq_ignore_ascii_case("none") {
            continue;
        }
        if !is_acceptable_check_command(line) {
            continue;
        }
        if !commands.iter().any(|c| c == line) {
            commands.push(line.to_string());
        }
    }
    commands
}

pub(crate) async fn generate_spec_check_commands(
    context: &ToolExecutionContext,
    task: &PlanTask,
) -> Vec<String> {
    use crate::provider::{ContentBlock, LLMRequest, Message, Provider, factory};
    use std::sync::Arc;

    let config = match crate::config::Config::load() {
        Ok(config) => config,
        Err(e) => {
            tracing::warn!("spec check generation: config load failed ({e}); no check generated");
            return Vec::new();
        }
    };
    let provider: Arc<dyn Provider> = match &context.provider_override {
        Some(injected) => Arc::clone(injected),
        None => {
            let built = match context
                .session_provider
                .as_deref()
                .filter(|name| factory::is_known_provider_name(&config, name))
            {
                Some(name) => factory::create_provider_by_name(&config, name).await,
                None => factory::create_provider(&config).await,
            };
            match built {
                Ok(provider) => provider,
                Err(e) => {
                    tracing::warn!(
                        "spec check generation: no provider resolved ({e}); no check generated"
                    );
                    return Vec::new();
                }
            }
        }
    };
    let mut request = LLMRequest::new(
        provider.default_model().to_string(),
        vec![Message::user(build_spec_check_prompt(task))],
    );
    request.temperature = Some(0.0);
    request.max_tokens = Some(256);
    let response = match provider.complete(request).await {
        Ok(response) => response,
        Err(e) => {
            tracing::warn!("spec check generation: model call failed ({e}); no check generated");
            return Vec::new();
        }
    };
    let text = response
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("");
    let commands = parse_generated_commands(&text);
    if commands.is_empty() {
        tracing::info!(
            "spec check generation: model proposed no runnable command for task #{}",
            task.order
        );
    } else {
        tracing::info!(
            "spec check generation: model proposed {} command(s) for task #{}: {}",
            commands.len(),
            task.order,
            describe_commands(&commands)
        );
    }
    commands
}

pub(crate) fn lock_spec_check_if_absent(
    plan: &mut PlanDocument,
    order: usize,
    working_dir: &Path,
) -> Option<String> {
    let policy = ralph_loop_config(working_dir)
        .map(|c| c.verification.spec_checks)
        .unwrap_or_default();
    if policy == SpecCheckPolicy::Off {
        return None;
    }
    let task = plan.get_task_by_order_mut(order)?;
    if task.spec_check.is_some() {
        return None;
    }
    let commands = extract_check_commands(&task.acceptance_criteria);
    if commands.is_empty() {
        return None;
    }
    let note = format!(
        "🔒 Locked spec check: {}. It hashes to {} and runs when this task completes. \
         Editing the criteria afterwards voids it.",
        describe_commands(&commands),
        &SpecCheck::lock(commands.clone()).sha256[..12],
    );
    task.spec_check = Some(SpecCheck::lock(commands));
    Some(note)
}

pub(crate) async fn lock_generated_spec_check_if_absent(
    plan: &mut PlanDocument,
    order: usize,
    context: &ToolExecutionContext,
) -> Option<String> {
    let working_dir = context.working_dir();
    let config = ralph_loop_config(&working_dir)?;
    if config.verification.spec_checks == SpecCheckPolicy::Off
        || !config.verification.spec_check_generation
    {
        return None;
    }
    if plan.get_task_by_order(order)?.spec_check.is_some() {
        return None;
    }
    let task = plan.get_task_by_order(order)?.clone();
    let commands = generate_spec_check_commands(context, &task).await;
    if commands.is_empty() {
        return None;
    }
    let lock = SpecCheck::lock_generated(commands.clone());
    let note = format!(
        "🔒 Locked a MODEL-WRITTEN spec check: {}. It hashes to {} and runs when this          task completes, but it is advisory only until you confirm it: a generated check          never rejects a completion. Call 'start' with confirm_spec_check=true to accept          it, or rewrite the task's acceptance criteria to name the command you want.",
        describe_commands(&commands),
        &lock.sha256[..12],
    );
    plan.get_task_by_order_mut(order)?.spec_check = Some(lock);
    Some(note)
}

pub(crate) fn confirm_generated_spec_check(
    plan: &mut PlanDocument,
    order: usize,
) -> Option<String> {
    let task = plan.get_task_by_order_mut(order)?;
    let lock = task.spec_check.as_mut()?;
    if lock.source != SpecCheckSource::Generated || lock.confirmed {
        return None;
    }
    lock.confirmed = true;
    Some(format!(
        "✅ Confirmed the generated spec check: {}. It may now reject a completion under \
         spec_checks = \"block\".",
        describe_commands(&lock.commands)
    ))
}

pub(crate) fn run_locked_spec_check(
    plan: &PlanDocument,
    task_order: usize,
    working_dir: &Path,
) -> SpecCheckResult {
    let policy = ralph_loop_config(working_dir)
        .map(|c| c.verification.spec_checks)
        .unwrap_or_default();
    if policy == SpecCheckPolicy::Off {
        return SpecCheckResult::default();
    }
    let Some(task) = plan.get_task_by_order(task_order) else {
        return SpecCheckResult::default();
    };
    let Some(lock) = task.spec_check.as_ref() else {
        return SpecCheckResult::default();
    };
    if lock.commands.is_empty() {
        return SpecCheckResult::default();
    }

    let current = extract_check_commands(&task.acceptance_criteria);
    let stale = lock.source == SpecCheckSource::Criteria && !lock.matches(&current);
    let note = if !stale {
        match verify_with(
            &task.task_type.to_string(),
            task_order,
            &lock.commands,
            true,
            &mut |cmd| run_verification_command(cmd, working_dir),
        ) {
            Ok(()) => {
                tracing::info!(
                    "Ralph loop: locked spec check passed for task #{task_order}: {}",
                    describe_commands(&lock.commands)
                );
                return SpecCheckResult {
                    passed: true,
                    note: None,
                    rejected: false,
                    commands: lock.commands.clone(),
                };
            }
            Err(msg) => format!("the locked spec check failed:\n{msg}"),
        }
    } else {
        format!(
            "the check locked at 'start' no longer matches this task's acceptance criteria, \
             so it was not run. Locked: {}. Now: {}. Start the task again once the criteria \
             are final to lock the version you mean.",
            describe_commands(&lock.commands),
            describe_commands(&current),
        )
    };

    let policy_wants_reject = policy == SpecCheckPolicy::Block;
    let rejected = policy_wants_reject && lock.may_block();
    let note = if policy_wants_reject && !lock.may_block() {
        format!(
            "{note}\n\n(spec_checks is \"block\", but this check was written by a model and \
             has not been confirmed, so it cannot reject the completion. Pass \
             confirm_spec_check=true to 'start' to accept it, or rewrite the criteria to \
             name the command you want.)"
        )
    } else {
        note
    };
    tracing::warn!(
        "Ralph loop: spec check for task #{task_order} {} (spec_checks={policy})",
        if rejected {
            "rejected the completion"
        } else {
            "downgraded the completion"
        }
    );
    SpecCheckResult {
        passed: false,
        note: Some(note),
        rejected,
        commands: lock.commands.clone(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CriteriaVerdict {
    Accept,
    Downgrade,
    Reject,
}

pub(crate) fn criteria_verdict(
    policy: CriteriaPolicy,
    outcome: VerificationOutcome,
) -> CriteriaVerdict {
    match outcome {
        VerificationOutcome::Verified | VerificationOutcome::Disabled => CriteriaVerdict::Accept,
        VerificationOutcome::NotConfigured => match policy {
            CriteriaPolicy::Strict => CriteriaVerdict::Reject,
            CriteriaPolicy::Downgrade => CriteriaVerdict::Downgrade,
            CriteriaPolicy::Off => CriteriaVerdict::Accept,
        },
    }
}

const SHA_CLAIM_KEYWORDS: [&str; 5] = ["committed", "commit", "pushed", "push", "sha"];

const SHA_CLAIM_WINDOW: usize = 32;

const NON_COMMIT_HEX_TOKENS: [&str; 1] = ["ed25519"];

pub(crate) fn extract_sha_claims(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let bytes = text.as_bytes();
    let mut claims: Vec<String> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
            i += 1;
        }
        let run = &text[start..i];
        let is_hex = run.bytes().all(|b| b.is_ascii_hexdigit());
        let is_non_commit = NON_COMMIT_HEX_TOKENS.contains(&run.to_ascii_lowercase().as_str());
        if is_hex && !is_non_commit && (7..=40).contains(&run.len()) {
            let mut window_start = start.saturating_sub(SHA_CLAIM_WINDOW);
            while window_start > 0 && !lower.is_char_boundary(window_start) {
                window_start += 1;
            }
            let before = &lower[window_start..start];
            let file_hash_ctx = before.contains("sha256") || before.contains("sha512");
            let claimed = SHA_CLAIM_KEYWORDS.iter().any(|k| before.contains(k));
            if claimed && !file_hash_ctx && !claims.iter().any(|c| c.eq_ignore_ascii_case(run)) {
                claims.push(run.to_string());
            }
        }
    }
    claims
}

pub(crate) fn verify_sha_receipts(
    output: &str,
    working_dir: &Path,
) -> std::result::Result<(), String> {
    let claims = extract_sha_claims(output);
    if claims.is_empty() {
        return Ok(());
    }
    let probe = std::process::Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .current_dir(working_dir)
        .output();
    match probe {
        Ok(out) if out.status.success() => {}
        _ => return Ok(()),
    }
    let mut missing: Vec<String> = Vec::new();
    for sha in &claims {
        let out = std::process::Command::new("git")
            .args(["cat-file", "-e", sha])
            .current_dir(working_dir)
            .output();
        let exists = matches!(out, Ok(o) if o.status.success());
        if !exists {
            missing.push(sha.clone());
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "The completion claims commit(s) {} but they do not exist in the git object store \
         at {} (`git cat-file -e` failed for each; an ambiguous prefix also fails). \
         Receipt binding (#1011): a commit claim is only accepted when the commit exists. \
         If the work is done, actually commit it (or fix the sha), then complete again.",
        missing.join(", "),
        working_dir.display()
    ))
}

pub(crate) fn validate_string(s: &str, max_len: usize, field_name: &str) -> Result<()> {
    if s.is_empty() || s.trim().is_empty() {
        return Err(ToolError::InvalidInput(format!(
            "{} cannot be empty",
            field_name
        )));
    }

    if s.len() > max_len {
        return Err(ToolError::InvalidInput(format!(
            "{} exceeds maximum length of {} characters (got {})",
            field_name,
            max_len,
            s.len()
        )));
    }

    Ok(())
}

#[async_trait]
impl Tool for PlanTool {
    fn name(&self) -> &str {
        "plan"
    }

    fn description(&self) -> &str {
        "Manage a structured task plan for multi-step work. TWO TRACKS on `init`: \
         checklist (`mode`=\"checklist\", or inline `tasks` present) goes to Editing first \
         so the user can review before execution; design (`mode`=\"design\", or no tasks) \
         creates a session plan .md to refine and WAITS for the user to Approve it. Both \
         tracks go Active only on user Approve. While a plan is Editing, checklist \
         operations are refused and only the session .md is writable (design track). \
         \n\nOPERATIONS: `init` (create a plan, or import from a JSON `file_path`; allowed only \
         when no plan is live), `add_tasks` (append one or more tasks in a single call — the \
         primary append op), `add_task` (alias appending a single task), `start` (begin the \
         next task, or a specific one via `task_order`), `complete` (finish a task and \
         next eligible row is reported as a hint; auto-start is opt-in via
         `[agent] plan_auto_start`), `discard` (USER-ONLY: refused unless the \
         session granted plan autonomy — the user discards via /discard or the plan card's \
         Discard button), `show_plan` (read-only: report the current plan + checklist progress, e.g. \
         to answer 'what's the plan / where are we'). `add_tasks`/`add_task`/`start`/`complete` \
         are Active-only. \
         \n\nAPPROVAL: by default a plan waits in Editing for the USER to Approve (button / \
         /execute) before `start` works. If the user grants autonomy ('go for it', 'no \
         hand-holding', 'don't wait for me'), call `grant_autonomy` then `approve` to \
         self-approve and proceed WITHOUT the user; `approve` is refused unless autonomy was \
         granted. Even with autonomy you may still leave the plan for the user to Approve when \
         you judge it needs review. `revoke_autonomy` turns self-approval back off. \
         \n\nFLOW (checklist, no autonomy): init with `tasks` → WAIT for user Approve → start → (do the work) → complete → \
         (next eligible reported as hint; cascade opt-in via plan_auto_start) → complete → … `start` and `complete` return the FULL task details \
         (description, acceptance criteria, dependencies), so the plan doubles as durable \
         memory across context compactions — call `start` with no args to re-surface the \
         in-progress task's details after a compaction. \
         \n\nWHEN TO USE: call `plan` BEFORE starting any task with 3+ distinct steps, dependencies \
         between steps, that touches multiple files, or that spans multiple commits; when the user \
         asks for a plan/roadmap; when a request describes >2 deliverables; or when the user will \
         step away while you work. Skip planning for trivial single-tool answers. \
         \n\nMARK PROGRESS AS YOU GO: after each task's work is VERIFIED done (command exited 0, file \
         written, tests/clippy pass), immediately call `complete` for it before moving on. The TUI \
         progress widget counts only completed tasks, so a stale 0/N while work is done means a \
         `complete` was skipped, not that progress is tracked some other way. \
         \n\nACCEPTANCE CRITERIA: criteria are the contract a completion is judged \
         against. Each criterion must name a runnable command and the outcome it \
         must produce, e.g. 'cargo test --all-features --lib backfill_sweep reports \
         4 passed, 0 failed'. Prose outcomes ('works correctly', 'edge cases \
         handled') cannot be re-checked by a third party. 1-3 checkable criteria \
         per task. A task with no criteria can still complete, but the Ralph \
         verification gate logs it as Uncertain: silence is not proof. \
         \n\nDETAILS: `start` is idempotent on an in-progress task and resets a failed task for \
         retry. `complete` takes action=\"success\" (default), \"fail\", or \"skip\". Ordering of \
         dependencies is by task order number (1-based). A started task's acceptance criteria \
         become the session goal until it completes. Completing the last task archives the plan. \
         \n\nIMPORT: `init` with an absolute `file_path` (non-empty tasks required) goes to \
         Editing for user review and waits for an explicit user Approve; the tool \
         auto-approve policy does NOT satisfy the plan approval gate unless the \
         operator opts out via `[agent] plan_require_approval = false` (#20). \
         BUNDLED REFERENCE PLANS: source at `src/docs/reference/plans/` (embedded), runtime at \
         `~/.opencrabs/profiles/<profile>/plans/`. See `coding-plans/rust-fast.json` etc. and \
         `plan-json-spec.md`. \
         \n\nRE-TESTING AFTER BUG FIX: plans are forward-only — a completed task stays completed. \
         If a later task introduces a bug an earlier test would catch, `add_tasks` a new test task \
         rather than re-opening the completed one."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "operation": {
                    "type": "string",
                    "enum": ["init", "add_tasks", "add_task", "start", "complete", "approve", "discard", "show_plan", "grant_autonomy", "revoke_autonomy"],
                    "description": "init (create/import a plan), add_tasks (append one or more tasks — primary), add_task (alias, single task), start (begin next/specific task), complete (finish a task; reports next eligible as a hint), approve (self-approve Editing→Active, only if the user granted autonomy), discard (abandon the live plan → no plan; call only when the user asks to scrap/replace it), show_plan (return the current plan state, read-only), grant_autonomy (allow self-approval this session — call only when the user says to proceed without approving), revoke_autonomy (require user Approve again)"
                },
                "mode": {
                    "type": "string",
                    "enum": ["design", "checklist"],
                    "description": "init track: design (session .md, wait for user Approve; requires empty tasks) or checklist (inline tasks, Active immediately). Omitted: tasks present imply checklist, none imply design."
                },
                "title": {
                    "type": "string",
                    "description": "Plan title (init create mode) or task title (add_task)"
                },
                "description": {
                    "type": "string",
                    "description": "Task description (add_task)"
                },
                "file_path": {
                    "type": "string",
                    "description": "Import mode: absolute path to a plan JSON file on disk (init). Takes precedence over title."
                },
                "working_directory": {
                    "type": "string",
                    "description": "Optional absolute path to the repo the plan's work executes in (init). Receipt binding verifies claimed commit shas against this repo instead of the session cwd (#1452). Must exist."
                },
                "tasks": {
                    "type": "array",
                    "items": { "type": "object" },
                    "description": "Task definitions for init checklist mode or add_tasks — each: {title, description?, task_type?, complexity?, dependencies?, acceptance_criteria?}. init with tasks creates the plan and all tasks in one call; add_tasks appends (at least one)."
                },
                "task_type": {
                    "type": "string",
                    "enum": ["research", "edit", "create", "delete", "test", "refactor", "documentation", "configuration", "build"],
                    "description": "Type of task (add_task; defaults to other)"
                },
                "dependencies": {
                    "type": "array",
                    "items": { "type": "integer" },
                    "description": "Task order numbers (1-based) that must complete first (add_task)"
                },
                "complexity": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 5,
                    "default": 3,
                    "description": "Task complexity from 1 (simple) to 5 (very complex) (add_task)"
                },
                "acceptance_criteria": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Checkable acceptance criteria: each names a runnable command and its expected outcome, e.g. 'cargo test --lib <filter> reports 0 failed' (init tasks + add_tasks)"
                },
                "task_order": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Task number (1-based). Required for complete; optional for start (omit to pick the next task)."
                },
                "confirm_spec_check": {
                    "type": "boolean",
                    "description": "start only: confirm a MODEL-WRITTEN spec check (#2063) so it may reject a completion under spec_checks = \"block\". A criteria-derived check needs no confirmation; a generated one stays advisory until this is passed."
                },
                "isolated": {
                    "type": "boolean",
                    "description": "start only: true = a DEDICATED SUBAGENT SESSION is spawned to complete this task; this call blocks until the subagent returns and its result is verified against the plan on disk. false = no subagent is spawned; you execute the task yourself inline. Omit = config decides (agent.plan_isolated_execution, default false = you execute inline; set that key true or pass isolated:true for a dedicated subagent session)."
                },
                "action": {
                    "type": "string",
                    "enum": ["success", "fail", "skip"],
                    "description": "How a task finished (complete): success (default), fail (retry later via start), or skip"
                },
                "output": {
                    "type": "string",
                    "description": "Task result / output, stored on the task (complete)"
                },
                "insert_before": {
                    "description": "Insert task(s) before a specific position. Can be a 1-based order number, or semantic tokens 'final' / 'last' (targets before the final acceptance/gate task). Rejects positions at or before completed tasks.",
                    "oneOf": [
                        { "type": "integer", "minimum": 1 },
                        { "type": "string" }
                    ]
                },
                "insert_after": {
                    "description": "Insert task(s) after a specific position. Can be a 1-based order number, or semantic token 'current' (targets after the in-progress or next task). Rejects positions before the latest completed task.",
                    "oneOf": [
                        { "type": "integer", "minimum": 1 },
                        { "type": "string" }
                    ]
                },
                "full": {
                    "type": "boolean",
                    "description": "show_plan only: when true, returns the entire uncollapsed checklist without accordion folding."
                }
            },
            "required": ["operation"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![ToolCapability::PlanManagement]
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn requires_approval_for_input(&self, input: &Value) -> bool {
        input
            .get("operation")
            .and_then(|v| v.as_str())
            .map(|op| op == "init")
            .unwrap_or(false)
    }

    fn validate_input(&self, input: &Value) -> Result<()> {
        let _: PlanOperation = serde_json::from_value(input.clone())
            .map_err(|e| ToolError::InvalidInput(format!("Invalid input: {}", e)))?;
        Ok(())
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult> {
        let operation: PlanOperation = serde_json::from_value(input)?;

        let plan_sid = context.plan_session_override.unwrap_or(context.session_id);

        let session_dir = crate::config::opencrabs_home()
            .join("agents")
            .join("session");
        let _ = std::fs::create_dir_all(&session_dir);
        let plan_filename = format!(".opencrabs_plan_{}.json", plan_sid);
        let plan_file = session_dir.join(&plan_filename);

        validate_plan_file_path(&plan_file, &session_dir)?;

        let mut plan: Option<PlanDocument> = crate::utils::plan_files::load_plan(plan_sid).await;
        let state = crate::utils::plan_files::plan_mode_state(plan_sid).await;

        if context.plan_session_override.is_some() {
            return Ok(ToolResult::error(
                "⛔ Plan tool is unavailable to delegated worker sessions. Do the assigned \
                 work with real tool calls, then report the outcome in your final message — \
                 your parent session records the verdict on the checklist."
                    .to_string(),
            ));
        }

        let result = match operation {
            PlanOperation::Init {
                title,
                file_path,
                mode,
                tasks,
                working_directory,
            } => {
                use crate::shim::utils::plan_files::PlanModeState;
                match state {
                    PlanModeState::PostInitEditing => {
                        return Ok(ToolResult::error(
                            "A design plan is already live for this session (Editing). \
                             Refine the session plan .md and wait for user Approve, or \
                             ask the user to /discard it before creating a new plan."
                                .to_string(),
                        ));
                    }
                    PlanModeState::Active => {
                        return Ok(ToolResult::error(
                            "A checklist is already Active for this session. Complete \
                             its remaining tasks, or ask the user to /discard it before \
                             creating a new plan."
                                .to_string(),
                        ));
                    }
                    PlanModeState::NoPlan | PlanModeState::PreInitEditing => {}
                }

                let require_approval = plan_require_approval_enabled();

                let validated_working_directory = match working_directory.as_deref() {
                    Some(dir) => {
                        validate_plan_working_directory(dir)?;
                        Some(dir.to_string())
                    }
                    None => None,
                };

                if let Some(path) = file_path {
                    let import_path = std::path::Path::new(&path);
                    if !import_path.is_absolute() {
                        return Err(ToolError::InvalidInput(
                            "Import path must be absolute".to_string(),
                        ));
                    }
                    if import_path.exists() {
                        let meta = std::fs::symlink_metadata(import_path).map_err(ToolError::Io)?;
                        if meta.is_symlink() {
                            return Err(ToolError::InvalidInput(
                                "Import path contains a symlink (security restriction)".to_string(),
                            ));
                        }
                    }
                    let metadata = tokio::fs::metadata(&import_path)
                        .await
                        .map_err(ToolError::Io)?;
                    if metadata.len() > MAX_PLAN_FILE_SIZE {
                        return Err(ToolError::InvalidInput(format!(
                            "Import file too large: {} bytes (max: {} bytes)",
                            metadata.len(),
                            MAX_PLAN_FILE_SIZE
                        )));
                    }
                    let content = tokio::fs::read_to_string(&import_path)
                        .await
                        .map_err(ToolError::Io)?;
                    let mut imported: PlanDocument = serde_json::from_str(&content)
                        .map_err(|e| ToolError::InvalidInput(format!("Invalid plan JSON: {e}")))?;

                    let mut missing_root = Vec::new();
                    if imported.title.trim().is_empty() {
                        missing_root.push("'title'");
                    }
                    if imported.description.trim().is_empty() {
                        missing_root.push("'description'");
                    }
                    if !missing_root.is_empty() {
                        return Ok(ToolResult::error(format!(
                            "Import refused: root {} must be present and non-empty \
                             (plan-json-spec.md requires title, description, and tasks)",
                            missing_root.join(" and ")
                        )));
                    }

                    for (idx, task) in imported.tasks.iter().enumerate() {
                        if task.title.trim().is_empty() || task.description.trim().is_empty() {
                            return Ok(ToolResult::error(format!(
                                "Import refused: task {} must have a non-empty title and \
                                 description (plan-json-spec.md requires both per task)",
                                idx + 1
                            )));
                        }
                    }

                    if let Some(existing_plan) = plan.as_ref() {
                        tracing::info!(
                            "Importing plan '{}' over existing plan '{}'",
                            imported.title,
                            existing_plan.title
                        );
                    }

                    let old_to_new: std::collections::HashMap<uuid::Uuid, uuid::Uuid> = imported
                        .tasks
                        .iter()
                        .map(|t| (t.id, uuid::Uuid::new_v4()))
                        .collect();

                    imported.id = uuid::Uuid::new_v4();
                    imported.session_id = plan_sid;
                    imported.status = PlanStatus::Editing;
                    imported.created_at = Utc::now();
                    imported.updated_at = Utc::now();
                    imported.approved_at = None;
                    imported.approval_source = None;

                    imported.working_directory = match validated_working_directory {
                        Some(dir) => Some(dir),
                        None => match imported.working_directory.take() {
                            Some(dir) => {
                                validate_plan_working_directory(&dir)?;
                                Some(dir)
                            }
                            None => None,
                        },
                    };

                    imported.resolve_index_deps();

                    for task in &imported.tasks {
                        for dep in &task.dependencies {
                            if let Some(dep_id) = dep.as_uuid()
                                && !old_to_new.contains_key(&dep_id)
                            {
                                return Err(ToolError::InvalidInput(format!(
                                    "Task '{}' depends on unknown task id {}",
                                    task.title, dep_id
                                )));
                            }
                        }
                    }

                    for (idx, task) in imported.tasks.iter_mut().enumerate() {
                        let new_id = old_to_new[&task.id];
                        task.id = new_id;
                        task.order = idx + 1;
                        task.complexity = if task.complexity == 0 {
                            default_complexity()
                        } else {
                            task.complexity.clamp(1, 5)
                        };
                        task.status = TaskStatus::Pending;
                        task.retry_count = 0;
                        task.notes = None;
                        task.dependencies = task
                            .dependencies
                            .iter()
                            .filter_map(|dep| {
                                dep.as_uuid()
                                    .and_then(|old_id| old_to_new.get(&old_id).copied())
                                    .map(TaskDep::Id)
                            })
                            .collect();
                    }

                    imported.validate_dependencies().map_err(|e| {
                        ToolError::InvalidInput(format!(
                            "Imported plan has invalid dependencies: {e}"
                        ))
                    })?;

                    if imported.tasks.is_empty() {
                        return Ok(ToolResult::error(
                            "Empty import is refused: the plan file has no tasks. Import \
                             needs a structured checklist; to design a plan from scratch, \
                             call init with mode=\"design\" instead."
                                .to_string(),
                        ));
                    }

                    let auto_active = context.auto_approve && !require_approval;
                    if auto_active {
                        imported.approve(ApprovalSource::Auto);
                    } else {
                        imported.pending_approval = true;
                    }

                    let count = imported.tasks.len();
                    let plan_title = imported.title.clone();
                    let list = render_task_list(&imported);
                    plan = Some(imported);

                    if auto_active {
                        format!(
                            "📋 Imported plan: {plan_title} ({count} tasks, Active — auto-approve). \
                             No user Approve step in this mode; call 'start' to begin executing."
                        )
                    } else {
                        format!(
                            "📋 Imported plan: {plan_title} ({count} tasks, Editing).\n\n{list}\n\n\
                             WAIT for the user to approve before calling 'start': checklist \
                             operations stay blocked until the plan is Active."
                        )
                    }
                } else {
                    let title = title.ok_or_else(|| {
                        ToolError::InvalidInput(
                            "init requires either 'title' (create) or 'file_path' (import)"
                                .to_string(),
                        )
                    })?;
                    validate_string(&title, MAX_TITLE_LENGTH, "Plan title")?;

                    let design = match mode.as_deref() {
                        Some("design") => {
                            if !tasks.is_empty() {
                                return Ok(ToolResult::error(
                                    "mode=\"design\" with inline tasks is refused: a design \
                                     plan starts as prose in the session .md and gets its \
                                     checklist after user Approve. Either drop the tasks, or \
                                     use mode=\"checklist\" to go Active with them now."
                                        .to_string(),
                                ));
                            }
                            true
                        }
                        Some("checklist") => {
                            if tasks.is_empty() {
                                return Ok(ToolResult::error(
                                    "mode=\"checklist\" with no tasks is refused: a checklist \
                                     init needs at least one inline task. Provide `tasks`, or \
                                     use mode=\"design\" to draft the plan as prose first."
                                        .to_string(),
                                ));
                            }
                            false
                        }
                        Some(other) => {
                            return Ok(ToolResult::error(format!(
                                "Unknown mode '{other}'. Use \"design\" (session .md, user \
                                 Approve) or \"checklist\" (inline tasks, Active now)."
                            )));
                        }
                        None => tasks.is_empty(),
                    };

                    let slash_armed = matches!(state, PlanModeState::PreInitEditing)
                        && matches!(
                            crate::utils::plan_files::pre_init_origin(plan_sid).await,
                            crate::utils::plan_files::PreInitOrigin::Slash
                        );
                    if design && context.auto_approve && !require_approval && !slash_armed {
                        return Ok(ToolResult::error(
                            "The design track under tool auto-approve is available only \
                             when the user entered Plan mode with the /plan command (the \
                             review gate). Use mode=\"checklist\" with inline tasks to \
                             proceed without a review pause, or ask the user to type \
                             /plan first."
                                .to_string(),
                        ));
                    }

                    if let Some(existing_plan) = plan.as_ref() {
                        tracing::info!(
                            "Replacing pre-init sidecar '{}' with new plan '{}'",
                            existing_plan.title,
                            title
                        );
                    }

                    let mut new_plan = PlanDocument::new(plan_sid, title.clone());
                    new_plan.status = PlanStatus::Editing;
                    new_plan.working_directory = validated_working_directory;

                    let policy = ralph_loop_config(&context.working_dir())
                        .map(|c| c.verification.criteria_policy)
                        .unwrap_or_default();

                    #[cfg(feature = "telegram")]
                    for it in &tasks {
                        if !it.description.is_empty()
                            && crate::channels::telegram::rich::mermaid::should_render_mermaid(
                                &it.description,
                            )
                        {
                            let parse_errors =
                                crate::channels::telegram::rich::mermaid::preflight_parse_errors(
                                    &it.description,
                                )
                                .await;
                            if !parse_errors.is_empty() {
                                return Ok(ToolResult::error(format_mermaid_plan_error(
                                    &format!("task description ('{}')", it.title),
                                    &parse_errors,
                                )));
                            }
                        }
                    }

                    for it in &tasks {
                        let parsed_type = parse_task_type(&it.task_type);
                        let order = new_plan.tasks.len() + 1;
                        validate_task_criteria_at_creation(
                            order,
                            &it.title,
                            &parsed_type,
                            &it.acceptance_criteria,
                            policy,
                        )?;
                    }

                    for it in tasks {
                        add_task_to_plan(
                            &mut new_plan,
                            it.title,
                            it.description,
                            &it.task_type,
                            &it.dependencies,
                            it.complexity,
                            it.acceptance_criteria,
                        )?;
                    }

                    let auto_active = !design && context.auto_approve && !require_approval;
                    if auto_active {
                        new_plan.approve(ApprovalSource::Auto);
                    } else {
                        new_plan.pending_approval = true;
                    }

                    let count = new_plan.tasks.len();
                    plan = Some(new_plan);

                    let md_path = if design {
                        Some(
                            crate::utils::plan_files::create_design_md(plan_sid, &title)
                                .await
                                .map_err(ToolError::Io)?,
                        )
                    } else {
                        None
                    };

                    if let Some(md_path) = &md_path {
                        format!(
                            "📋 Created design plan: {title} (Editing)\n\n\
                             Plan document: {}\n\n\
                             Write the design there (fill ## Context and the numbered \
                             ## Implementation steps), then WAIT for the user to approve \
                             the plan. Do NOT call 'start': checklist operations stay \
                             blocked until the plan is Active.",
                            md_path.display()
                        )
                    } else if auto_active {
                        format!(
                            "📋 Created plan: {title} ({count} tasks, Active — auto-approve). \
                             No user Approve step in this mode; call 'start' to begin executing."
                        )
                    } else {
                        format!(
                            "📋 Created plan: {title} ({count} tasks, Editing).\n\n\
                             The task list is ALREADY shown to the user in the plan card \
                             (the message carrying the Approve/Discard buttons). Do NOT \
                             repeat the tasks in your reply — that duplicates the card. \
                             Confirm the plan is ready in one short line and ask the user \
                             to approve.\n\n\
                             WAIT for the user to approve the plan before calling 'start'. \
                             Checklist operations are blocked until approval."
                        )
                    }
                }
            }

            PlanOperation::AddTasks {
                tasks,
                insert_before,
                insert_after,
            } => {
                if let Some(reason) = checklist_blocked_reason(state) {
                    return Ok(ToolResult::error(reason));
                }
                let current_plan = plan.as_mut().ok_or_else(|| {
                    ToolError::InvalidInput(
                        "No active plan. Create one with 'init' first.".to_string(),
                    )
                })?;
                if tasks.is_empty() {
                    return Ok(ToolResult::error(
                        "add_tasks needs at least one task in `tasks`.".to_string(),
                    ));
                }

                let target_idx = match resolve_insertion_index(
                    current_plan,
                    insert_before.as_ref(),
                    insert_after.as_ref(),
                ) {
                    Ok(idx) => idx,
                    Err(reason) => return Ok(ToolResult::error(reason)),
                };

                let policy = ralph_loop_config(&context.working_dir())
                    .map(|c| c.verification.criteria_policy)
                    .unwrap_or_default();

                #[cfg(feature = "telegram")]
                for it in &tasks {
                    if !it.description.is_empty()
                        && crate::channels::telegram::rich::mermaid::should_render_mermaid(
                            &it.description,
                        )
                    {
                        let parse_errors =
                            crate::channels::telegram::rich::mermaid::preflight_parse_errors(
                                &it.description,
                            )
                            .await;
                        if !parse_errors.is_empty() {
                            return Ok(ToolResult::error(format_mermaid_plan_error(
                                &format!("task description ('{}')", it.title),
                                &parse_errors,
                            )));
                        }
                    }
                }

                let mut added: Vec<String> = Vec::new();
                for (offset, it) in tasks.into_iter().enumerate() {
                    let task_title = it.title.clone();
                    let parsed_type = parse_task_type(&it.task_type);
                    let insertion_idx = target_idx + offset;
                    let order = insertion_idx + 1;

                    validate_task_criteria_at_creation(
                        order,
                        &task_title,
                        &parsed_type,
                        &it.acceptance_criteria,
                        policy,
                    )?;

                    let order = insert_task_to_plan(
                        current_plan,
                        insertion_idx,
                        it.title,
                        it.description,
                        &it.task_type,
                        &it.dependencies,
                        it.complexity,
                        it.acceptance_criteria,
                    )?;
                    added.push(format!("  {order}. {task_title}"));
                }
                let total = current_plan.tasks.len();
                let summary = format!(
                    "✓ Added {} task(s):\n{}\n  Plan now has {total} tasks.",
                    added.len(),
                    added.join("\n")
                );
                let checklist = crate::utils::plan_mode::format_active_checklist(current_plan);
                format!("{summary}\n\n{checklist}")
            }

            PlanOperation::AddTask {
                title,
                description,
                task_type,
                dependencies,
                complexity,
                acceptance_criteria,
                insert_before,
                insert_after,
            } => {
                if let Some(reason) = checklist_blocked_reason(state) {
                    return Ok(ToolResult::error(reason));
                }
                let current_plan = plan.as_mut().ok_or_else(|| {
                    ToolError::InvalidInput(
                        "No active plan. Create one with 'init' first.".to_string(),
                    )
                })?;

                let target_idx = match resolve_insertion_index(
                    current_plan,
                    insert_before.as_ref(),
                    insert_after.as_ref(),
                ) {
                    Ok(idx) => idx,
                    Err(reason) => return Ok(ToolResult::error(reason)),
                };

                let policy = ralph_loop_config(&context.working_dir())
                    .map(|c| c.verification.criteria_policy)
                    .unwrap_or_default();

                #[cfg(feature = "telegram")]
                if !description.is_empty()
                    && crate::channels::telegram::rich::mermaid::should_render_mermaid(&description)
                {
                    let parse_errors =
                        crate::channels::telegram::rich::mermaid::preflight_parse_errors(
                            &description,
                        )
                        .await;
                    if !parse_errors.is_empty() {
                        return Ok(ToolResult::error(format_mermaid_plan_error(
                            &format!("task description ('{title}')"),
                            &parse_errors,
                        )));
                    }
                }

                let parsed_type = parse_task_type(&task_type);
                let order = target_idx + 1;

                validate_task_criteria_at_creation(
                    order,
                    &title,
                    &parsed_type,
                    &acceptance_criteria,
                    policy,
                )?;

                let order = insert_task_to_plan(
                    current_plan,
                    target_idx,
                    title.clone(),
                    description,
                    &task_type,
                    &dependencies,
                    complexity,
                    acceptance_criteria,
                )?;
                let total = current_plan.tasks.len();
                let ttype = current_plan
                    .get_task_by_order(order)
                    .unwrap()
                    .task_type
                    .clone();
                let summary = format!(
                    "✓ Added task #{order}: {title}\n  Type: {ttype} | Complexity: {}★\n  Position: {order} of {total}",
                    complexity.clamp(1, 5)
                );
                let checklist = crate::utils::plan_mode::format_active_checklist(current_plan);
                format!("{summary}\n\n{checklist}")
            }

            PlanOperation::Start {
                task_order,
                isolated,
                confirm_spec_check,
            } => {
                if let Some(reason) = checklist_blocked_reason(state) {
                    return Ok(ToolResult::error(reason));
                }
                let current_plan = plan.as_mut().ok_or_else(|| {
                    ToolError::InvalidInput(
                        "No active plan. Create one with 'init' first.".to_string(),
                    )
                })?;
                if current_plan.tasks.is_empty() {
                    return Ok(ToolResult::error(
                        "Plan has no tasks yet. Add tasks with 'add_tasks' first.".to_string(),
                    ));
                }

                let target_order: Option<usize> = match task_order {
                    Some(o) => {
                        if current_plan.get_task_by_order(o).is_none() {
                            return Ok(ToolResult::error(format!("Task #{o} does not exist.")));
                        }
                        Some(o)
                    }
                    None => current_plan
                        .tasks
                        .iter()
                        .find(|t| matches!(t.status, TaskStatus::InProgress))
                        .map(|t| t.order)
                        .or_else(|| current_plan.next_executable_task().map(|t| t.order)),
                };

                match target_order {
                    None => {
                        if current_plan.tasks.iter().all(|t| {
                            matches!(t.status, TaskStatus::Completed | TaskStatus::Skipped)
                        }) {
                            format!(
                                "✅ Plan complete. All {} tasks done. The plan is archived; \
                                 the session has no live plan.",
                                current_plan.tasks.len()
                            )
                        } else {
                            let blocked = current_plan
                                .tasks
                                .iter()
                                .filter(|t| matches!(t.status, TaskStatus::Pending))
                                .map(|t| format!("  ⊘ Task #{}: {}", t.order, t.title))
                                .collect::<Vec<_>>()
                                .join("\n");
                            format!(
                                "No task is ready to start — remaining tasks are blocked by \
                                 incomplete dependencies or failed tasks:\n{blocked}"
                            )
                        }
                    }
                    Some(order) => {
                        let status = current_plan
                            .get_task_by_order(order)
                            .unwrap()
                            .status
                            .clone();
                        if matches!(status, TaskStatus::Pending) {
                            let task = current_plan.get_task_by_order(order).unwrap();
                            if !current_plan.dependencies_satisfied(task) {
                                let unmet = task
                                    .dependencies
                                    .iter()
                                    .filter_map(|d| d.as_uuid())
                                    .filter_map(|id| current_plan.get_task(&id))
                                    .filter(|dep| {
                                        !matches!(
                                            dep.status,
                                            TaskStatus::Completed | TaskStatus::Skipped
                                        )
                                    })
                                    .map(|dep| format!("Task {}", dep.order))
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                return Ok(ToolResult::error(format!(
                                    "⊘ Task #{order} blocked: waiting on {unmet}."
                                )));
                            }
                        }

                        let already_done =
                            matches!(status, TaskStatus::Completed | TaskStatus::Skipped);
                        let mut confirm_note: Option<String> = None;
                        let mut lock_note: Option<String> = None;
                        if !already_done {
                            if matches!(status, TaskStatus::Failed) {
                                let task = current_plan.get_task_by_order(order).unwrap();
                                let current_retries = task.retry_count;
                                let max_iter = ralph_loop_config(&context.working_dir())
                                    .map(|c| c.forward.max_iterations)
                                    .unwrap_or(20);
                                if (current_retries as u32) >= max_iter {
                                    return Ok(ToolResult::error(format!(
                                        "🔒 Ralph Loop iteration cap REACHED for task #{order}.\n\n\
                                         This task has failed {current_retries} times (max: {max_iter}). \
                                         The task is mechanically blocked. Either redesign the approach, \
                                         break it into smaller tasks, or ask the user to override."
                                    )));
                                }
                                tracing::info!(
                                    "Ralph loop: task #{order} retry {}/{max_iter}",
                                    current_retries + 1
                                );
                            }
                            current_plan.get_task_by_order_mut(order).unwrap().start();
                            current_plan.status = PlanStatus::Active;

                            lock_note = lock_spec_check_if_absent(
                                current_plan,
                                order,
                                &context.working_dir(),
                            );

                            if lock_note.is_none()
                                && current_plan
                                    .get_task_by_order(order)
                                    .is_some_and(|t| t.spec_check.is_none())
                            {
                                lock_note = lock_generated_spec_check_if_absent(
                                    current_plan,
                                    order,
                                    context,
                                )
                                .await;
                            }
                        }

                        if confirm_spec_check {
                            confirm_note = confirm_generated_spec_check(current_plan, order);
                        }

                        let mut isolation_note: Option<String> = None;
                        if !already_done {
                            let config_enabled = crate::config::Config::load()
                                .map(|c| c.agent.plan_isolated_execution)
                                .unwrap_or(true);
                            let (fresh_context, state_on_disk) =
                                ralph_loop_config(&context.working_dir())
                                    .map(|c| (c.forward.fresh_context, c.forward.state_on_disk))
                                    .unwrap_or((true, true));
                            let path = resolve_task_execution(
                                isolated,
                                config_enabled,
                                fresh_context,
                                state_on_disk,
                                context.plan_session_override.is_some(),
                                context.service_context.is_some(),
                                context.subagent_manager.is_some()
                                    && context.parent_tool_registry.is_some(),
                                matches!(status, TaskStatus::InProgress),
                            );
                            match path {
                                TaskExecutionPath::Isolated => {
                                    let snapshot = current_plan
                                        .get_task_by_order(order)
                                        .cloned()
                                        .expect("task resolved above");
                                    let brief = build_worker_brief(
                                        order,
                                        &snapshot,
                                        &context.working_dir(),
                                        &epistemic_task_flags(current_plan.id, order),
                                    );
                                    if let Err(e) =
                                        crate::utils::plan_files::save_plan(current_plan).await
                                    {
                                        return Ok(ToolResult::error(format!(
                                            "could not persist plan before spawn: {e}"
                                        )));
                                    }
                                    tracing::info!(
                                        "plan start #{order}: routing to isolated worker session"
                                    );
                                    match spawn_plan_worker(context, plan_sid, order, brief).await {
                                        Ok(worker_output) => {
                                            let reloaded =
                                                crate::utils::plan_files::load_plan(plan_sid).await;
                                            let (ok, report) = report_after_worker(
                                                order,
                                                reloaded.as_ref(),
                                                &worker_output,
                                            );
                                            tracing::info!(
                                                "plan start #{order}: worker collected, verdict recording pending ok={ok}"
                                            );
                                            let notice = subagent_outcome_notice(ok);
                                            return Ok(if ok {
                                                ToolResult::success(format!("{notice}\n\n{report}"))
                                            } else {
                                                ToolResult::error(format!("{notice}\n\n{report}"))
                                            });
                                        }
                                        Err(e) => {
                                            tracing::warn!(
                                                "plan start #{order}: isolated spawn failed ({e}); falling back inline"
                                            );
                                            isolation_note = Some(format!(
                                                "⚠️ A subagent was supposed to complete this task, but its spawn failed: {e}. No subagent is running — the task stays in-progress; do the work inline."
                                            ));
                                        }
                                    }
                                }
                                TaskExecutionPath::Inline { reason } => {
                                    if isolated.is_some() {
                                        isolation_note = Some(format!(
                                            "⚠️ No subagent could be spawned for this task ({reason}). No subagent is running — executing inline."
                                        ));
                                    }
                                    tracing::debug!(
                                        "plan start #{order}: inline execution ({reason})"
                                    );
                                }
                            }
                        }

                        let done = current_plan
                            .tasks
                            .iter()
                            .filter(|t| matches!(t.status, TaskStatus::Completed))
                            .count();
                        let total = current_plan.tasks.len();
                        let task = current_plan.get_task_by_order(order).unwrap();
                        let details = render_task_details(current_plan, task);

                        let epistemic_note = epistemic_task_flags(current_plan.id, order);

                        let result = if already_done {
                            format!(
                                "Task #{order}: {} — already {status:?}.\n\n{details}{epistemic_note}\n\n\
                                 Progress: {done}/{total} done.",
                                task.title
                            )
                        } else {
                            let lock_text = match &lock_note {
                                Some(note) => format!("\n\n{note}"),
                                None => String::new(),
                            };
                            let confirm_text = match &confirm_note {
                                Some(note) => format!("\n\n{note}"),
                                None => String::new(),
                            };
                            format!(
                                "▶️ Task #{order}: {}\n\n{details}{epistemic_note}{lock_text}{confirm_text}\n\n\
                                 Progress: {done}/{total} done. Do the work, then call 'complete' \
                                 with task_order={order}.",
                                task.title
                            )
                        };
                        match isolation_note {
                            Some(note) => format!("{result}\n\n{note}"),
                            None => format!("{result}\n\n{}", inline_executor_suffix()),
                        }
                    }
                }
            }

            PlanOperation::Complete {
                task_order,
                action,
                output,
            } => {
                if let Some(reason) = checklist_blocked_reason(state) {
                    return Ok(ToolResult::error(reason));
                }
                let current_plan = plan
                    .as_mut()
                    .ok_or_else(|| ToolError::InvalidInput("No active plan.".to_string()))?;
                if current_plan.get_task_by_order(task_order).is_none() {
                    return Ok(ToolResult::error(format!(
                        "Task #{task_order} does not exist."
                    )));
                }

                let out = if output.trim().is_empty() {
                    None
                } else {
                    Some(output.clone())
                };

                let mut criteria_downgraded = false;
                let mut downgrade_reason: Option<String> = None;
                let mut spec_passed: Option<String> = None;
                if action.to_lowercase() == "success" {
                    let (task_type_str, has_criteria) = current_plan
                        .get_task_by_order(task_order)
                        .map(|t| (t.task_type.to_string(), !t.acceptance_criteria.is_empty()))
                        .unwrap_or_default();
                    match verify_task_completion(&task_type_str, task_order, &context.working_dir())
                    {
                        Err(verify_msg) => {
                            return Ok(ToolResult::error(format!(
                                "🔒 Ralph Loop verification REJECTED task #{task_order}.\n\n{verify_msg}"
                            )));
                        }
                        Ok(outcome) => {
                            let spec = run_locked_spec_check(
                                current_plan,
                                task_order,
                                &context.working_dir(),
                            );
                            if spec.rejected {
                                return Ok(ToolResult::error(format!(
                                    "🔒 Ralph Loop spec check REJECTED task #{task_order}.\n\n{}",
                                    spec.note.as_deref().unwrap_or("the locked check failed")
                                )));
                            }
                            let outcome = if spec.passed {
                                VerificationOutcome::Verified
                            } else {
                                outcome
                            };
                            if let Some(note) = &spec.note {
                                criteria_downgraded = true;
                                downgrade_reason = Some(note.clone());
                            }
                            if spec.passed {
                                spec_passed = Some(describe_commands(&spec.commands));
                            }
                            let policy = ralph_loop_config(&context.working_dir())
                                .map(|c| c.verification.criteria_policy)
                                .unwrap_or_default();
                            let policy = audit_criteria_policy_flip(&context.working_dir(), policy);
                            match criteria_verdict(policy, outcome) {
                                CriteriaVerdict::Reject => {
                                    let reason = if has_criteria {
                                        "it declares acceptance criteria but no verification \
                                         commands are configured for this task type"
                                            .to_string()
                                    } else {
                                        "it declares no acceptance criteria and no verification \
                                         commands are configured for this task type"
                                            .to_string()
                                    };
                                    return Ok(ToolResult::error(format!(
                                        "🔒 Ralph Loop REJECTED task #{task_order} (type={task_type_str}): \
                                         {reason}. Under `criteria_policy = \"strict\"` a success claim \
                                         without proof is refused. Configure commands under [verification] \
                                         in ralph_loop.toml for the task type (or set \
                                         criteria_policy = \"downgrade\"), then complete again."
                                    )));
                                }
                                CriteriaVerdict::Downgrade => {
                                    criteria_downgraded = true;
                                    tracing::info!(
                                        "Ralph loop: task #{task_order} completion downgraded to Uncertain \
                                         (type '{task_type_str}' ran no verification commands; criteria \
                                         declared: {has_criteria})"
                                    );
                                }
                                CriteriaVerdict::Accept => {}
                            }
                        }
                    }

                    let gate_active = ralph_loop_config(&context.working_dir())
                        .is_some_and(|c| c.verification.enabled);
                    let receipt_dir = receipt_binding_dir(
                        current_plan.working_directory.as_deref(),
                        &context.working_dir(),
                    );
                    if gate_active
                        && let Err(receipt_msg) = verify_sha_receipts(&output, &receipt_dir)
                    {
                        return Ok(ToolResult::error(format!(
                            "🔒 Ralph Loop receipt binding REJECTED task #{task_order}.\n\n{receipt_msg}"
                        )));
                    }
                }

                let (verb, emoji) = {
                    let task = current_plan.get_task_by_order_mut(task_order).unwrap();
                    match action.to_lowercase().as_str() {
                        "skip" => {
                            task.skip(out.clone());
                            ("skipped", "⏭️")
                        }
                        "fail" => {
                            task.fail(out.clone().unwrap_or_else(|| "Task failed.".to_string()));
                            ("failed", "❌")
                        }
                        "success" => {
                            task.complete(out.clone());
                            ("completed", "✅")
                        }
                        other => {
                            return Ok(ToolResult::error(format!(
                                "Unknown action '{other}'. Use 'success', 'fail', or 'skip'."
                            )));
                        }
                    }
                };

                let resolved = current_plan.get_task_by_order(task_order).unwrap();
                if verb != "failed" && !resolved.acceptance_criteria.is_empty() {
                    clear_task_goal(context, plan_sid).await;
                }

                let title = current_plan
                    .get_task_by_order(task_order)
                    .unwrap()
                    .title
                    .clone();
                let confidence_override =
                    criteria_downgraded.then_some(super::epistemic::Confidence::Uncertain);
                log_task_outcome_belief(
                    current_plan.id,
                    task_order,
                    &title,
                    verb,
                    &out,
                    confidence_override,
                );
                let mut msg = format!("{emoji} Task #{task_order} ({title}) {verb}.");
                if criteria_downgraded {
                    let reason = downgrade_reason.as_deref().unwrap_or(
                        "this task declares acceptance criteria but no verification commands ran \
                         for its type. Configure [verification] commands in ralph_loop.toml to \
                         earn a Verified belief.",
                    );
                    msg.push_str(&format!(
                        "\n⚠️ Criteria-aware gate: completion logged as UNCERTAIN, not Verified: \
                         {reason}"
                    ));
                }
                if let Some(commands) = &spec_passed {
                    msg.push_str(&format!("\n✅ Locked spec check passed: {commands}"));
                }
                if let Some(o) = &out {
                    msg.push_str(&format!("\nOutput: {o}"));
                }

                let auto_start = crate::config::Config::load()
                    .map(|c| c.agent.plan_auto_start)
                    .unwrap_or(false);
                let next_order = current_plan.next_executable_task().map(|t| t.order);
                let all_done = current_plan
                    .tasks
                    .iter()
                    .all(|t| matches!(t.status, TaskStatus::Completed | TaskStatus::Skipped));
                if all_done {
                    msg.push_str(&format!(
                        "\n\n\u{2705} Plan complete. All {} tasks done. The checklist stays \
                         visible until this turn settles, then the plan archives.",
                        current_plan.tasks.len()
                    ));
                } else if let Some(no) = next_order {
                    if auto_start {
                        current_plan.get_task_by_order_mut(no).unwrap().start();
                        current_plan.status = PlanStatus::Active;
                        let next = current_plan.get_task_by_order(no).unwrap();
                        let details = render_task_details(current_plan, next);
                        msg.push_str(&format!(
                            "\n\n\u{25b6}\u{fe0f} Started Task #{no}: {}\n{details}",
                            next.title
                        ));
                    } else {
                        msg.push_str(&format!(
                            "\n\nNext eligible: Task #{no}: call 'start' with task_order={no} to begin it."
                        ));
                    }
                } else {
                    msg.push_str(
                        "\n\nNo unblocked task is ready next: remaining tasks are blocked or \
                         failed. Use 'start' with a task_order to retry a failed task.",
                    );
                }
                msg
            }

            PlanOperation::Approve => {
                if !crate::utils::plan_files::is_plan_autonomy(plan_sid).await {
                    return Ok(ToolResult::error(
                        "Self-approval is off for this session. The user approves the plan via \
                         the Approve button or /execute. If the user told you to proceed \
                         autonomously ('go for it', 'no hand-holding'), call operation \
                         'grant_autonomy' first, then 'approve'."
                            .to_string(),
                    ));
                }
                return match crate::utils::plan_mode::try_approve(
                    plan_sid,
                    ApprovalSource::User,
                )
                .await
                {
                    crate::utils::plan_mode::ApproveOutcome::Refused(msg) => {
                        Ok(ToolResult::error(msg))
                    }
                    crate::utils::plan_mode::ApproveOutcome::SeedTurn { prompt } => {
                        Ok(ToolResult::success(format!(
                            "✅ Plan self-approved (autonomy).\n\n{prompt}"
                        )))
                    }
                };
            }
            PlanOperation::GrantAutonomy => {
                crate::utils::plan_files::set_plan_autonomy(plan_sid, true)
                    .await
                    .map_err(|e| {
                        ToolError::InvalidInput(format!("Failed to grant autonomy: {e}"))
                    })?;
                return Ok(ToolResult::success(
                    "🔓 Autonomy granted for this session: I can self-approve plans with \
                     'approve' instead of waiting for the user's Approve button. Tell the user \
                     it is on and that they can revoke it any time (/plan-auto off, or ask me \
                     to stop)."
                        .to_string(),
                ));
            }
            PlanOperation::RevokeAutonomy => {
                crate::utils::plan_files::set_plan_autonomy(plan_sid, false)
                    .await
                    .map_err(|e| {
                        ToolError::InvalidInput(format!("Failed to revoke autonomy: {e}"))
                    })?;
                return Ok(ToolResult::success(
                    "🔒 Autonomy revoked: plans now require the user's Approve again.".to_string(),
                ));
            }
            PlanOperation::Discard => {
                if matches!(state, crate::utils::plan_files::PlanModeState::NoPlan) {
                    return Ok(ToolResult::error("No live plan to discard.".to_string()));
                }
                if !crate::utils::plan_files::is_plan_autonomy(plan_sid).await {
                    return Ok(ToolResult::error(
                        "Discarding a plan is a user action: ask the user to run /discard \
                         or tap the plan card's Discard button. If the user asked you in \
                         their own words to scrap the plan, relay that request instead of \
                         discarding it yourself."
                            .to_string(),
                    ));
                }
                let reply = if let Some(ref svc) = context.service_context {
                    crate::utils::plan_mode::discard(plan_sid, svc).await
                } else {
                    crate::utils::plan_files::discard_plan(plan_sid).await;
                    "🗑️ Plan discarded — back to no plan.".to_string()
                };
                return Ok(ToolResult::success(reply));
            }
            PlanOperation::ShowPlan { full } => {
                let show_full = full.unwrap_or(false);
                return Ok(ToolResult::success(
                    crate::utils::plan_mode::show_plan_opt(plan_sid, show_full).await,
                ));
            }
        };

        if let Some(ref current_plan) = plan {
            crate::utils::plan_files::save_plan(current_plan)
                .await
                .map_err(|e| ToolError::InvalidInput(format!("Failed to save plan: {e}")))?;
            tracing::info!(
                "💾 Plan saved to file: {} (status: {:?})",
                plan_file.display(),
                current_plan.status
            );

        }

        Ok(ToolResult::success(result))
    }
}

pub(crate) const MAX_EPISTEMIC_FLAGS: usize = 5;

fn epistemic_task_flags(plan_id: uuid::Uuid, task_order: usize) -> String {
    let beliefs = super::epistemic::list_by_prefix(&plan_belief_prefix(plan_id));
    render_epistemic_flags(&beliefs, plan_id, task_order)
}

pub(crate) fn render_epistemic_flags(
    beliefs: &[super::epistemic::Belief],
    plan_id: uuid::Uuid,
    task_order: usize,
) -> String {
    let this_task = format!("{}{}:", plan_belief_prefix(plan_id), task_order);
    let mut actionable: Vec<&super::epistemic::Belief> = beliefs
        .iter()
        .filter(|b| {
            matches!(
                b.confidence,
                super::epistemic::Confidence::Contradicted
                    | super::epistemic::Confidence::Uncertain
            )
        })
        .collect();
    if actionable.is_empty() {
        return String::new();
    }
    actionable.sort_by_key(|b| !b.key.starts_with(&this_task));

    let total = actionable.len();
    let lines: Vec<String> = actionable
        .iter()
        .take(MAX_EPISTEMIC_FLAGS)
        .map(|b| format!("  ⚠ [{}] {}: {}", b.confidence.label(), b.key, b.value))
        .collect();
    let mut block = format!("\n\nEpistemic flags ({total}):\n") + &lines.join("\n");
    if total > lines.len() {
        block.push_str(&format!(
            "\n  … {} more suppressed (showing the {} most relevant)",
            total - lines.len(),
            lines.len()
        ));
    }
    block
}

pub(crate) fn subagent_outcome_notice(completed: bool) -> String {
    if completed {
        "🤖 A subagent completed this task: a dedicated subagent \
         session was spawned, finished the work, and its result was \
         verified against the plan on disk."
            .to_string()
    } else {
        "🤖 A subagent was spawned for this task but did NOT complete \
         it — verdict below."
            .to_string()
    }
}

pub(crate) fn inline_executor_suffix() -> String {
    "🤖 executor=self: no subagent was spawned — you do this task \
     in your own session."
        .to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TaskExecutionPath {
    Isolated,
    Inline { reason: &'static str },
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_task_execution(
    explicit_request: Option<bool>,
    config_enabled: bool,
    fresh_context: bool,
    state_on_disk: bool,
    override_set: bool,
    has_service_context: bool,
    has_spawn_machinery: bool,
    task_already_in_progress: bool,
) -> TaskExecutionPath {
    use TaskExecutionPath::*;
    if override_set {
        return Inline {
            reason: "already inside a plan worker session",
        };
    }
    if !explicit_request.unwrap_or(config_enabled && fresh_context) {
        return Inline {
            reason: "isolated execution not requested",
        };
    }
    if !has_service_context {
        return Inline {
            reason: "no session machinery (service context)",
        };
    }
    if !has_spawn_machinery {
        return Inline {
            reason: "no spawn machinery wired (manager/registry)",
        };
    }
    if !state_on_disk {
        return Inline {
            reason: "state_on_disk disabled — plan state cannot be threaded",
        };
    }
    if task_already_in_progress && explicit_request != Some(true) {
        return Inline {
            reason: "task already in progress — retry resumes inline",
        };
    }
    Isolated
}

pub(crate) fn validate_task_scope(scope: &TaskScope, working_dir: &Path) -> Result<()> {
    use std::collections::HashSet;
    let _ = working_dir;

    let do_write: HashSet<&str> = scope.do_write.iter().map(String::as_str).collect();
    let do_not_write: HashSet<&str> = scope.do_not_write.iter().map(String::as_str).collect();

    let overlap: Vec<&&str> = do_write.intersection(&do_not_write).collect();
    if !overlap.is_empty() {
        return Err(ToolError::InvalidInput(format!(
            "TaskScope overlap (paths in both do_write and do_not_write): {:?}",
            overlap
        )));
    }

    for path in do_write.iter().chain(do_not_write.iter()) {
        let p = std::path::Path::new(path);
        if p.is_absolute() {
            return Err(ToolError::InvalidInput(format!(
                "TaskScope path must be relative to working_dir ({} is absolute)",
                path
            )));
        }
        if path.split(['/', '\\']).any(|seg| seg == "..") {
            return Err(ToolError::InvalidInput(format!(
                "TaskScope path must not contain '..' ({} escapes working_dir)",
                path
            )));
        }
    }

    for tool in scope.do_call.iter().flatten() {
        if ALWAYS_EXCLUDED.contains(&tool.as_str()) {
            return Err(ToolError::InvalidInput(format!(
                "TaskScope.do_call cannot contain ALWAYS_EXCLUDED tool '{}' \
                 (harness always strips it; listing it here is a contradiction)",
                tool
            )));
        }
    }

    Ok(())
}

pub(crate) fn build_worker_brief(
    order: usize,
    task: &PlanTask,
    working_dir: &Path,
    epistemic_note: &str,
) -> String {
    let mut brief = format!(
        "You are a plan-task worker running in a fresh session. You have NO plan tool \
         access: you do not touch any checklist. Your parent session reads your final \
         message and records the verdict for you.\n\n\
         ▶️ Task #{}: {}\n",
        order, task.title
    );
    if !task.description.trim().is_empty() {
        brief.push_str(&format!("\nDescription: {}\n", task.description));
    }
    if !task.acceptance_criteria.is_empty() {
        brief.push_str("\nAcceptance criteria:\n");
        for c in &task.acceptance_criteria {
            brief.push_str(&format!("- {c}\n"));
        }
    }
    brief.push_str(&format!("\nWorking directory: {}\n", working_dir.display()));

    if let Some(scope) = &task.scope {
        match validate_task_scope(scope, working_dir) {
            Ok(()) => {
                brief.push_str("\nScope contract (HARD — paths are relative to working_dir):\n");
                if !scope.do_write.is_empty() {
                    brief.push_str("  ✅ MAY write:\n");
                    for p in &scope.do_write {
                        brief.push_str(&format!("    - {p}\n"));
                    }
                }
                if !scope.do_not_write.is_empty() {
                    brief.push_str("  🚫 MUST NOT write:\n");
                    for p in &scope.do_not_write {
                        brief.push_str(&format!("    - {p}\n"));
                    }
                }
                if let Some(do_call) = &scope.do_call
                    && !do_call.is_empty()
                {
                    brief.push_str("  ✅ MAY call tools:\n");
                    for t in do_call {
                        brief.push_str(&format!("    - {t}\n"));
                    }
                }
                if let Some(do_not_call) = &scope.do_not_call
                    && !do_not_call.is_empty()
                {
                    brief.push_str("  🚫 MUST NOT call tools:\n");
                    for t in do_not_call {
                        brief.push_str(&format!("    - {t}\n"));
                    }
                }
                brief.push_str(
                    "\nThe harness does NOT enforce this contract post-hoc in v1; \
                     treat it as a hard rule. Writes outside the MAY list will be \
                     reviewed by the parent and may cause this task to fail.\n",
                );
            }
            Err(e) => {
                brief.push_str(&format!(
                    "\n⚠️ TaskScope validation FAILED: {e}\n\
                     Falling back to free-text 'Work ONLY this task' rule.\n"
                ));
            }
        }
    }

    if !epistemic_note.trim().is_empty() {
        brief.push_str(&format!("\n{epistemic_note}\n"));
    }
    let work_rule = if crate::config::Config::load()
        .map(|c| !c.agent.plan_worker_allow_write)
        .unwrap_or(true)
    {
        "1. READ-ONLY WORKER: investigate, run checks, verify with real commands - do NOT edit files, stage, or commit. Discovered defects go in your FINAL MESSAGE; the parent routes fixes.\n"
    } else {
        "1. Do the work with real tool calls. Verify with real commands before claiming anything.\n"
    };
    brief.push_str(&format!(
        "\nRules:\n\
         {work_rule}\
         2. You have NO plan tool access. When done, report the outcome in your FINAL MESSAGE: \
         success or failure plus an honest summary. Never claim success you did not verify; \
         your parent session records the verdict on the checklist.\n\
         3. Work ONLY this task. Do not start other tasks; do not touch plans at all.\n",
    ));
    brief
}

pub(crate) fn report_after_worker(
    order: usize,
    reloaded: Option<&PlanDocument>,
    worker_output: &str,
) -> (bool, String) {
    let Some(plan) = reloaded else {
        return (
            false,
            format!(
                "❌ Plan file vanished after the worker run for task #{order}. Nothing verified."
            ),
        );
    };
    let Some(task) = plan.get_task_by_order(order) else {
        return (
            false,
            format!(
                "❌ Task #{order} missing from the plan after the worker run. Nothing verified."
            ),
        );
    };
    let done = plan
        .tasks
        .iter()
        .filter(|t| matches!(t.status, TaskStatus::Completed))
        .count();
    let progress = format!("Progress: {done}/{} done.", plan.tasks.len());
    let record_hint = format!(
        "Record the verdict yourself: `complete` with task_order={order} and \
         action=success|fail (skip only if genuinely obsolete), passing this \
         summary as the output."
    );
    match &task.status {
        TaskStatus::InProgress | TaskStatus::Pending => (
            true,
            format!(
                "🤖 Task #{} ({}) — isolated subagent finished; the row is intentionally left \
                 InProgress because workers hold no plan pen (#1195).\n{progress}\n\
                 {record_hint}\n\nWorker summary:\n{worker_output}",
                order, task.title
            ),
        ),
        other => (
            true,
            format!(
                "🤖 Task #{} ({}) — isolated subagent finished; the row already records {other:?}.\n\
                 {progress}\n\nWorker summary:\n{worker_output}",
                order, task.title
            ),
        ),
    }
}

async fn spawn_plan_worker(
    context: &ToolExecutionContext,
    plan_sid: uuid::Uuid,
    order: usize,
    brief: String,
) -> std::result::Result<String, ToolError> {
    let manager = context
        .subagent_manager
        .clone()
        .ok_or_else(|| ToolError::Execution("no sub-agent manager wired".to_string()))?;
    let registry = context
        .parent_tool_registry
        .clone()
        .ok_or_else(|| ToolError::Execution("no parent tool registry wired".to_string()))?;
    let spawn_tool = crate::tools::subagent::SpawnAgentTool::new(manager, registry);
    let cfg = crate::config::Config::load().ok();
    let worker_nesting = cfg
        .as_ref()
        .map(|c| c.agent.plan_worker_allow_nested)
        .unwrap_or(false);
    let worker_read_only = !cfg
        .as_ref()
        .map(|c| c.agent.plan_worker_allow_write)
        .unwrap_or(false);
    let input = serde_json::json!({
        "prompt": brief,
        "label": format!("plan-task-{order}"),
        "agent_type": "general",
        "plan_session": plan_sid.to_string(),
        "allow_nested": worker_nesting,
        "read_only": worker_read_only,
    });
    let res = spawn_tool.execute(input, context).await?;
    if !res.success {
        let msg = res
            .error
            .clone()
            .filter(|e| !e.trim().is_empty())
            .unwrap_or(res.output);
        return Err(ToolError::Execution(format!("spawn failed: {msg}")));
    }
    Ok(res.output)
}
