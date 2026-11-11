//! Evidence-based task acceptance, ported from Alpha's mission acceptance contract.
//!
//! Natural-language criteria are never interpreted as successful by default. A task
//! passes only when every unique criterion has exactly one bounded, provenance-bearing
//! measurement and every measurement is positive.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use phoenix_core::{ContentPart, PhoenixError, Result};
use phoenix_storage_surrealdb::{MessageRow, TaskClaim};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::{TaskExecutionOutcome, TaskVerifier, VerifiedTaskResult};

pub const MAX_EVIDENCE_FILE_BYTES: u64 = 1 << 20;
pub const MAX_CRITERION_BYTES: usize = 16 * 1024;
pub const MAX_SOURCE_CHARS: usize = 200;
pub const MAX_SCOPE_CHARS: usize = 200;
pub const MAX_DETAIL_CHARS: usize = 500;
const MAX_FUTURE_SKEW_SECS: i64 = 300;
const MAX_RECIPE_OUTPUT_CAPTURE_BYTES: usize = 16 * 1024;

/// A trusted host adapter that gathers evidence from real, scoped sources.
/// It must not use the model's narrative as a measurement.
#[async_trait]
pub trait TaskEvidenceCollector: Send + Sync + 'static {
    async fn collect(
        &self,
        claim: &TaskClaim,
        agent_output: &MessageRow,
        cancellation: CancellationToken,
    ) -> Result<Vec<EvidenceRecord>>;
}

/// Safe default when the host has not configured trusted evidence sources.
/// Every executed task remains `verifying`; model prose cannot certify itself.
pub struct NoEvidenceCollector;

#[async_trait]
impl TaskEvidenceCollector for NoEvidenceCollector {
    async fn collect(
        &self,
        _claim: &TaskClaim,
        _agent_output: &MessageRow,
        cancellation: CancellationToken,
    ) -> Result<Vec<EvidenceRecord>> {
        if cancellation.is_cancelled() {
            return Err(PhoenixError::Cancelled);
        }
        Ok(Vec::new())
    }
}

/// Runs only operator-configured recipes whose criterion exactly matches one of the task's
/// persisted acceptance criteria. Model output never supplies a command or its arguments.
pub struct CommandRecipeCollector {
    root: PathBuf,
    recipes: Vec<CommandRecipe>,
}

impl CommandRecipeCollector {
    pub fn new(root: impl AsRef<Path>, recipes: Vec<CommandRecipe>) -> Result<Self> {
        if recipes.len() > 64 {
            return Err(PhoenixError::Config(
                "at most 64 task verification recipes may be configured".into(),
            ));
        }
        for recipe in &recipes {
            recipe
                .validate()
                .map_err(|error| PhoenixError::Config(error.to_string()))?;
        }
        let root = fs::canonicalize(root.as_ref()).map_err(|error| {
            PhoenixError::Config(format!(
                "cannot resolve verification workspace root: {error}"
            ))
        })?;
        if !root.is_dir() {
            return Err(PhoenixError::Config(
                "verification workspace root must be a directory".into(),
            ));
        }
        Ok(Self { root, recipes })
    }
}

#[async_trait]
impl TaskEvidenceCollector for CommandRecipeCollector {
    async fn collect(
        &self,
        claim: &TaskClaim,
        _agent_output: &MessageRow,
        cancellation: CancellationToken,
    ) -> Result<Vec<EvidenceRecord>> {
        if cancellation.is_cancelled() {
            return Err(PhoenixError::Cancelled);
        }
        let criteria =
            parse_criteria(claim.task.acceptance.as_deref()).map_err(PhoenixError::Invalid)?;
        let required = criteria
            .iter()
            .map(|criterion| criterion.trim())
            .collect::<BTreeSet<_>>();
        let mut evidence = Vec::new();
        for recipe in self
            .recipes
            .iter()
            .filter(|recipe| required.contains(recipe.criterion.trim()))
        {
            if cancellation.is_cancelled() {
                return Err(PhoenixError::Cancelled);
            }
            evidence.push(
                run_command_recipe(&self.root, recipe, cancellation.clone())
                    .await
                    .map_err(PhoenixError::Storage)?,
            );
        }
        Ok(evidence)
    }
}

/// Alpha-style fail-closed verifier around application-owned evidence collectors.
pub struct AcceptanceTaskVerifier {
    collector: std::sync::Arc<dyn TaskEvidenceCollector>,
    evaluator_id: String,
}

impl AcceptanceTaskVerifier {
    pub fn new(
        collector: std::sync::Arc<dyn TaskEvidenceCollector>,
        evaluator_id: impl Into<String>,
    ) -> Result<Self> {
        let evaluator_id = evaluator_id.into();
        if evaluator_id.trim().is_empty() || evaluator_id.len() > MAX_SOURCE_CHARS {
            return Err(PhoenixError::Config(
                "acceptance evaluator ID must contain 1 to 200 bytes".into(),
            ));
        }
        Ok(Self {
            collector,
            evaluator_id,
        })
    }
}

#[async_trait]
impl TaskVerifier for AcceptanceTaskVerifier {
    async fn verify(
        &self,
        claim: &TaskClaim,
        agent_output: &MessageRow,
        cancellation: CancellationToken,
    ) -> Result<TaskExecutionOutcome> {
        let output = message_text(agent_output);
        let criteria = match parse_criteria(claim.task.acceptance.as_deref()) {
            Ok(criteria) => criteria,
            Err(reason) => {
                return Ok(TaskExecutionOutcome::AwaitingVerification {
                    result: output_or_pending_text(&output),
                    report: serde_json::json!({
                        "criteria": [],
                        "evaluator": &self.evaluator_id,
                        "passed": false,
                        "refusal_reason": reason,
                    }),
                });
            }
        };
        let records = self
            .collector
            .collect(claim, agent_output, cancellation)
            .await?;
        let mut report = evaluate_trusted_acceptance(&criteria, &records, &self.evaluator_id);
        if !report.passed() || output.trim().is_empty() {
            if output.trim().is_empty() && report.passed() {
                report
                    .notes
                    .push("agent produced no textual result to persist".into());
            }
            let report_value = report.to_value();
            let refusal_reason = report.refusal_reason();
            return Ok(TaskExecutionOutcome::AwaitingVerification {
                result: output_or_pending_text(&output),
                report: if refusal_reason.is_none() {
                    serde_json::json!({
                        "acceptance_report": report_value,
                        "passed": false,
                        "refusal_reason": "agent produced no textual result to persist"
                    })
                } else {
                    report_value
                },
            });
        }
        Ok(TaskExecutionOutcome::Verified(VerifiedTaskResult {
            result: output,
            evidence: report.to_value(),
        }))
    }
}

fn message_text(message: &MessageRow) -> String {
    let Ok(parts) = serde_json::from_str::<Vec<ContentPart>>(&message.parts) else {
        return String::new();
    };
    parts
        .iter()
        .filter_map(ContentPart::as_text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn output_or_pending_text(output: &str) -> String {
    if output.trim().is_empty() {
        "Task output is awaiting acceptance evidence.".into()
    } else {
        output.to_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriterionVerdict {
    Unverified,
    Met,
    NotMet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    TestExitReport,
    ArtifactDigest,
    OwnerApproval,
    ObservedFact,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRecord {
    pub criterion: String,
    pub kind: EvidenceKind,
    pub measured: bool,
    pub source: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub detail: String,
    /// Unix time in seconds, recorded by the collector.
    pub recorded_at: i64,
}

impl EvidenceRecord {
    pub fn validate(&self) -> Result<(), String> {
        if self.criterion.trim().is_empty() || self.criterion.len() > MAX_CRITERION_BYTES {
            return Err("evidence criterion is empty or exceeds the configured bound".into());
        }
        if self.source.trim().is_empty() || self.source.len() > MAX_SOURCE_CHARS {
            return Err("evidence source is empty or exceeds 200 characters".into());
        }
        if self.scope.len() > MAX_SCOPE_CHARS || self.detail.len() > MAX_DETAIL_CHARS {
            return Err("evidence scope or detail exceeds its configured bound".into());
        }
        let now = unix_now();
        if self.recorded_at > now.saturating_add(MAX_FUTURE_SKEW_SECS) || self.recorded_at <= 0 {
            return Err("evidence timestamp is invalid or too far in the future".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionResult {
    pub criterion: String,
    pub verdict: CriterionVerdict,
    #[serde(default)]
    pub evidence: String,
    pub evaluated_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceReport {
    pub criteria: Vec<CriterionResult>,
    pub evaluator: String,
    pub generated_at: i64,
    pub notes: Vec<String>,
}

impl AcceptanceReport {
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "criteria": self.criteria,
            "evaluator": self.evaluator,
            "generated_at": self.generated_at,
            "notes": self.notes,
            "all_evaluated": self.all_evaluated(),
            "all_hold": self.all_hold(),
            "passed": self.passed(),
            "unevaluated": self.unevaluated(),
            "not_met": self.not_met(),
            "refusal_reason": self.refusal_reason(),
        })
    }

    pub fn all_evaluated(&self) -> bool {
        !self.criteria.is_empty()
            && self
                .criteria
                .iter()
                .all(|criterion| criterion.verdict != CriterionVerdict::Unverified)
    }

    pub fn all_hold(&self) -> bool {
        !self.criteria.is_empty()
            && self
                .criteria
                .iter()
                .all(|criterion| criterion.verdict == CriterionVerdict::Met)
    }

    pub fn passed(&self) -> bool {
        self.refusal_reason().is_none()
    }

    pub fn unevaluated(&self) -> Vec<&str> {
        self.criteria
            .iter()
            .filter(|criterion| criterion.verdict == CriterionVerdict::Unverified)
            .map(|criterion| criterion.criterion.as_str())
            .collect()
    }

    pub fn not_met(&self) -> Vec<&str> {
        self.criteria
            .iter()
            .filter(|criterion| criterion.verdict == CriterionVerdict::NotMet)
            .map(|criterion| criterion.criterion.as_str())
            .collect()
    }

    pub fn refusal_reason(&self) -> Option<String> {
        if self.evaluator.trim().is_empty() || self.evaluator.len() > MAX_SOURCE_CHARS {
            return Some("acceptance evaluator identity is invalid".into());
        }
        if self.criteria.is_empty() {
            return Some("task has no acceptance criteria to evaluate".into());
        }
        let mut seen = BTreeSet::new();
        let duplicate = self
            .criteria
            .iter()
            .map(|criterion| criterion.criterion.trim())
            .find(|criterion| !seen.insert(*criterion));
        if let Some(criterion) = duplicate {
            return Some(format!(
                "acceptance report covers a criterion more than once: {criterion}"
            ));
        }
        if !self.all_evaluated() {
            return Some(format!(
                "acceptance criteria were not all evaluated: {} of {} unevaluated",
                self.unevaluated().len(),
                self.criteria.len()
            ));
        }
        if !self.all_hold() {
            return Some(format!(
                "one or more acceptance criteria were evaluated and did not hold: {} of {} failed",
                self.not_met().len(),
                self.criteria.len()
            ));
        }
        None
    }
}

/// Parse the legacy single-text acceptance field or a versioned criteria object.
/// Supported object shape: `{"version":1,"criteria":["..."]}`. It does not
/// parse the prose into measurement rules.
pub fn parse_criteria(acceptance: Option<&str>) -> Result<Vec<String>, String> {
    let Some(raw) = acceptance.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return Ok(Vec::new());
    };
    if raw.len() > MAX_CRITERION_BYTES {
        return Err("acceptance criteria exceed 16 KiB".into());
    }
    if raw.starts_with('{') {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct VersionedCriteria {
            version: u8,
            criteria: Vec<String>,
        }
        let parsed: VersionedCriteria = serde_json::from_str(raw)
            .map_err(|error| format!("invalid versioned acceptance criteria: {error}"))?;
        if parsed.version != 1 || parsed.criteria.len() > 64 {
            return Err("acceptance criteria version or criterion count is unsupported".into());
        }
        if parsed
            .criteria
            .iter()
            .any(|criterion| criterion.trim().is_empty() || criterion.len() > 4096)
        {
            return Err("each acceptance criterion must contain 1 to 4096 bytes".into());
        }
        Ok(parsed.criteria)
    } else {
        Ok(vec![raw.to_owned()])
    }
}

/// Assemble trusted collector records into a fail-closed report.
/// No record means `unverified`; duplicate evidence means `unverified`; a failed
/// measurement is `not_met`; unknown evidence for a criterion is disclosed in notes.
pub fn evaluate_trusted_acceptance(
    criteria: &[String],
    records: &[EvidenceRecord],
    evaluator: &str,
) -> AcceptanceReport {
    let mut notes = Vec::new();
    if evaluator.trim().is_empty() || evaluator.len() > MAX_SOURCE_CHARS {
        notes.push("evaluator identity is missing or exceeds its bound".into());
    }
    let mut normalized_criteria = BTreeSet::new();
    let mut grouped: BTreeMap<String, Vec<&EvidenceRecord>> = BTreeMap::new();
    let declared = criteria
        .iter()
        .map(|criterion| criterion.trim().to_owned())
        .collect::<BTreeSet<_>>();

    for criterion in criteria {
        if criterion.trim().is_empty() || criterion.len() > 4096 {
            notes.push("invalid acceptance criterion was retained as unverified".into());
        }
        if !normalized_criteria.insert(criterion.trim().to_owned()) {
            notes.push(format!(
                "duplicate criterion coverage for {:?}; report will be refused",
                criterion.trim()
            ));
        }
    }

    let mut invalid_records = 0usize;
    for record in records {
        if record.validate().is_err() {
            invalid_records += 1;
            continue;
        }
        let key = record.criterion.trim().to_owned();
        if declared.contains(&key) {
            grouped.entry(key).or_default().push(record);
        } else {
            notes.push(format!(
                "evidence for undeclared criterion {key:?} was ignored"
            ));
        }
    }
    if invalid_records > 0 {
        notes.push(format!(
            "{invalid_records} invalid evidence record(s) were ignored"
        ));
    }

    let mut results = Vec::with_capacity(criteria.len());
    for criterion in criteria {
        let key = criterion.trim();
        match grouped.get(key).map(Vec::as_slice).unwrap_or_default() {
            [record] => {
                let provenance = format!(
                    "[{}] {}{}{}",
                    serde_json::to_value(record.kind)
                        .ok()
                        .and_then(|value| value.as_str().map(str::to_owned))
                        .unwrap_or_else(|| "unknown".into()),
                    record.source,
                    if record.scope.is_empty() {
                        ""
                    } else {
                        " scope="
                    },
                    record.scope
                );
                let detail = if record.detail.is_empty() {
                    format!("source: {provenance}")
                } else {
                    format!("{} (source: {provenance})", record.detail)
                };
                results.push(CriterionResult {
                    criterion: criterion.clone(),
                    verdict: if record.measured {
                        CriterionVerdict::Met
                    } else {
                        CriterionVerdict::NotMet
                    },
                    evidence: truncate_chars(&detail, MAX_DETAIL_CHARS),
                    evaluated_at: Some(record.recorded_at),
                });
            }
            [] => results.push(CriterionResult {
                criterion: criterion.clone(),
                verdict: CriterionVerdict::Unverified,
                evidence: String::new(),
                evaluated_at: None,
            }),
            matching => {
                notes.push(format!(
                    "{} evidence records conflict or duplicate coverage for criterion {:?}; it stays unverified",
                    matching.len(),
                    criterion.trim()
                ));
                results.push(CriterionResult {
                    criterion: criterion.clone(),
                    verdict: CriterionVerdict::Unverified,
                    evidence: String::new(),
                    evaluated_at: None,
                });
            }
        }
    }

    AcceptanceReport {
        criteria: results,
        evaluator: evaluator.to_owned(),
        generated_at: unix_now(),
        notes,
    }
}

/// Measure a JSON test receipt rooted inside an approved workspace.
/// The collector reads a report but does not run an arbitrary command.
pub fn collect_test_exit_report(
    root: impl AsRef<Path>,
    relative_path: &str,
    criterion: &str,
    scope: &str,
) -> Result<Option<EvidenceRecord>, String> {
    let Some((path, source)) = resolve_bounded_file(root.as_ref(), relative_path)? else {
        return Ok(None);
    };
    let payload = read_bounded(&path)?;
    let Some(payload) = payload else {
        return Ok(None);
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&payload) else {
        return Ok(None);
    };
    let Some(exit_code) = value.get("exit_code").and_then(serde_json::Value::as_i64) else {
        return Ok(None);
    };
    // JSON booleans are not integer exit codes; as_i64 already excludes them.
    let counts = ["passed", "failed", "skipped", "error"]
        .into_iter()
        .filter_map(|key| {
            value
                .get(key)
                .and_then(serde_json::Value::as_i64)
                .map(|count| format!("{key}={count}"))
        })
        .collect::<Vec<_>>();
    let detail = format!("exit_code={exit_code} {}", counts.join(" "));
    Ok(Some(EvidenceRecord {
        criterion: criterion.to_owned(),
        kind: EvidenceKind::TestExitReport,
        measured: exit_code == 0,
        source,
        scope: scope.to_owned(),
        detail: truncate_chars(&detail, MAX_DETAIL_CHARS),
        recorded_at: unix_now(),
    }))
}

/// Measure a non-empty artifact and include its SHA-256 digest in provenance.
pub fn collect_artifact_digest(
    root: impl AsRef<Path>,
    relative_path: &str,
    criterion: &str,
    scope: &str,
) -> Result<Option<EvidenceRecord>, String> {
    let Some((path, source)) = resolve_bounded_file(root.as_ref(), relative_path)? else {
        return Ok(None);
    };
    let Some(payload) = read_bounded(&path)? else {
        return Ok(None);
    };
    let digest = hex::encode(Sha256::digest(&payload));
    Ok(Some(EvidenceRecord {
        criterion: criterion.to_owned(),
        kind: EvidenceKind::ArtifactDigest,
        measured: !payload.is_empty(),
        source,
        scope: if scope.is_empty() {
            relative_path.to_owned()
        } else {
            scope.to_owned()
        },
        detail: format!("bytes={} sha256={digest}", payload.len()),
        recorded_at: unix_now(),
    }))
}

pub const MAX_RECIPE_TIMEOUT_MS: u64 = 600_000;
pub const MAX_RECIPE_ARGS: usize = 128;
pub const MAX_RECIPE_ARG_BYTES: usize = 8 * 1024;
const RECIPE_ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "PATHEXT",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "TEMP",
    "TMP",
    "HOME",
    "USERPROFILE",
];

fn default_recipe_timeout_ms() -> u64 {
    120_000
}

/// One trusted verification recipe: a command whose exit code is the measurement.
///
/// A recipe is host configuration, never model output, and it is executed directly rather
/// than through a shell. The working directory is resolved inside the workspace, the run is
/// bounded by a timeout, and the captured stderr contributes to the evidence detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRecipe {
    /// The acceptance criterion this command measures.
    pub criterion: String,
    /// The executable. A bare name is resolved through the child's `PATH`.
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// A directory relative to the workspace root; the root itself when omitted.
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "default_recipe_timeout_ms")]
    pub timeout_ms: u64,
    /// The exit code that counts as a passing measurement.
    #[serde(default)]
    pub expected_exit_code: i32,
}

impl CommandRecipe {
    pub fn validate(&self) -> Result<(), String> {
        if self.criterion.trim().is_empty() || self.criterion.len() > MAX_CRITERION_BYTES {
            return Err("recipe criterion is empty or exceeds the configured bound".into());
        }
        if self.program.trim().is_empty() || self.program.len() > 512 {
            return Err("recipe program is empty or too long".into());
        }
        if self.program.contains(['\0', '\r', '\n']) {
            return Err("recipe program contains a control character".into());
        }
        if self.args.len() > MAX_RECIPE_ARGS {
            return Err(format!("recipe has more than {MAX_RECIPE_ARGS} arguments"));
        }
        if self
            .args
            .iter()
            .any(|argument| argument.len() > MAX_RECIPE_ARG_BYTES || argument.contains('\0'))
        {
            return Err("recipe argument is too long or contains a NUL byte".into());
        }
        if self.timeout_ms == 0 || self.timeout_ms > MAX_RECIPE_TIMEOUT_MS {
            return Err(format!(
                "recipe timeout must be between 1 and {MAX_RECIPE_TIMEOUT_MS} ms"
            ));
        }
        Ok(())
    }
}

/// Run one bounded verification recipe and turn its exit code into measured evidence.
///
/// The child runs without a shell, with the same minimal environment allowlist as the shell
/// tools. A timeout or an operator cancellation kills it and yields an error rather than a
/// fabricated measurement.
pub async fn run_command_recipe(
    root: impl AsRef<Path>,
    recipe: &CommandRecipe,
    cancellation: CancellationToken,
) -> Result<EvidenceRecord, String> {
    recipe.validate()?;
    let root = fs::canonicalize(root.as_ref())
        .map_err(|error| format!("cannot resolve the workspace root: {error}"))?;
    let (cwd, scope) = match recipe.cwd.as_deref().map(str::trim) {
        Some("") | None => (root.clone(), ".".to_string()),
        Some(relative) => {
            let candidate = root.join(relative);
            let candidate = fs::canonicalize(&candidate)
                .map_err(|error| format!("cannot resolve the recipe directory: {error}"))?;
            if !candidate.starts_with(&root) {
                return Err("the recipe directory must stay inside the workspace root".into());
            }
            if !candidate.is_dir() {
                return Err("the recipe directory is not a directory".into());
            }
            (candidate, relative.to_string())
        }
    };

    let mut command = tokio::process::Command::new(&recipe.program);
    command
        .args(&recipe.args)
        .current_dir(&cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .env_clear();
    for key in RECIPE_ENV_ALLOWLIST {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot start recipe `{}`: {error}", recipe.program))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "verification recipe stdout was not captured".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "verification recipe stderr was not captured".to_string())?;
    let stdout_capture = tokio::spawn(capture_bounded_tail(stdout));
    let stderr_capture = tokio::spawn(capture_bounded_tail(stderr));
    let timeout = std::time::Duration::from_millis(recipe.timeout_ms);
    let started_at = tokio::time::Instant::now();
    let status = tokio::select! {
        _ = cancellation.cancelled() => {
            return Err("the verification recipe was cancelled".into());
        }
        result = tokio::time::timeout(timeout, child.wait()) => {
            match result {
                Err(_) => {
                    return Err(format!(
                        "recipe `{}` timed out after {} ms",
                        recipe.program, recipe.timeout_ms
                    ));
                }
                Ok(Err(error)) => {
                    return Err(format!(
                        "cannot wait for recipe `{}`: {error}",
                        recipe.program
                    ));
                }
                Ok(Ok(status)) => status,
            }
        }
    };
    let remaining = timeout.saturating_sub(started_at.elapsed());
    let captures = tokio::select! {
        _ = cancellation.cancelled() => {
            return Err("the verification recipe was cancelled".into());
        }
        result = tokio::time::timeout(remaining, async {
            tokio::join!(stdout_capture, stderr_capture)
        }) => match result {
            Err(_) => return Err(format!("recipe `{}` output streams did not close before timeout", recipe.program)),
            Ok(captures) => captures,
        }
    };
    let (stdout, stdout_bytes) = captures
        .0
        .map_err(|error| format!("cannot collect recipe stdout: {error}"))?
        .map_err(|error| format!("cannot read recipe stdout: {error}"))?;
    let (stderr, stderr_bytes) = captures
        .1
        .map_err(|error| format!("cannot collect recipe stderr: {error}"))?
        .map_err(|error| format!("cannot read recipe stderr: {error}"))?;
    let exit_code = status.code().unwrap_or(-1);
    let measured = exit_code == recipe.expected_exit_code;
    let stdout_tail = tail_text(&stdout, 140);
    let stderr_tail = tail_text(&stderr, 220);
    let mut detail = format!(
        "exit_code={exit_code} expected={} stdout_bytes={stdout_bytes} stderr_bytes={stderr_bytes}",
        recipe.expected_exit_code,
    );
    if !stdout_tail.is_empty() {
        detail.push_str(" stdout_tail=");
        detail.push_str(&stdout_tail);
    }
    if !stderr_tail.is_empty() {
        detail.push_str(" stderr=");
        detail.push_str(&stderr_tail);
    }
    Ok(EvidenceRecord {
        criterion: recipe.criterion.clone(),
        kind: EvidenceKind::TestExitReport,
        measured,
        source: truncate_chars(&format!("recipe:{}", recipe.program), MAX_SOURCE_CHARS),
        scope: truncate_chars(&scope, MAX_SCOPE_CHARS),
        detail: truncate_chars(&detail, MAX_DETAIL_CHARS),
        recorded_at: unix_now(),
    })
}

async fn capture_bounded_tail(
    mut reader: impl tokio::io::AsyncRead + Unpin,
) -> std::io::Result<(Vec<u8>, usize)> {
    use tokio::io::AsyncReadExt;
    let mut tail = Vec::with_capacity(MAX_RECIPE_OUTPUT_CAPTURE_BYTES);
    let mut buffer = [0_u8; 4096];
    let mut total = 0usize;
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read);
        let overflow = tail
            .len()
            .saturating_add(read)
            .saturating_sub(MAX_RECIPE_OUTPUT_CAPTURE_BYTES);
        if overflow > 0 {
            tail.drain(..overflow);
        }
        tail.extend_from_slice(&buffer[..read]);
    }
    Ok((tail, total))
}

fn tail_text(bytes: &[u8], max_chars: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim();
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else {
        text.chars().skip(count - max_chars).collect()
    }
}

fn resolve_bounded_file(
    root: &Path,
    relative_path: &str,
) -> Result<Option<(PathBuf, String)>, String> {
    if relative_path.trim().is_empty() || relative_path.len() > 1024 {
        return Err("evidence path is empty or exceeds 1024 bytes".into());
    }
    let base =
        fs::canonicalize(root).map_err(|error| format!("cannot resolve evidence root: {error}"))?;
    let requested = Path::new(relative_path);
    if requested.is_absolute() {
        return Err("absolute evidence paths are not allowed".into());
    }
    if requested.components().any(|component| {
        matches!(
            component,
            std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_)
        )
    }) {
        return Err("evidence path may not contain traversal or root components".into());
    }
    let candidate = fs::canonicalize(base.join(requested)).ok();
    let Some(candidate) = candidate else {
        return Ok(None);
    };
    if candidate != base && !candidate.starts_with(&base) {
        return Err("evidence path resolves outside the approved root".into());
    }
    if !candidate.is_file() {
        return Ok(None);
    }
    let metadata = fs::metadata(&candidate)
        .map_err(|error| format!("cannot inspect evidence file: {error}"))?;
    if metadata.len() > MAX_EVIDENCE_FILE_BYTES {
        return Ok(None);
    }
    let source = candidate.to_string_lossy().into_owned();
    if source.len() > MAX_SOURCE_CHARS {
        return Err("resolved evidence path exceeds provenance bound".into());
    }
    Ok(Some((candidate, source)))
}

fn read_bounded(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let metadata =
        fs::metadata(path).map_err(|error| format!("cannot inspect evidence file: {error}"))?;
    if !metadata.is_file() || metadata.len() > MAX_EVIDENCE_FILE_BYTES {
        return Ok(None);
    }
    let file = File::open(path).map_err(|error| format!("cannot open evidence file: {error}"))?;
    let mut bounded = file.take(MAX_EVIDENCE_FILE_BYTES + 1);
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    bounded
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read evidence file: {error}"))?;
    if bytes.len() as u64 > MAX_EVIDENCE_FILE_BYTES {
        return Ok(None);
    }
    Ok(Some(bytes))
}

/// Truncate to at most `limit` characters on a char boundary; delegates to
/// the canonical plain truncation in `phoenix-utils` (shorter text passes
/// through unchanged, so the take-only form is equivalent).
fn truncate_chars(value: &str, limit: usize) -> String {
    phoenix_utils::text::truncate_chars_plain(value, limit)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TaskExecutionOutcome;
    use async_trait::async_trait;
    use phoenix_core::TaskState;
    use phoenix_storage_surrealdb::TaskRow;
    use tempfile::tempdir;

    fn evidence(criterion: &str, measured: bool, source: &str) -> EvidenceRecord {
        EvidenceRecord {
            criterion: criterion.into(),
            kind: EvidenceKind::ObservedFact,
            measured,
            source: source.into(),
            scope: "test".into(),
            detail: "measured by test fixture".into(),
            recorded_at: unix_now(),
        }
    }

    #[test]
    fn empty_missing_duplicate_and_failed_criteria_never_pass() {
        assert!(!evaluate_trusted_acceptance(&[], &[], "test").passed());
        assert!(!evaluate_trusted_acceptance(&["criterion".into()], &[], "test").passed());
        assert!(!evaluate_trusted_acceptance(
            &["criterion".into(), " criterion ".into()],
            &[evidence("criterion", true, "fixture")],
            "test"
        )
        .passed());
        assert!(!evaluate_trusted_acceptance(
            &["criterion".into()],
            &[evidence("criterion", false, "fixture")],
            "test"
        )
        .passed());
    }

    #[test]
    fn duplicate_or_unmatched_evidence_cannot_decide_a_criterion() {
        let criterion = "the artifact is correct".to_owned();
        let duplicate = evaluate_trusted_acceptance(
            std::slice::from_ref(&criterion),
            &[
                evidence(&criterion, true, "first probe"),
                evidence(&criterion, true, "second probe"),
            ],
            "test",
        );
        assert!(!duplicate.passed());
        assert_eq!(duplicate.criteria[0].verdict, CriterionVerdict::Unverified);

        let unmatched = evaluate_trusted_acceptance(
            std::slice::from_ref(&criterion),
            &[evidence("typo criterion", true, "probe")],
            "test",
        );
        assert!(!unmatched.passed());
        assert_eq!(unmatched.criteria[0].verdict, CriterionVerdict::Unverified);
        assert!(unmatched
            .notes
            .iter()
            .any(|note| note.contains("undeclared")));
    }

    #[test]
    fn versioned_criteria_parse_without_interpreting_their_prose() {
        assert_eq!(
            parse_criteria(Some(r#"{"version":1,"criteria":["tests pass"]}"#)).unwrap(),
            vec!["tests pass"]
        );
        assert_eq!(
            parse_criteria(Some("tests pass")).unwrap(),
            vec!["tests pass"]
        );
        assert!(parse_criteria(Some(r#"{"version":2,"criteria":[]}"#)).is_err());
        assert!(parse_criteria(None).unwrap().is_empty());
    }

    #[test]
    fn artifact_collector_is_rooted_bounded_and_hashes_bytes() {
        let root = tempdir().unwrap();
        fs::create_dir(root.path().join("out")).unwrap();
        fs::write(root.path().join("out/result.txt"), b"real result").unwrap();
        let collected =
            collect_artifact_digest(root.path(), "out/result.txt", "artifact exists", "result")
                .unwrap()
                .unwrap();
        assert!(collected.measured);
        assert!(collected.detail.contains("sha256="));
        assert!(collect_artifact_digest(root.path(), "../outside", "c", "s").is_err());
        assert!(collect_artifact_digest(root.path(), "missing", "c", "s")
            .unwrap()
            .is_none());
    }

    #[test]
    fn test_exit_report_collector_requires_integer_exit_code() {
        let root = tempdir().unwrap();
        fs::write(
            root.path().join("passed.json"),
            br#"{"exit_code":0,"failed":0}"#,
        )
        .unwrap();
        fs::write(root.path().join("invalid.json"), br#"{"exit_code":true}"#).unwrap();
        let passed = collect_test_exit_report(root.path(), "passed.json", "tests pass", "ci")
            .unwrap()
            .unwrap();
        assert!(passed.measured);
        assert!(passed.detail.contains("exit_code=0"));
        assert!(
            collect_test_exit_report(root.path(), "invalid.json", "tests pass", "ci")
                .unwrap()
                .is_none()
        );
    }

    struct CriterionEvidenceCollector {
        provide_evidence: bool,
    }

    #[async_trait]
    impl TaskEvidenceCollector for CriterionEvidenceCollector {
        async fn collect(
            &self,
            claim: &TaskClaim,
            _agent_output: &MessageRow,
            _cancellation: CancellationToken,
        ) -> Result<Vec<EvidenceRecord>> {
            Ok(if self.provide_evidence {
                vec![evidence(
                    claim.task.acceptance.as_deref().unwrap_or_default(),
                    true,
                    "controlled test probe",
                )]
            } else {
                Vec::new()
            })
        }
    }

    fn test_claim(acceptance: &str) -> TaskClaim {
        TaskClaim {
            task: TaskRow {
                id: "task_00000000-0000-7000-8000-000000000001".into(),
                goal_id: "goal_00000000-0000-7000-8000-000000000001".into(),
                parent_id: None,
                title: "Verifier adapter test".into(),
                description: None,
                role: None,
                state: TaskState::Running.as_str().into(),
                priority: 0,
                acceptance: Some(acceptance.into()),
                result: None,
                error: None,
                attempts: 1,
                max_attempts: 2,
                model: None,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: Some("worker".into()),
            },
            lease_expires_at: "2099-01-01T00:00:00Z".into(),
        }
    }

    fn test_message() -> MessageRow {
        MessageRow {
            id: "msg_00000000-0000-7000-8000-000000000001".into(),
            thread_id: "thread_00000000-0000-7000-8000-000000000001".into(),
            role: "assistant".into(),
            parts: serde_json::to_string(&vec![ContentPart::text("Task output")]).unwrap(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            run_id: None,
        }
    }

    #[tokio::test]
    async fn acceptance_verifier_completes_only_when_criterion_has_measured_evidence() {
        let verifier = AcceptanceTaskVerifier::new(
            std::sync::Arc::new(CriterionEvidenceCollector {
                provide_evidence: true,
            }),
            "acceptance-test",
        )
        .unwrap();
        let outcome = verifier
            .verify(
                &test_claim("artifact exists"),
                &test_message(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let TaskExecutionOutcome::Verified(verified) = outcome else {
            panic!("measured passing evidence should satisfy the acceptance gate");
        };
        assert_eq!(verified.result, "Task output");
        assert_eq!(verified.evidence["passed"], true);
        assert_eq!(verified.evidence["criteria"][0]["verdict"], "met");
    }

    #[tokio::test]
    async fn acceptance_verifier_parks_unsupported_or_unmeasured_criteria() {
        let verifier = AcceptanceTaskVerifier::new(
            std::sync::Arc::new(CriterionEvidenceCollector {
                provide_evidence: false,
            }),
            "acceptance-test",
        )
        .unwrap();
        let outcome = verifier
            .verify(
                &test_claim("general natural language request"),
                &test_message(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let TaskExecutionOutcome::AwaitingVerification { report, .. } = outcome else {
            panic!("criteria without measurements must remain unverified");
        };
        assert_eq!(report["passed"], false);
        assert_eq!(report["criteria"][0]["verdict"], "unverified");
        assert!(report["refusal_reason"].as_str().is_some());
    }

    fn compiler_recipe(expected: i32) -> CommandRecipe {
        CommandRecipe {
            criterion: "the compiler answers".into(),
            program: std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()),
            args: vec!["--version".into()],
            cwd: None,
            timeout_ms: 60_000,
            expected_exit_code: expected,
        }
    }

    #[tokio::test]
    async fn a_command_recipe_measures_the_real_exit_code() {
        let root = tempdir().unwrap();
        let record = run_command_recipe(root.path(), &compiler_recipe(0), CancellationToken::new())
            .await
            .unwrap();
        record.validate().unwrap();
        assert!(record.measured);
        assert_eq!(record.kind, EvidenceKind::TestExitReport);
        assert!(record.detail.contains("exit_code=0"));
        assert!(record.source.starts_with("recipe:"));

        let record = run_command_recipe(root.path(), &compiler_recipe(7), CancellationToken::new())
            .await
            .unwrap();
        assert!(!record.measured);
        assert!(record.detail.contains("expected=7"));
    }

    #[tokio::test]
    async fn a_recipe_cannot_escape_the_workspace_or_skip_validation() {
        let root = tempdir().unwrap();
        let mut recipe = compiler_recipe(0);
        recipe.cwd = Some("..".into());
        let error = run_command_recipe(root.path(), &recipe, CancellationToken::new())
            .await
            .unwrap_err();
        assert!(error.contains("inside the workspace"));

        let mut recipe = compiler_recipe(0);
        recipe.program = "  ".into();
        assert!(recipe.validate().is_err());
        assert!(
            run_command_recipe(root.path(), &recipe, CancellationToken::new())
                .await
                .is_err()
        );
    }
}
