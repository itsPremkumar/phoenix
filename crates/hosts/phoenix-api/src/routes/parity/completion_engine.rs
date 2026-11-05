//! Alpha-compatible completion primitives.
//!
//! The HTTP handlers in [`super::completion`] own persistence and the state
//! machine; this module owns the deterministic parts that must not be inferred
//! from caller prose:
//!
//! * contract normalization, digesting and validation;
//! * gate-definition digests and input fingerprints;
//! * evidence freshness (`current` / `stale` / `unknown`);
//! * registered check execution (`file.exists`, `artifact.parse`,
//!   `command.run`, `pytest.run`, `manual.review`, `api.request`);
//! * request-to-contract reconciliation;
//! * the finalization decision and its report.
//!
//! The vocabulary is Alpha's on purpose: `returned` is not `verified`,
//! `not_run` is not `passed`, and a stale pass never satisfies a required gate.
//! Nothing here writes to storage; callers apply the transformations under the
//! ledger's optimistic version.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::Digest;

/// Bumped whenever check behaviour changes. Evidence binds this value, so an
/// old implementation cannot answer for a newer one.
pub(crate) const CHECK_VERSION: &str = "1.0.0";

/// The check implementations this build registers. A `check_ref` outside this
/// list is a contract-validation error, never a runtime surprise.
pub(crate) const REGISTERED_CHECKS: &[&str] = &[
    "file.exists",
    "artifact.parse",
    "command.run",
    "pytest.run",
    "manual.review",
    "api.request",
];

const MAX_INSPECT_BYTES: usize = 2 * 1024 * 1024;
const PREVIEW_BYTES: usize = 4000;

const ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "SYSTEMROOT",
    "SystemRoot",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "TEMP",
    "TMP",
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "LANG",
    "LC_ALL",
    "PYTHONIOENCODING",
    "PYTHONUTF8",
    "PYTHONPATH",
    "VIRTUAL_ENV",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
];

const PYTEST_FLAGS: &[&str] = &[
    "-q",
    "-v",
    "-vv",
    "-x",
    "-s",
    "--no-header",
    "--disable-warnings",
    "--tb",
    "-k",
    "-m",
    "-p",
    "--timeout",
];

const VAGUE_PHRASES: &[&str] = &[
    "works correctly",
    "works well",
    "is advanced",
    "is robust",
    "looks good",
    "finish implementation",
    "complete the work",
    "properly implemented",
    "tests pass",
    "all tests pass",
    "make sure it works",
    "high quality",
    "as expected",
];

const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "if", "then", "else", "for", "to", "of", "in", "on",
    "at", "by", "with", "from", "as", "is", "are", "be", "been", "being", "it", "its", "this",
    "that", "these", "those", "i", "you", "we", "they", "he", "she", "them", "us", "my", "your",
    "our", "their", "will", "would", "can", "could", "should", "must", "may", "might", "do",
    "does", "did", "done", "have", "has", "had", "not", "no", "yes", "so", "than", "there", "here",
    "when", "where", "which", "who", "whom", "what", "how", "all", "any", "some", "more", "most",
    "other", "into", "over", "under", "about", "after", "before", "again", "further", "once",
    "please", "need", "needs", "wants", "want", "make", "makes", "made", "using", "use", "used",
    "also", "just", "only", "very", "much", "many",
];

/// Execution settings one check is allowed to see. Never the whole config:
/// checks get no provider keys and no unrelated capabilities.
pub(crate) struct CheckSettings {
    pub workspace: PathBuf,
    pub allow_shell: bool,
    pub allow_network: bool,
    pub timeout: Duration,
    pub max_output_bytes: usize,
}

impl CheckSettings {
    pub fn new(workspace: PathBuf, allow_shell: bool, allow_network: bool) -> Self {
        Self {
            workspace,
            allow_shell,
            allow_network,
            timeout: Duration::from_secs(120),
            max_output_bytes: 256 * 1024,
        }
    }
}

/// What one check execution observed. `outcome` is Alpha's vocabulary.
pub(crate) struct CheckResult {
    pub outcome: &'static str,
    pub reason: String,
    pub exit_code: Option<i64>,
    pub output: String,
    pub output_truncated: bool,
    pub artifacts: Vec<Value>,
    pub context: Value,
    pub duration_seconds: f64,
}

impl CheckResult {
    pub(crate) fn new(outcome: &'static str, reason: impl Into<String>) -> Self {
        Self {
            outcome,
            reason: reason.into(),
            exit_code: None,
            output: String::new(),
            output_truncated: false,
            artifacts: Vec::new(),
            context: Value::Null,
            duration_seconds: 0.0,
        }
    }

    fn invalid(reason: impl Into<String>) -> Self {
        Self::new("invalid_configuration", reason)
    }

    fn blocked(reason: impl Into<String>) -> Self {
        Self::new("blocked", reason)
    }

    fn failed(reason: impl Into<String>) -> Self {
        Self::new("failed", reason)
    }
}

// ---------------------------------------------------------------------------
// Canonical JSON and digests
// ---------------------------------------------------------------------------

fn canonical_into(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Number(value) => out.push_str(&value.to_string()),
        Value::String(value) => {
            out.push_str(&serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned()));
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical_into(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_owned()));
                out.push(':');
                if let Some(value) = map.get(key) {
                    canonical_into(value, out);
                }
            }
            out.push('}');
        }
    }
}

/// Stable serialization: sorted keys, no whitespace variance.
pub(crate) fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    canonical_into(value, &mut out);
    out
}

/// SHA-256 over the canonical form of a JSON value.
pub(crate) fn digest_of(value: &Value) -> String {
    hex::encode(sha2::Sha256::digest(canonical_json(value).as_bytes()))
}

/// Digest over the obligations only. Validation findings and timestamps are
/// deliberately excluded: re-validating is a reading, not an amendment.
pub(crate) fn contract_digest(contract: &Value) -> String {
    let mode = contract
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("normal");
    let version = contract.get("version").and_then(Value::as_i64).unwrap_or(1);
    let mut requirements: Vec<Value> = contract
        .get("requirements")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|requirement| {
            json!({
                "id": requirement.get("requirement_id").and_then(Value::as_str).unwrap_or(""),
                "intent": requirement.get("intent").and_then(Value::as_str).unwrap_or(""),
                "mandatory": requirement.get("mandatory").and_then(Value::as_bool).unwrap_or(true),
                "observable": requirement.get("observable").and_then(Value::as_str).unwrap_or(""),
            })
        })
        .collect();
    requirements.sort_by(|left, right| {
        left.get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(right.get("id").and_then(Value::as_str).unwrap_or(""))
    });
    digest_of(&json!({
        "mode": mode,
        "version": version,
        "requirements": requirements,
    }))
}

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value.get(field).and_then(Value::as_str).unwrap_or("")
}

fn bool_or(value: &Value, field: &str, fallback: bool) -> bool {
    value
        .get(field)
        .and_then(Value::as_bool)
        .unwrap_or(fallback)
}

fn int_or(value: &Value, field: &str, fallback: i64) -> i64 {
    value.get(field).and_then(Value::as_i64).unwrap_or(fallback)
}

// ---------------------------------------------------------------------------
// Requirements and contracts
// ---------------------------------------------------------------------------

/// Turn caller requirements into addressable rows. Plain strings remain
/// supported for the existing Phoenix acceptance list; Alpha-shaped objects
/// gain the full projection.
pub(crate) fn normalize_requirements(
    items: &[Value],
    request_revision: i64,
) -> Result<Vec<Value>, String> {
    let mut output = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let mut requirement = match item {
            Value::String(intent) if !intent.trim().is_empty() => json!({"intent": intent}),
            Value::Object(_) => item.clone(),
            _ => {
                return Err(format!(
                    "requirement {} must be an object or a non-empty string",
                    index + 1
                ))
            }
        };
        let intent = requirement
            .get("intent")
            .or_else(|| requirement.get("title"))
            .or_else(|| requirement.get("description"))
            .or_else(|| requirement.get("criteria"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("requirement {} requires a non-empty `intent`", index + 1))?
            .to_owned();
        let requirement_id = requirement
            .get("requirement_id")
            .or_else(|| requirement.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("req-{}", index + 1));
        let mandatory = bool_or(&requirement, "mandatory", true);
        let observable = text(&requirement, "observable").trim().to_owned();
        let task_id = text(&requirement, "task_id").trim().to_owned();
        let gate_ids: Vec<String> = requirement
            .get("gate_ids")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let notes = text(&requirement, "notes").to_owned();
        let status = requirement
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unverified")
            .to_owned();
        let evidence_ids = requirement
            .get("evidence_ids")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        requirement["requirement_id"] = json!(requirement_id);
        requirement["intent"] = json!(intent);
        requirement["mandatory"] = json!(mandatory);
        requirement["observable"] = json!(observable);
        requirement["task_id"] = json!(task_id);
        requirement["gate_ids"] = json!(gate_ids);
        requirement["notes"] = json!(notes);
        requirement["status"] = json!(status);
        requirement["evidence_ids"] = json!(evidence_ids);
        requirement["request_revision"] = json!(request_revision);
        output.push(requirement);
    }
    Ok(output)
}

/// Build the persisted contract skeleton with its obligation digest.
pub(crate) fn build_contract(
    contract_id: &str,
    mode: &str,
    requirements: Vec<Value>,
    request_revision: i64,
    version: i64,
    now: &str,
) -> Value {
    let mut contract = json!({
        "contract_id": contract_id,
        "version": version,
        "mode": mode,
        "requirements": requirements,
        "findings": [],
        "valid": false,
        "validated_at": Value::Null,
        "request_revision": request_revision,
        "created_at": now,
        "updated_at": now,
    });
    let digest = contract_digest(&contract);
    contract["digest"] = json!(digest);
    contract
}

fn finding(code: &str, severity: &str, message: String, subject: &str) -> Value {
    json!({
        "code": code,
        "severity": severity,
        "message": message,
        "subject_id": subject,
    })
}

fn expectation_is_empty(expectation: &Value) -> bool {
    let Some(expectation) = expectation.as_object() else {
        return true;
    };
    let has = |key: &str| {
        expectation
            .get(key)
            .map(|value| !value.is_null())
            .unwrap_or(false)
    };
    let list = |key: &str| {
        expectation
            .get(key)
            .and_then(Value::as_array)
            .map(|values| !values.is_empty())
            .unwrap_or(false)
    };
    !(has("exit_code")
        || list("required_markers")
        || list("forbidden_markers")
        || has("min_bytes")
        || has("max_bytes")
        || has("artifact_exists")
        || has("status_code"))
}

/// Whether a contract was written in Alpha's observable shape. Legacy Phoenix
/// acceptance lists (plain strings without observables) remain accepted and are
/// reported with warnings rather than blocking an existing integration.
fn strict_contract(contract: &Value, gates: &[Value]) -> bool {
    let observable_requirements = contract
        .get("requirements")
        .and_then(Value::as_array)
        .map(|requirements| {
            requirements.iter().any(|requirement| {
                requirement.get("observable").is_some()
                    || requirement.get("gate_ids").is_some()
                    || requirement.get("mandatory").is_some()
                    || requirement.get("task_id").is_some()
            })
        })
        .unwrap_or(false);
    let executable_gates = gates.iter().any(|gate| gate.get("check_ref").is_some());
    observable_requirements || executable_gates
}

/// Deterministic contract validation. `error` findings block dispatch; the
/// legacy shape downgrades completeness complaints to warnings.
pub(crate) fn validate_contract(
    contract: &Value,
    tasks: &[Value],
    gates: &[Value],
    known_checks: &[&str],
    now: &str,
) -> Vec<Value> {
    let strict = strict_contract(contract, gates);
    let mut findings = Vec::new();
    let severity_error = if strict { "error" } else { "warning" };

    let requirements = contract
        .get("requirements")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if requirements.is_empty() {
        findings.push(finding(
            "contract_empty",
            severity_error,
            "the contract declares no requirements, so there is nothing that could prove the request was carried out".into(),
            "",
        ));
    }
    if gates.is_empty() {
        findings.push(finding(
            "no_gates",
            severity_error,
            "the contract has no acceptance gates; every requirement needs at least one observable check or an explicit manual review".into(),
            "",
        ));
    }

    let task_ids: BTreeSet<&str> = tasks.iter().filter_map(task_id).collect();
    let gate_ids: BTreeSet<&str> = gates.iter().filter_map(gate_id).collect();

    let mut seen_requirements = BTreeSet::new();
    for requirement in &requirements {
        let id = requirement
            .get("requirement_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !seen_requirements.insert(id.to_owned()) {
            findings.push(finding(
                "duplicate_id",
                "error",
                format!("duplicate requirement id `{id}`"),
                id,
            ));
        }
        let intent = text(requirement, "intent");
        let lowered = intent.to_ascii_lowercase();
        if VAGUE_PHRASES.iter().any(|phrase| lowered == *phrase) {
            findings.push(finding(
                "vague_requirement",
                "warning",
                format!("requirement intent `{intent}` states effort, not an observable outcome"),
                id,
            ));
        }
        if !bool_or(requirement, "mandatory", true) {
            continue;
        }
        let task = text(requirement, "task_id").trim();
        if task.is_empty() {
            findings.push(finding(
                "requirement_unassigned",
                severity_error,
                format!("mandatory requirement `{id}` is assigned to no task"),
                id,
            ));
        } else if !task_ids.contains(task) {
            findings.push(finding(
                "requirement_task_missing",
                severity_error,
                format!("requirement `{id}` names task `{task}`, which is not in the plan"),
                id,
            ));
        }
        if text(requirement, "observable").trim().is_empty() {
            findings.push(finding(
                "requirement_no_observable",
                severity_error,
                format!("mandatory requirement `{id}` declares no observable"),
                id,
            ));
        }
        let bound: Vec<&str> = requirement
            .get("gate_ids")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if bound.is_empty() {
            findings.push(finding(
                "requirement_without_gate",
                severity_error,
                format!("mandatory requirement `{id}` is not bound to any gate"),
                id,
            ));
        }
        for gate in bound {
            if !gate_ids.contains(gate) {
                findings.push(finding(
                    "requirement_gate_missing",
                    severity_error,
                    format!("requirement `{id}` names gate `{gate}`, which is not in the plan"),
                    id,
                ));
            }
        }
    }

    let mut seen_gates = BTreeSet::new();
    for gate in gates {
        let id = gate_id(gate).unwrap_or("");
        if !seen_gates.insert(id.to_owned()) {
            findings.push(finding(
                "duplicate_id",
                "error",
                format!("duplicate gate id `{id}`"),
                id,
            ));
        }
        let check_ref = text(gate, "check_ref");
        if check_ref.is_empty() {
            if strict {
                findings.push(finding(
                    "gate_unregistered_check",
                    "error",
                    format!("gate `{id}` names no check implementation"),
                    id,
                ));
            }
        } else if !known_checks.contains(&check_ref) {
            findings.push(finding(
                "gate_unregistered_check",
                "error",
                format!("gate `{id}` names check `{check_ref}`, which is not a registered check implementation"),
                id,
            ));
        }
        let task = text(gate, "task_id").trim();
        if !task.is_empty() && !task_ids.contains(task) {
            findings.push(finding(
                "gate_unknown_task",
                severity_error,
                format!("gate `{id}` belongs to task `{task}`, which is not in the plan"),
                id,
            ));
        }
        let expectation = gate.get("expectation").cloned().unwrap_or(Value::Null);
        if expectation_is_empty(&expectation) && check_ref != "manual.review" {
            findings.push(finding(
                "gate_without_expectation",
                severity_error,
                format!("gate `{id}` measures nothing — an expectation must assert an exit code, markers, sizes, an artifact or a status code"),
                id,
            ));
        }
        let title = text(gate, "title").to_ascii_lowercase();
        if VAGUE_PHRASES.iter().any(|phrase| title.contains(*phrase)) {
            findings.push(finding(
                "vague_gate_title",
                "warning",
                format!("gate `{id}` describes effort rather than an observation"),
                id,
            ));
        }
    }

    for task in tasks {
        let id = task_id(task).unwrap_or("");
        if let Some(parent) = task.get("parent_id").and_then(Value::as_str) {
            if !parent.is_empty() && !task_ids.contains(parent) {
                findings.push(finding(
                    "task_parent_missing",
                    "error",
                    format!("task `{id}` names parent `{parent}`, which is not in the plan"),
                    id,
                ));
            }
        }
        if let Some(dependencies) = task.get("depends_on").and_then(Value::as_array) {
            for dependency in dependencies.iter().filter_map(Value::as_str) {
                if dependency == id {
                    findings.push(finding(
                        "task_self_dependency",
                        "error",
                        format!("task `{id}` depends on itself"),
                        id,
                    ));
                } else if !task_ids.contains(dependency) {
                    findings.push(finding(
                        "task_dependency_missing",
                        "error",
                        format!("task `{id}` depends on `{dependency}`, which is not in the plan"),
                        id,
                    ));
                }
            }
        }
        let outputs = task
            .get("expected_outputs")
            .and_then(Value::as_array)
            .map(|values| !values.is_empty())
            .unwrap_or(false);
        let bound_gates = task
            .get("gate_ids")
            .and_then(Value::as_array)
            .map(|values| !values.is_empty())
            .unwrap_or(false);
        if !outputs && !bound_gates && !bool_or(task, "integration", false) {
            findings.push(finding(
                "task_no_output",
                severity_error,
                format!("task `{id}` declares no expected output and no gate, so its completion is unmeasurable"),
                id,
            ));
        }
        let has_children = tasks.iter().any(|candidate| {
            candidate
                .get("parent_id")
                .and_then(Value::as_str)
                .is_some_and(|parent| parent == id)
        });
        if has_children && !bool_or(task, "integration", false) {
            let integration_gates = gates
                .iter()
                .any(|gate| text(gate, "task_id") == id && bool_or(gate, "integration", false));
            if !integration_gates {
                findings.push(finding(
                    "parent_without_integration_gate",
                    "error",
                    format!(
                        "parent task `{id}` has children but declares no integration criterion"
                    ),
                    id,
                ));
            }
        }
    }

    let stored = contract.get("digest").and_then(Value::as_str).unwrap_or("");
    let recomputed = contract_digest(contract);
    if !stored.is_empty() && stored != recomputed {
        findings.push(finding(
            "digest_mismatch",
            "error",
            "the contract changed after its digest was computed; bump the request revision and re-stamp the digest before dispatch".into(),
            contract.get("contract_id").and_then(Value::as_str).unwrap_or(""),
        ));
    }

    let _ = now;
    findings
}

/// Write findings and validity onto a contract. The digest is intentionally
/// not re-stamped here: a contract edited behind the builder must report a
/// `digest_mismatch` rather than being blessed by validation.
pub(crate) fn apply_validation(contract: &mut Value, findings: Vec<Value>, now: &str) {
    let valid = !findings
        .iter()
        .any(|finding| finding.get("severity").and_then(Value::as_str) == Some("error"));
    contract["findings"] = json!(findings);
    contract["valid"] = json!(valid);
    contract["validated_at"] = json!(now);
    contract["updated_at"] = json!(now);
}

pub(crate) fn blocking_findings(contract: &Value) -> Vec<Value> {
    contract
        .get("findings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|finding| finding.get("severity").and_then(Value::as_str) == Some("error"))
        .collect()
}

// ---------------------------------------------------------------------------
// Gates and evidence freshness
// ---------------------------------------------------------------------------

pub(crate) fn task_id(task: &Value) -> Option<&str> {
    task.get("task_id")
        .or_else(|| task.get("id"))
        .and_then(Value::as_str)
}

pub(crate) fn gate_id(gate: &Value) -> Option<&str> {
    gate.get("gate_id")
        .or_else(|| gate.get("id"))
        .and_then(Value::as_str)
}

/// The Alpha gate status behind a stored Phoenix gate. Older records used
/// `reviewed`/`approved`/`revoked`; they remain readable without rewriting the
/// record.
pub(crate) fn gate_status(gate: &Value) -> String {
    let raw = gate
        .get("status")
        .or_else(|| gate.get("state"))
        .and_then(Value::as_str)
        .unwrap_or("pending");
    match raw {
        "approved" => "passed".to_owned(),
        "reviewed" => {
            if gate.get("verdict").and_then(Value::as_str) == Some("pass") {
                "passed".to_owned()
            } else {
                "failed".to_owned()
            }
        }
        "revoked" => "pending".to_owned(),
        other => other.to_owned(),
    }
}

pub(crate) fn task_state(task: &Value) -> String {
    match task
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("waiting")
    {
        "pending" => "waiting".to_owned(),
        "in_progress" => "in_flight".to_owned(),
        other => other.to_owned(),
    }
}

fn request_revision(gate: &Value) -> i64 {
    int_or(gate, "created_from_request_revision", 1)
}

/// Digest over everything that makes *this* gate's result mean *this*.
pub(crate) fn definition_digest(
    gate: &Value,
    workspace: &Path,
    policy_id: Option<&str>,
    revision: i64,
) -> String {
    digest_of(&json!({
        "schema": 1,
        "kind": gate.get("kind").and_then(Value::as_str).unwrap_or("registered"),
        "check_ref": gate.get("check_ref").and_then(Value::as_str).unwrap_or(""),
        "check_version": CHECK_VERSION,
        "parameters": gate.get("parameters").cloned().unwrap_or_else(|| json!({})),
        "expectation": gate.get("expectation").cloned().unwrap_or(Value::Null),
        "required": bool_or(gate, "required", true),
        "integration": bool_or(gate, "integration", false),
        "policy": policy_id,
        "workspace": workspace.display().to_string(),
        "request_revision": revision,
    }))
}

pub(crate) fn gate_definition_digest(
    gate: &Value,
    workspace: &Path,
    policy_id: Option<&str>,
) -> String {
    definition_digest(gate, workspace, policy_id, request_revision(gate))
}

fn sha256_bytes(data: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(data))
}

/// SHA-256 of each declared input file at run time. Empty when the check
/// declares no path inputs; that keeps the freshness basis honest.
pub(crate) fn input_fingerprints(gate: &Value, workspace: &Path) -> BTreeMap<String, String> {
    let mut fingerprints = BTreeMap::new();
    let parameters = gate.get("parameters").cloned().unwrap_or_else(|| json!({}));
    let mut candidates = Vec::new();
    if let Some(path) = parameters.get("path").and_then(Value::as_str) {
        if !path.is_empty() {
            candidates.push(path.to_owned());
        }
    }
    if let Some(inputs) = parameters.get("inputs").and_then(Value::as_array) {
        for input in inputs.iter().filter_map(Value::as_str) {
            if !input.is_empty() {
                candidates.push(input.to_owned());
            }
        }
    }
    for candidate in candidates {
        let Ok(path) = resolve_path(workspace, &candidate) else {
            continue;
        };
        let Ok(mut file) = std::fs::File::open(&path) else {
            continue;
        };
        let mut hasher = sha2::Sha256::new();
        let mut buffer = [0u8; 8192];
        let mut failed = false;
        loop {
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => hasher.update(&buffer[..read]),
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        if !failed {
            fingerprints.insert(candidate, hex::encode(hasher.finalize()));
        }
    }
    fingerprints
}

/// Every evidence row for a gate. New records keep evidence under the gate and
/// in the scope's evidence map; both are read so old and new records agree.
pub(crate) fn evidence_rows_for<'a>(body: &'a Value, gate: &'a Value) -> Vec<&'a Value> {
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    if let Some(items) = gate.get("evidence").and_then(Value::as_array) {
        for row in items {
            let id = row.get("evidence_id").and_then(Value::as_str).unwrap_or("");
            if id.is_empty() || seen.insert(id.to_owned()) {
                rows.push(row);
            }
        }
    }
    if let Some(ids) = gate.get("evidence_ids").and_then(Value::as_array) {
        let store = body.get("evidence").and_then(Value::as_object);
        for id in ids.iter().filter_map(Value::as_str) {
            if !seen.insert(id.to_owned()) {
                continue;
            }
            if let Some(row) = store.and_then(|map| map.get(id)) {
                rows.push(row);
            }
        }
    }
    rows
}

pub(crate) fn latest_evidence<'a>(body: &'a Value, gate: &'a Value) -> Option<&'a Value> {
    evidence_rows_for(body, gate).into_iter().last()
}

/// Decide whether recorded evidence may still answer for its gate.
pub(crate) fn evaluate_freshness(
    evidence: &Value,
    gate: &Value,
    workspace: &Path,
) -> (String, String) {
    let current = gate_definition_digest(gate, workspace, None);
    let stored = evidence
        .get("definition_digest")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !stored.is_empty() && stored != current {
        return (
            "stale".into(),
            "the gate definition changed after this evidence was recorded (definition digest mismatch)"
                .into(),
        );
    }
    if evidence.get("check_version").and_then(Value::as_str) != Some(CHECK_VERSION) {
        return (
            "stale".into(),
            format!(
                "check implementation changed ({} -> {CHECK_VERSION})",
                evidence
                    .get("check_version")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
            ),
        );
    }
    if bool_or(evidence, "output_truncated", false) {
        return (
            "stale".into(),
            "the captured output exceeded the ceiling, so the result was never fully observed"
                .into(),
        );
    }
    let outcome = evidence
        .get("outcome")
        .and_then(Value::as_str)
        .unwrap_or("not_run");
    if matches!(outcome, "not_run" | "invalid_configuration") {
        return (
            "unknown".into(),
            format!("the check did not produce a result ({outcome})"),
        );
    }
    if evidence.get("freshness_basis").and_then(Value::as_str) == Some("definition+inputs") {
        let live = input_fingerprints(gate, workspace);
        let recorded = evidence
            .get("input_fingerprints")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (path, digest) in &recorded {
            match live.get(path) {
                None => {
                    return (
                        "stale".into(),
                        format!("declared input `{path}` is gone, so this evidence covers nothing"),
                    )
                }
                Some(current) if Some(current.as_str()) != digest.as_str() => {
                    return (
                        "stale".into(),
                        format!("declared input `{path}` changed after this evidence was recorded"),
                    )
                }
                _ => {}
            }
        }
        if let Some(missing) = live.keys().find(|path| !recorded.contains_key(*path)) {
            return (
                "unknown".into(),
                format!("input `{missing}` was not fingerprinted when the check ran"),
            );
        }
    }
    ("current".into(), String::new())
}

/// Recompute freshness across the whole scope, demote passed gates that no
/// longer have current passing evidence, and return the altered evidence ids.
pub(crate) fn refresh_freshness(body: &mut Value, workspace: &Path) -> Vec<String> {
    let gates = body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut updates: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut changed = Vec::new();

    for gate in &gates {
        for evidence in evidence_rows_for(body, gate) {
            let Some(id) = evidence.get("evidence_id").and_then(Value::as_str) else {
                continue;
            };
            let (freshness, reason) = evaluate_freshness(evidence, gate, workspace);
            let previous = evidence
                .get("freshness")
                .and_then(Value::as_str)
                .unwrap_or("current");
            if previous != freshness
                || (freshness == "stale"
                    && evidence
                        .get("invalidation_reason")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .is_empty())
            {
                changed.push(id.to_owned());
            }
            updates.insert(id.to_owned(), (freshness, reason));
        }
    }

    if !updates.is_empty() {
        if let Some(rows) = body.get_mut("gates").and_then(Value::as_array_mut) {
            for gate in rows.iter_mut() {
                if let Some(items) = gate.get_mut("evidence").and_then(Value::as_array_mut) {
                    for item in items.iter_mut() {
                        apply_freshness(item, &updates);
                    }
                }
                if let Some(latest) = gate.get_mut("latest_evidence") {
                    if latest.is_object() {
                        apply_freshness(latest, &updates);
                    }
                }
            }
        }
        if let Some(store) = body.get_mut("evidence").and_then(Value::as_object_mut) {
            for item in store.values_mut() {
                apply_freshness(item, &updates);
            }
        }
    }

    // A gate with no current passing evidence cannot keep a green status.
    let mut demote = Vec::new();
    for (index, gate) in gates.iter().enumerate() {
        let status = gate_status(gate);
        if !matches!(status.as_str(), "passed" | "stale") {
            continue;
        }
        let current_pass = evidence_rows_for(body, gate)
            .into_iter()
            .rev()
            .any(|evidence| {
                evidence.get("outcome").and_then(Value::as_str) == Some("passed")
                    && updates
                        .get(
                            evidence
                                .get("evidence_id")
                                .and_then(Value::as_str)
                                .unwrap_or(""),
                        )
                        .map(|(freshness, _)| freshness == "current")
                        .unwrap_or(false)
            });
        if !current_pass {
            demote.push(index);
        }
    }
    if let Some(rows) = body.get_mut("gates").and_then(Value::as_array_mut) {
        for index in demote {
            if let Some(gate) = rows.get_mut(index) {
                gate["status"] = json!("stale");
                gate["state"] = json!("stale");
                gate["updated_at"] = json!(crate::routes::iso_now());
            }
        }
    }
    changed
}

fn apply_freshness(evidence: &mut Value, updates: &BTreeMap<String, (String, String)>) {
    let Some(id) = evidence.get("evidence_id").and_then(Value::as_str) else {
        return;
    };
    let Some((freshness, reason)) = updates.get(id) else {
        return;
    };
    evidence["freshness"] = json!(freshness);
    evidence["invalidation_reason"] = json!(reason);
}

/// The latest *current* passing evidence, or `None`. This is the only
/// predicate allowed to answer "is this gate proven right now?".
pub(crate) fn current_passing(body: &Value, gate: &Value, workspace: &Path) -> Option<Value> {
    evidence_rows_for(body, gate)
        .into_iter()
        .rev()
        .find(|evidence| {
            evidence.get("outcome").and_then(Value::as_str) == Some("passed")
                && evaluate_freshness(evidence, gate, workspace).0 == "current"
        })
        .cloned()
}

// ---------------------------------------------------------------------------
// Check execution
// ---------------------------------------------------------------------------

fn resolve_path(workspace: &Path, relative: &str) -> Result<PathBuf, String> {
    let candidate = Path::new(relative);
    if candidate.is_absolute() {
        return Err(format!(
            "declared path `{relative}` must be relative to the workspace"
        ));
    }
    let joined = workspace.join(candidate);
    let mut stack: Vec<Component> = Vec::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(format!(
                        "declared path `{relative}` escapes the workspace root"
                    ));
                }
            }
            Component::CurDir => {}
            other => stack.push(other),
        }
    }
    let mut resolved = PathBuf::new();
    for component in stack {
        resolved.push(component.as_os_str());
    }
    Ok(resolved)
}

fn bounded_output(text: String, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text, false);
    }
    let omitted = text.len() - limit;
    let mut start = text.len() - limit;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    (
        format!(
            "[... {omitted} earlier bytes omitted ...]\n{}",
            &text[start..]
        ),
        true,
    )
}

fn strip_control(text: &str) -> String {
    text.chars()
        .filter(|character| {
            let code = *character as u32;
            !(code < 0x20 && *character != '\n' && *character != '\t' && *character != '\r')
                && !(0x7f..0xa0).contains(&code)
                && code != 0x1b
        })
        .collect()
}

fn preview(text: &str) -> String {
    let (bounded, _) = bounded_output(strip_control(text), PREVIEW_BYTES);
    bounded
}

fn expectation_ok(
    expectation: &Value,
    exit_code: Option<i64>,
    output: &str,
    size_bytes: Option<u64>,
    status_code: Option<i64>,
) -> (bool, String) {
    let expected_exit = expectation.get("exit_code").and_then(Value::as_i64);
    if let Some(expected) = expected_exit {
        if let Some(actual) = exit_code {
            if actual != expected {
                return (
                    false,
                    format!("expected exit code {expected}, got {actual}"),
                );
            }
        } else if expected != 0 {
            return (
                false,
                format!("expected exit code {expected}, but no exit code was observed"),
            );
        }
    }
    let markers: Vec<&str> = expectation
        .get("required_markers")
        .and_then(Value::as_array)
        .map(|values| values.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let missing: Vec<&str> = markers
        .into_iter()
        .filter(|marker| !output.contains(marker))
        .collect();
    if !missing.is_empty() {
        return (
            false,
            format!("required markers missing from output: {missing:?}"),
        );
    }
    let forbidden: Vec<&str> = expectation
        .get("forbidden_markers")
        .and_then(Value::as_array)
        .map(|values| values.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let present: Vec<&str> = forbidden
        .into_iter()
        .filter(|marker| output.contains(marker))
        .collect();
    if !present.is_empty() {
        return (
            false,
            format!("forbidden markers present in output: {present:?}"),
        );
    }
    if let (Some(min), Some(size)) = (
        expectation.get("min_bytes").and_then(Value::as_u64),
        size_bytes,
    ) {
        if size < min {
            return (
                false,
                format!("size {size} is below the required minimum {min}"),
            );
        }
    }
    if let (Some(max), Some(size)) = (
        expectation.get("max_bytes").and_then(Value::as_u64),
        size_bytes,
    ) {
        if size > max {
            return (
                false,
                format!("size {size} exceeds the allowed maximum {max}"),
            );
        }
    }
    if let (Some(expected), Some(actual)) = (
        expectation.get("status_code").and_then(Value::as_i64),
        status_code,
    ) {
        if expected != actual {
            return (false, format!("expected status {expected}, got {actual}"));
        }
    }
    (true, String::new())
}

fn read_text(path: &Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|error| format!("{error}"))?;
    let mut buffer = Vec::new();
    file.take(MAX_INSPECT_BYTES as u64)
        .read_to_end(&mut buffer)
        .map_err(|error| format!("{error}"))?;
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

fn parameter<'a>(parameters: &'a Value, field: &str) -> &'a str {
    parameters.get(field).and_then(Value::as_str).unwrap_or("")
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(Value::String(item)) => vec![item.clone()],
        _ => Vec::new(),
    }
}

fn split_argv(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for character in text.chars() {
        match (quote, character) {
            (Some(open), close) if open == close => quote = None,
            (None, '\'' | '"') => quote = Some(character),
            (None, value) if value.is_whitespace() => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            (_, value) => current.push(value),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

fn command_argv(check_ref: &str, parameters: &Value) -> Result<Vec<String>, String> {
    if check_ref == "pytest.run" || parameters.get("targets").is_some() {
        let targets = string_list(parameters.get("targets"));
        let args = string_list(parameters.get("args"));
        for argument in &args {
            let flag = argument.split('=').next().unwrap_or(argument);
            if !argument.starts_with('-') || !PYTEST_FLAGS.contains(&flag) {
                return Err(format!(
                    "pytest argument `{argument}` is not in the allowed flag set {PYTEST_FLAGS:?}"
                ));
            }
        }
        let mut argv = vec![
            std::env::var("PYTHON").unwrap_or_else(|_| "python".to_owned()),
            "-m".to_owned(),
            "pytest".to_owned(),
        ];
        argv.extend(targets);
        argv.extend(args);
        return Ok(argv);
    }
    match parameters.get("argv") {
        Some(Value::Array(items)) => {
            let argv: Vec<String> = items
                .iter()
                .map(|item| match item {
                    Value::String(value) => value.clone(),
                    other => other.to_string(),
                })
                .collect();
            if argv.is_empty() {
                Err("command gate declares no argv array".into())
            } else {
                Ok(argv)
            }
        }
        Some(Value::String(value)) => {
            let argv = split_argv(value);
            if argv.is_empty() {
                Err("command gate declares no argv array".into())
            } else {
                Ok(argv)
            }
        }
        _ => Err("command gate declares no argv array".into()),
    }
}

fn approval_allows(gate: &Value) -> Result<(), String> {
    match gate
        .get("approval_policy")
        .and_then(Value::as_str)
        .unwrap_or("automatic")
    {
        "denied" => Err("the gate's approval policy denies execution".into()),
        "ask_user" => {
            let approval = gate.get("approval").cloned().unwrap_or(Value::Null);
            let digest = approval
                .get("definition_digest")
                .and_then(Value::as_str)
                .unwrap_or("");
            let expected = gate
                .get("definition_digest")
                .and_then(Value::as_str)
                .unwrap_or("");
            let live = !digest.is_empty()
                && (expected.is_empty() || digest == expected)
                && approval.get("revoked_at").is_none();
            if live {
                Ok(())
            } else {
                Err("approval required: approve this gate to bind permission to its current definition digest".into())
            }
        }
        _ => Ok(()),
    }
}

fn cwd_for(parameters: &Value, settings: &CheckSettings) -> Result<PathBuf, String> {
    let relative = parameter(parameters, "cwd");
    if relative.trim().is_empty() {
        Ok(settings.workspace.clone())
    } else {
        resolve_path(&settings.workspace, relative)
    }
}

async fn execute_file(gate: &Value, settings: &CheckSettings) -> CheckResult {
    let parameters = gate.get("parameters").cloned().unwrap_or_else(|| json!({}));
    let relative = parameter(&parameters, "path");
    if relative.is_empty() {
        return CheckResult::invalid("file gate declares no path");
    }
    let path = match resolve_path(&settings.workspace, relative) {
        Ok(path) => path,
        Err(error) => return CheckResult::invalid(error),
    };
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(_) => return CheckResult::failed(format!("`{relative}` does not exist")),
    };
    if !metadata.is_file() {
        return CheckResult::failed(format!("`{relative}` is not a regular file"));
    }
    let size = metadata.len();
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(error) => return CheckResult::failed(format!("could not read `{relative}`: {error}")),
    };
    let mut expectation = gate
        .get("expectation")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if let Some(must_contain) = parameters.get("must_contain").and_then(Value::as_array) {
        let mut markers = expectation
            .get("required_markers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        markers.extend(must_contain.iter().cloned());
        expectation["required_markers"] = json!(markers);
    }
    if expectation.get("min_bytes").is_none() {
        if let Some(min) = parameters.get("min_bytes") {
            expectation["min_bytes"] = min.clone();
        }
    }
    let (ok, reason) = expectation_ok(&expectation, None, &text, Some(size), None);
    let digest = sha256_bytes(&text.as_bytes());
    let outcome = if ok { "passed" } else { "failed" };
    let duration = 0.0;
    CheckResult {
        outcome,
        reason,
        exit_code: None,
        output: if ok { String::new() } else { preview(&text) },
        output_truncated: false,
        artifacts: vec![json!({"path": relative, "sha256": digest, "bytes": size})],
        context: json!({"path": relative, "bytes": size}),
        duration_seconds: duration,
    }
}

async fn execute_artifact(gate: &Value, settings: &CheckSettings) -> CheckResult {
    let parameters = gate.get("parameters").cloned().unwrap_or_else(|| json!({}));
    let relative = parameter(&parameters, "path");
    if relative.is_empty() {
        return CheckResult::invalid("artifact gate declares no path");
    }
    let format = parameter(&parameters, "format").to_ascii_lowercase();
    let format = if format.is_empty() {
        "text".to_owned()
    } else {
        format
    };
    if !matches!(format.as_str(), "text" | "json" | "markdown" | "csv") {
        return CheckResult::invalid(format!("unknown artifact format `{format}`"));
    }
    let path = match resolve_path(&settings.workspace, relative) {
        Ok(path) => path,
        Err(error) => return CheckResult::invalid(error),
    };
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() => metadata,
        _ => return CheckResult::failed(format!("artifact `{relative}` was not produced")),
    };
    let size = metadata.len();
    if size == 0 {
        return CheckResult::failed(format!("artifact `{relative}` is empty"));
    }
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(error) => {
            return CheckResult::failed(format!("could not read artifact `{relative}`: {error}"))
        }
    };
    if format == "json" {
        if let Err(error) = serde_json::from_str::<Value>(&text) {
            return CheckResult::failed(format!(
                "artifact `{relative}` is not valid JSON: {error}"
            ));
        }
    }
    let expectation = gate
        .get("expectation")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let (ok, reason) = expectation_ok(&expectation, None, &text, Some(size), None);
    let outcome = if ok { "passed" } else { "failed" };
    CheckResult {
        outcome,
        reason,
        exit_code: None,
        output: if ok { String::new() } else { preview(&text) },
        output_truncated: false,
        artifacts: vec![json!({
            "path": relative,
            "sha256": sha256_bytes(text.as_bytes()),
            "bytes": size,
        })],
        context: json!({"path": relative, "bytes": size, "format": format}),
        duration_seconds: 0.0,
    }
}

async fn execute_command(gate: &Value, settings: &CheckSettings) -> CheckResult {
    let check_ref = text(gate, "check_ref");
    let parameters = gate.get("parameters").cloned().unwrap_or_else(|| json!({}));
    let argv = match command_argv(check_ref, &parameters) {
        Ok(argv) => argv,
        Err(error) => return CheckResult::invalid(error),
    };
    if !settings.allow_shell {
        return CheckResult::blocked(
            "shell execution is disabled (security.allow_shell is false); this gate was not run",
        );
    }
    if let Err(reason) = approval_allows(gate) {
        return CheckResult::blocked(reason);
    }
    let cwd = match cwd_for(&parameters, settings) {
        Ok(cwd) => cwd,
        Err(error) => return CheckResult::invalid(error),
    };
    if !cwd.is_dir() {
        return CheckResult::invalid(format!(
            "working directory `{}` does not exist",
            cwd.display()
        ));
    }
    let mut timeout = settings.timeout;
    if let Some(declared) = parameters.get("timeout_seconds").and_then(Value::as_f64) {
        if declared <= 0.0 || declared > settings.timeout.as_secs_f64() {
            return CheckResult::invalid(format!(
                "timeout_seconds {declared} must be positive and no greater than {}s",
                settings.timeout.as_secs_f64()
            ));
        }
        timeout = Duration::from_secs_f64(declared);
    }
    let started = Instant::now();
    let mut command = tokio::process::Command::new(&argv[0]);
    command
        .args(argv.iter().skip(1))
        .current_dir(&cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env_clear();
    for name in ENV_ALLOWLIST {
        if let Ok(value) = std::env::var(name) {
            command.env(name, value);
        }
    }
    if let Some(extra) = parameters.get("env").and_then(Value::as_array) {
        for name in extra.iter().filter_map(Value::as_str) {
            if let Ok(value) = std::env::var(name) {
                command.env(name, value);
            }
        }
    }
    let output = match tokio::time::timeout(timeout, command.output()).await {
        Err(_) => {
            return CheckResult {
                outcome: "timed_out",
                reason: format!("timed out after {}s", timeout.as_secs_f64()),
                exit_code: None,
                output: String::new(),
                output_truncated: false,
                artifacts: Vec::new(),
                context: json!({"argv": argv, "cwd": cwd.display().to_string()}),
                duration_seconds: started.elapsed().as_secs_f64(),
            }
        }
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return CheckResult {
                outcome: "invalid_configuration",
                reason: format!("executable `{}` was not found on this host", argv[0]),
                exit_code: None,
                output: String::new(),
                output_truncated: false,
                artifacts: Vec::new(),
                context: json!({"argv": argv, "cwd": cwd.display().to_string()}),
                duration_seconds: started.elapsed().as_secs_f64(),
            }
        }
        Ok(Err(error)) => {
            return CheckResult {
                outcome: "invalid_configuration",
                reason: format!("{error}"),
                exit_code: None,
                output: String::new(),
                output_truncated: false,
                artifacts: Vec::new(),
                context: json!({"argv": argv, "cwd": cwd.display().to_string()}),
                duration_seconds: started.elapsed().as_secs_f64(),
            }
        }
        Ok(Ok(output)) => output,
    };
    let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    let (bounded, truncated) = bounded_output(combined, settings.max_output_bytes);
    let context = json!({
        "argv": argv,
        "cwd": cwd.display().to_string(),
        "duration_seconds": started.elapsed().as_secs_f64(),
    });
    if truncated {
        return CheckResult {
            outcome: "failed",
            reason: format!(
                "output exceeded the {}-byte capture limit; the result was not fully observed, so it cannot be matched",
                settings.max_output_bytes
            ),
            exit_code: output.status.code().map(i64::from),
            output: bounded,
            output_truncated: true,
            artifacts: Vec::new(),
            context,
            duration_seconds: started.elapsed().as_secs_f64(),
        };
    }
    let exit_code = output.status.code().map(i64::from);
    let expectation = gate
        .get("expectation")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let (ok, reason) = expectation_ok(&expectation, exit_code, &bounded, None, None);
    let exit_reason = output
        .status
        .code()
        .filter(|code| *code != 0)
        .map(|code| format!("exit code {code}"))
        .unwrap_or_default();
    let outcome = if ok { "passed" } else { "failed" };
    CheckResult {
        outcome,
        reason: if reason.is_empty() {
            exit_reason
        } else {
            reason
        },
        exit_code,
        output: if ok { String::new() } else { preview(&bounded) },
        output_truncated: false,
        artifacts: Vec::new(),
        context,
        duration_seconds: started.elapsed().as_secs_f64(),
    }
}

async fn execute_api(gate: &Value, settings: &CheckSettings) -> CheckResult {
    if !settings.allow_network {
        return CheckResult::blocked(
            "network checks are disabled (security.allow_network is false); an HTTP probe is an external side effect",
        );
    }
    if let Err(reason) = approval_allows(gate) {
        return CheckResult::blocked(reason);
    }
    let parameters = gate.get("parameters").cloned().unwrap_or_else(|| json!({}));
    let url = parameter(&parameters, "url");
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return CheckResult::invalid(format!("url `{url}` must be an absolute http(s) URL"));
    }
    let method = parameter(&parameters, "method").to_ascii_uppercase();
    let method = if method.is_empty() {
        "GET".to_owned()
    } else {
        method
    };
    if !matches!(method.as_str(), "GET" | "HEAD") {
        return CheckResult::invalid(format!("method `{method}` is not a read-only HTTP verb"));
    }
    let client = match reqwest::Client::builder().timeout(settings.timeout).build() {
        Ok(client) => client,
        Err(error) => return CheckResult::invalid(format!("{error}")),
    };
    let request = if method == "HEAD" {
        client.head(url)
    } else {
        client.get(url)
    }
    .header("User-Agent", format!("phoenix-completion/{CHECK_VERSION}"));
    let started = Instant::now();
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            return CheckResult::failed(format!("request failed: {error}"));
        }
    };
    let status = response.status().as_u16() as i64;
    let body = if method == "HEAD" {
        String::new()
    } else {
        match response.text().await {
            Ok(text) => text,
            Err(error) => return CheckResult::failed(format!("could not read response: {error}")),
        }
    };
    let (bounded, _) = bounded_output(body, settings.max_output_bytes);
    let expectation = gate
        .get("expectation")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let (ok, reason) = expectation_ok(&expectation, None, &bounded, None, Some(status));
    CheckResult {
        outcome: if ok { "passed" } else { "failed" },
        reason,
        exit_code: None,
        output: preview(&bounded),
        output_truncated: false,
        artifacts: Vec::new(),
        context: json!({
            "url": url,
            "method": method,
            "status_code": status,
            "duration_seconds": started.elapsed().as_secs_f64(),
        }),
        duration_seconds: started.elapsed().as_secs_f64(),
    }
}

/// Execute one gate's registered check. Never raises: an unrunnable check is a
/// recorded outcome, never a silent pass.
pub(crate) async fn execute_check(gate: &Value, settings: &CheckSettings) -> CheckResult {
    let check_ref = text(gate, "check_ref");
    match check_ref {
        "file.exists" => execute_file(gate, settings).await,
        "artifact.parse" => execute_artifact(gate, settings).await,
        "command.run" | "pytest.run" => execute_command(gate, settings).await,
        "api.request" => execute_api(gate, settings).await,
        "manual.review" => CheckResult::new(
            "not_run",
            "manual review does not execute; submit a named human verdict through the review endpoint",
        ),
        other => CheckResult::invalid(format!(
            "check `{other}` is not a registered check implementation"
        )),
    }
}

/// Build one evidence row from a check result.
pub(crate) fn build_evidence(
    evidence_id: &str,
    scope_id: &str,
    gate: &Value,
    result: &CheckResult,
    workspace: &Path,
    worker: &str,
    now: &str,
) -> Value {
    let fingerprints = input_fingerprints(gate, workspace);
    let definition = gate_definition_digest(gate, workspace, None);
    let summary = if result.reason.is_empty() {
        result.outcome.to_owned()
    } else {
        result.reason.chars().take(4000).collect()
    };
    json!({
        "evidence_id": evidence_id,
        "scope_id": scope_id,
        "gate_id": gate_id(gate).unwrap_or(""),
        "task_id": text(gate, "task_id"),
        "check_ref": text(gate, "check_ref"),
        "check_version": CHECK_VERSION,
        "outcome": result.outcome,
        "reason": result.reason,
        "summary": summary,
        "exit_code": result.exit_code,
        "output_digest": sha256_bytes(result.output.as_bytes()),
        "output_preview": preview(&result.output),
        "output_truncated": result.output_truncated,
        "artifacts": result.artifacts,
        "input_fingerprints": fingerprints,
        "freshness_basis": if fingerprints.is_empty() { "definition_only" } else { "definition+inputs" },
        "definition_digest": definition,
        "started_at": now,
        "ended_at": now,
        "duration_seconds": result.duration_seconds,
        "context": result.context,
        "worker": worker,
        "freshness": "current",
        "invalidation_reason": "",
        "created_at": now,
    })
}

/// Insert an evidence row into the scope and its gate, preserving the older
/// nested `evidence` array that existing Phoenix readers use.
pub(crate) fn insert_evidence(body: &mut Value, gate_id_value: &str, evidence: Value) {
    let evidence_id = evidence
        .get("evidence_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if !evidence_id.is_empty() {
        if !body.get("evidence").map(Value::is_object).unwrap_or(false) {
            body["evidence"] = json!({});
        }
        if let Some(store) = body.get_mut("evidence").and_then(Value::as_object_mut) {
            store.insert(evidence_id.clone(), evidence.clone());
        }
    }
    if let Some(gates) = body.get_mut("gates").and_then(Value::as_array_mut) {
        if let Some(gate) = gates.iter_mut().find(|gate| {
            gate.get("gate_id")
                .or_else(|| gate.get("id"))
                .and_then(Value::as_str)
                == Some(gate_id_value)
        }) {
            if !gate.get("evidence").map(Value::is_array).unwrap_or(false) {
                gate["evidence"] = json!([]);
            }
            if let Some(items) = gate.get_mut("evidence").and_then(Value::as_array_mut) {
                items.push(evidence.clone());
            }
            if !gate
                .get("evidence_ids")
                .and_then(Value::as_array)
                .map(|ids| {
                    ids.iter()
                        .any(|id| id.as_str() == Some(evidence_id.as_str()))
                })
                .unwrap_or(false)
            {
                if !gate
                    .get("evidence_ids")
                    .map(Value::is_array)
                    .unwrap_or(false)
                {
                    gate["evidence_ids"] = json!([]);
                }
                if let Some(ids) = gate.get_mut("evidence_ids").and_then(Value::as_array_mut) {
                    ids.push(json!(evidence_id));
                }
            }
            gate["latest_evidence"] = evidence.clone();
            gate["definition_digest"] = evidence
                .get("definition_digest")
                .cloned()
                .unwrap_or(Value::Null);
            let attempts = gate.get("attempts").and_then(Value::as_i64).unwrap_or(0);
            gate["attempts"] = json!(attempts + 1);
            gate["updated_at"] = evidence.get("ended_at").cloned().unwrap_or(Value::Null);
        }
    }
}

/// Apply a recorded outcome to the gate's status. Only `passed` is green.
pub(crate) fn apply_gate_outcome(gate: &mut Value, outcome: &str, reason: &str) {
    let status = match outcome {
        "passed" => "passed",
        "failed" | "timed_out" => "failed",
        "blocked" => "blocked",
        "not_run" | "invalid_configuration" => "pending",
        _ => "pending",
    };
    gate["status"] = json!(status);
    gate["state"] = json!(status);
    gate["last_failure"] = json!(if status == "passed" { "" } else { reason });
}

// ---------------------------------------------------------------------------
// Reconciliation
// ---------------------------------------------------------------------------

fn tokens(value: &str) -> BTreeSet<String> {
    value
        .split(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '/' | '-'))
        })
        .map(str::to_ascii_lowercase)
        .filter(|token| token.len() > 1 && !STOPWORDS.contains(&token.as_str()))
        .collect()
}

pub(crate) fn extract_request_clauses(request: &str) -> Vec<String> {
    let mut clauses = Vec::new();
    for chunk in request.split(['\n', '\u{2022}', ';']) {
        let mut text = chunk.trim();
        // Strip a leading bullet or numbering marker.
        while let Some(first) = text.chars().next() {
            if matches!(first, '-' | '*' | '+' | '>' | ':' | '.' | ')') || first.is_ascii_digit() {
                text = &text[first.len_utf8()..];
            } else {
                break;
            }
        }
        let text = text
            .trim()
            .trim_matches(|character: char| matches!(character, ' ' | ',' | ':' | '!' | '?' | '.'));
        if text.split_whitespace().count() >= 3 {
            clauses.push(text.to_owned());
        }
    }
    clauses
}

fn clause_covered(clause: &str, requirement: &Value) -> bool {
    let clause_tokens = tokens(clause);
    let intent = text(requirement, "intent");
    let mut intent_tokens = tokens(intent);
    intent_tokens.extend(tokens(text(requirement, "observable")));
    if clause_tokens.is_empty() || intent_tokens.is_empty() {
        return false;
    }
    if intent
        .to_ascii_lowercase()
        .contains(&clause.to_ascii_lowercase())
    {
        return true;
    }
    let overlap = clause_tokens
        .iter()
        .filter(|token| intent_tokens.contains(*token))
        .count();
    overlap as f64 / clause_tokens.len() as f64 >= 0.75
}

/// Three-valued verdict per requirement. An unreviewed requirement is
/// `unverified`, never `met`.
pub(crate) fn requirement_statuses(body: &Value, workspace: &Path) -> BTreeMap<String, String> {
    let requirements = body
        .get("contract")
        .and_then(|contract| contract.get("requirements"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let gates = body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut statuses = BTreeMap::new();
    for requirement in requirements {
        let id = text(&requirement, "requirement_id").to_owned();
        if !bool_or(&requirement, "mandatory", true) {
            statuses.insert(id, "unverified".to_owned());
            continue;
        }
        let bound: Vec<&str> = requirement
            .get("gate_ids")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if bound.is_empty() || text(&requirement, "observable").trim().is_empty() {
            statuses.insert(id, "unverified".to_owned());
            continue;
        }
        let mut met = false;
        let mut not_met = false;
        let mut unverified = false;
        for gate_id_value in bound {
            let Some(gate) = gates
                .iter()
                .find(|gate| gate_id(gate) == Some(gate_id_value))
            else {
                unverified = true;
                continue;
            };
            if current_passing(body, gate, workspace).is_some() {
                met = true;
            } else if matches!(
                gate_status(gate).as_str(),
                "failed" | "blocked" | "abandoned" | "waived"
            ) {
                not_met = true;
            } else {
                unverified = true;
            }
        }
        statuses.insert(
            id,
            if met {
                "met".to_owned()
            } else if not_met {
                "not_met".to_owned()
            } else if unverified {
                "unverified".to_owned()
            } else {
                "unverified".to_owned()
            },
        );
    }
    statuses
}

pub(crate) fn reconcile(body: &Value, workspace: &Path) -> Value {
    let request = body
        .get("request_snapshot")
        .and_then(Value::as_str)
        .or_else(|| body.get("description").and_then(Value::as_str))
        .or_else(|| body.get("title").and_then(Value::as_str))
        .unwrap_or("");
    let clauses = extract_request_clauses(request);
    let requirements = body
        .get("contract")
        .and_then(|contract| contract.get("requirements"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut unrepresented = Vec::new();
    for clause in &clauses {
        if !requirements
            .iter()
            .any(|requirement| clause_covered(clause, requirement))
        {
            unrepresented.push(clause.clone());
        }
    }

    let statuses = requirement_statuses(body, workspace);
    let mut unmet = Vec::new();
    let mut unverifiable = Vec::new();
    for requirement in &requirements {
        if !bool_or(requirement, "mandatory", true) {
            continue;
        }
        let id = text(requirement, "requirement_id");
        let bound = requirement
            .get("gate_ids")
            .and_then(Value::as_array)
            .map(|values| !values.is_empty())
            .unwrap_or(false);
        if text(requirement, "observable").trim().is_empty() || !bound {
            unverifiable.push(id.to_owned());
            continue;
        }
        if statuses.get(id).map(String::as_str) != Some("met") {
            unmet.push(id.to_owned());
        }
    }

    let clean = unrepresented.is_empty() && unmet.is_empty() && unverifiable.is_empty();
    let notes = if clean && clauses.is_empty() {
        "the request snapshot yielded no candidate clauses, so this clean result covers no obligations"
    } else {
        ""
    };
    json!({
        "basis": "heuristic_clause_match",
        "clauses_seen": clauses.len(),
        "unrepresented": unrepresented,
        "unmet": unmet,
        "unverifiable": unverifiable,
        "clean": clean,
        "notes": notes,
    })
}

// ---------------------------------------------------------------------------
// Finalization
// ---------------------------------------------------------------------------

fn blocker(code: &str, message: String, subject: &str, kind: &str) -> Value {
    json!({
        "code": code,
        "message": message,
        "subject_id": subject,
        "kind": kind,
    })
}

fn decide_target(blockers: &[Value]) -> &'static str {
    if blockers.is_empty() {
        return "complete";
    }
    let kinds: BTreeSet<&str> = blockers
        .iter()
        .filter_map(|blocker| blocker.get("kind").and_then(Value::as_str))
        .collect();
    let codes: BTreeSet<&str> = blockers
        .iter()
        .filter_map(|blocker| blocker.get("code").and_then(Value::as_str))
        .collect();
    if kinds.contains("abandoned")
        || codes.contains("dispatch.unknown")
        || codes
            .iter()
            .any(|code| code.starts_with("dispatch.unresolved"))
    {
        return "handoff_required";
    }
    if kinds.contains("failed") {
        return "failed";
    }
    if kinds.contains("blocked") {
        return "blocked";
    }
    "partial"
}

fn summarize(
    target: &str,
    blockers: &[Value],
    passed: usize,
    failed: usize,
    stale: usize,
    not_run: usize,
    met: usize,
    total: usize,
    reconciliation: &Value,
) -> String {
    let headline = match target {
        "complete" => "Complete — every mandatory requirement has current passing evidence.",
        "partial" => "Partial — useful work landed, but something required is still unproven.",
        "blocked" => "Blocked — a dependency, permission or decision prevents safe continuation.",
        "failed" => "Failed — a required check or task failed with no permitted retry left.",
        "handoff_required" => "Handoff required — state is unrecoverable without a human.",
        _ => "Outcome recorded.",
    };
    let mut lines = vec![
        headline.to_owned(),
        format!(
            "Requirements met: {met}/{total}. Checks: {passed} passed, {failed} failed, {stale} stale, {not_run} not run."
        ),
    ];
    if !blockers.is_empty() {
        lines.push("What is not proven:".to_owned());
        for blocker in blockers.iter().take(12) {
            lines.push(format!(
                "  - [{}] {}",
                text(blocker, "code"),
                text(blocker, "message")
            ));
        }
        if blockers.len() > 12 {
            lines.push(format!("  - ...and {} more", blockers.len() - 12));
        }
    }
    if reconciliation
        .get("unrepresented")
        .and_then(Value::as_array)
        .map(|values| !values.is_empty())
        .unwrap_or(false)
    {
        let count = reconciliation
            .get("unrepresented")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0);
        lines.push(format!(
            "Request clauses with no requirement covering them: {count} (basis: heuristic_clause_match)."
        ));
    }
    lines.join("\n")
}

/// Compute the finalization report without moving the scope. Freshness is
/// recomputed from the persisted evidence so a report cannot be built on a
/// check whose inputs changed underneath it.
pub(crate) fn evaluate_final(
    body: &Value,
    workspace: &Path,
    now: &str,
    attempt: u64,
    rerun_required: bool,
    rerun_gate_ids: &BTreeSet<String>,
) -> Value {
    let contract = body.get("contract").cloned().unwrap_or(Value::Null);
    let tasks = body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let gates = body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut blockers = Vec::new();

    if contract.is_null() {
        blockers.push(blocker(
            "contract.unvalidated",
            "the acceptance contract has never been validated".into(),
            "",
            "unverified",
        ));
    } else if contract.get("valid").and_then(Value::as_bool) != Some(true) {
        let findings = blocking_findings(&contract);
        if findings.is_empty() {
            blockers.push(blocker(
                "contract.unvalidated",
                "the acceptance contract has never been validated".into(),
                "",
                "unverified",
            ));
        } else {
            for finding in findings {
                blockers.push(blocker(
                    &format!("contract.{}", text(&finding, "code")),
                    text(&finding, "message").to_owned(),
                    text(&finding, "subject_id"),
                    "unverified",
                ));
            }
        }
    }

    let statuses = requirement_statuses(body, workspace);
    let requirements = contract
        .get("requirements")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for requirement in &requirements {
        if !bool_or(requirement, "mandatory", true) {
            continue;
        }
        let id = text(requirement, "requirement_id");
        let status = statuses.get(id).map(String::as_str).unwrap_or("unverified");
        if status == "met" {
            continue;
        }
        blockers.push(blocker(
            if status == "not_met" {
                "requirement.unmet"
            } else {
                "requirement.unverified"
            },
            format!(
                "mandatory requirement `{id}` ({}) is {status}; no current passing evidence decides it",
                text(requirement, "intent").chars().take(160).collect::<String>()
            ),
            id,
            if status == "not_met" { "failed" } else { "unverified" },
        ));
    }

    for gate in &gates {
        if !bool_or(gate, "required", true) {
            continue;
        }
        let id = gate_id(gate).unwrap_or("");
        let status = gate_status(gate);
        if status == "passed" && current_passing(body, gate, workspace).is_some() {
            continue;
        }
        let (code, kind, detail) = match status.as_str() {
            "waived" | "abandoned" => (
                format!("gate.{status}"),
                "omitted",
                "a visible decision to skip it, not a pass".to_owned(),
            ),
            "stale" => (
                "gate.stale".to_owned(),
                "unverified",
                "has stale evidence and must be re-run".to_owned(),
            ),
            "blocked" => (
                "gate.blocked".to_owned(),
                "blocked",
                format!("is blocked: {}", text(gate, "last_failure")),
            ),
            "failed" => (
                "gate.failed".to_owned(),
                "failed",
                format!("failed: {}", text(gate, "last_failure")),
            ),
            _ => (
                "gate.not_proven".to_owned(),
                "unverified",
                format!("is {status} — not run is never a pass"),
            ),
        };
        blockers.push(blocker(
            &code,
            format!("required gate `{id}` {detail}"),
            id,
            kind,
        ));
    }

    for task in &tasks {
        let id = task_id(task).unwrap_or("");
        let state = task_state(task);
        if state == "verified" {
            continue;
        }
        match state.as_str() {
            "abandoned" => blockers.push(blocker(
                "task.abandoned",
                format!(
                    "task `{id}` was abandoned: {}",
                    text(task, "blocked_reason")
                ),
                id,
                "abandoned",
            )),
            "blocked" => blockers.push(blocker(
                "task.blocked",
                format!("task `{id}` is blocked: {}", text(task, "blocked_reason")),
                id,
                "blocked",
            )),
            "failed" => blockers.push(blocker(
                "task.failed",
                format!("task `{id}` failed with no permitted retry left"),
                id,
                "failed",
            )),
            _ => {
                let unproven: Vec<&str> = task
                    .get("gate_ids")
                    .and_then(Value::as_array)
                    .map(|ids| {
                        ids.iter()
                            .filter_map(Value::as_str)
                            .filter(|gate_id_value| {
                                gates
                                    .iter()
                                    .find(|gate| gate_id(gate) == Some(*gate_id_value))
                                    .map(|gate| {
                                        bool_or(gate, "required", true)
                                            && current_passing(body, gate, workspace).is_none()
                                    })
                                    .unwrap_or(true)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let detail = if unproven.is_empty() {
                    "every required gate passes, but the task has not been verified — verify it after the worker returns".to_owned()
                } else {
                    format!(
                        "required gates without current passing evidence: {}",
                        unproven.join(", ")
                    )
                };
                blockers.push(blocker(
                    "task.unverified",
                    format!("task `{id}` is {state}: {detail}"),
                    id,
                    "unverified",
                ));
            }
        }
        let outputs = task
            .get("expected_outputs")
            .and_then(Value::as_array)
            .map(|values| !values.is_empty())
            .unwrap_or(false);
        if outputs {
            let proven = task
                .get("gate_ids")
                .and_then(Value::as_array)
                .map(|ids| {
                    ids.iter().filter_map(Value::as_str).any(|gate_id_value| {
                        gates
                            .iter()
                            .find(|gate| gate_id(gate) == Some(gate_id_value))
                            .and_then(|gate| current_passing(body, gate, workspace))
                            .is_some()
                    })
                })
                .unwrap_or(false);
            if !proven {
                blockers.push(blocker(
                    "output.unproven",
                    format!(
                        "task `{id}` declares outputs with no current passing gate proving them"
                    ),
                    id,
                    "unverified",
                ));
            }
        }
    }

    for dispatch in body
        .get("dispatches")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let id = dispatch
            .get("dispatch_id")
            .or_else(|| dispatch.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        match text(&dispatch, "state") {
            "launch_failed" => blockers.push(blocker(
                "dispatch.launch_failed",
                format!(
                    "dispatch `{id}` never started: {}",
                    text(&dispatch, "launch_error")
                ),
                id,
                "failed",
            )),
            "unknown" => blockers.push(blocker(
                "dispatch.unknown",
                format!(
                    "dispatch `{id}` has an unreadable state: {}",
                    text(&dispatch, "terminal_reason")
                ),
                id,
                "blocked",
            )),
            _ => {}
        }
    }

    let reconciliation = reconcile(body, workspace);
    for clause in reconciliation
        .get("unrepresented")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        blockers.push(blocker(
            "request.unrepresented",
            format!(
                "request clause is covered by no requirement: {}",
                clause.as_str().unwrap_or("")
            ),
            "",
            "unverified",
        ));
    }
    for requirement in reconciliation
        .get("unverifiable")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        blockers.push(blocker(
            "requirement.unverifiable",
            format!(
                "requirement `{}` declares no observable, so it can never be proven",
                requirement.as_str().unwrap_or("")
            ),
            requirement.as_str().unwrap_or(""),
            "unverified",
        ));
    }

    if bool_or(body, "budget_exhausted", false) {
        blockers.push(blocker(
            "budget.exhausted",
            text(body, "exhaustion_reason").to_owned(),
            "",
            "blocked",
        ));
    }

    let mut not_rerun = Vec::new();
    if rerun_required {
        // A full pass was requested; nothing is downgraded for skipped reruns.
    } else {
        for gate in &gates {
            if !bool_or(gate, "required", true) {
                continue;
            }
            let id = gate_id(gate).unwrap_or("");
            if !rerun_gate_ids.contains(id) {
                not_rerun.push(id.to_owned());
            }
        }
        if !not_rerun.is_empty() {
            blockers.push(blocker(
                "verification.not_rerun",
                format!(
                    "this attempt did not re-run required checks {}; a full verification pass is not claimed, so the outcome is downgraded",
                    not_rerun.join(", ")
                ),
                "",
                "unverified",
            ));
        }
    }

    let target = decide_target(&blockers);
    let mut ran = 0usize;
    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut stale = 0usize;
    let mut not_run = 0usize;
    for gate in &gates {
        let state = gate_status(gate);
        if !gate
            .get("evidence_ids")
            .and_then(Value::as_array)
            .map(Vec::is_empty)
            .unwrap_or(true)
            || !gate
                .get("evidence")
                .and_then(Value::as_array)
                .map(Vec::is_empty)
                .unwrap_or(true)
        {
            ran += 1;
        }
        match state.as_str() {
            "passed" => passed += 1,
            "failed" => failed += 1,
            "stale" => stale += 1,
            "pending" | "running" => not_run += 1,
            _ => {}
        }
    }
    let met = requirements
        .iter()
        .filter(|requirement| bool_or(requirement, "mandatory", true))
        .filter(|requirement| {
            statuses
                .get(text(requirement, "requirement_id"))
                .map(String::as_str)
                == Some("met")
        })
        .count();
    let total = requirements
        .iter()
        .filter(|requirement| bool_or(requirement, "mandatory", true))
        .count();

    json!({
        "status": target,
        "enforced": false,
        "complete": target == "complete",
        "blockers": blockers,
        "checks_ran": ran,
        "checks_passed": passed,
        "checks_failed": failed,
        "checks_stale": stale,
        "checks_not_run": not_run,
        "requirements_met": met,
        "requirements_total": total,
        "not_rerun": not_rerun,
        "reconciliation": reconciliation,
        "summary": summarize(target, &blockers, passed, failed, stale, not_run, met, total, &reconciliation),
        "generated_at": now,
        "attempt": attempt,
    })
}

/// Progress digest over decided state only. Prose rewrites must not consume a
/// finalization retry.
pub(crate) fn progress_fingerprint(body: &Value) -> String {
    let mut gates = body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|gate| {
            format!(
                "{}:{}:{}",
                gate_id(gate).unwrap_or(""),
                gate_status(gate),
                int_or(gate, "attempts", 0)
            )
        })
        .collect::<Vec<_>>();
    gates.sort();
    let mut tasks = body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|task| {
            format!(
                "{}:{}:{}",
                task_id(task).unwrap_or(""),
                task_state(task),
                int_or(task, "attempts", 0)
            )
        })
        .collect::<Vec<_>>();
    tasks.sort();
    let mut dispatches = body
        .get("dispatches")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|dispatch| {
            format!(
                "{}:{}",
                dispatch
                    .get("dispatch_id")
                    .or_else(|| dispatch.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                text(dispatch, "state")
            )
        })
        .collect::<Vec<_>>();
    dispatches.sort();
    let payload = json!({
        "gates": gates,
        "tasks": tasks,
        "dispatches": dispatches,
    });
    digest_of(&payload).chars().take(32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_sorts_keys() {
        assert_eq!(canonical_json(&json!({"b": 1, "a": 2})), r#"{"a":2,"b":1}"#);
    }

    #[test]
    fn contract_digest_changes_when_obligations_change() {
        let first = json!({"mode": "normal", "version": 1, "requirements": [
            {"requirement_id": "req-1", "intent": "ship it", "mandatory": true, "observable": "file exists"}
        ]});
        let second = json!({"mode": "normal", "version": 1, "requirements": [
            {"requirement_id": "req-1", "intent": "ship it well", "mandatory": true, "observable": "file exists"}
        ]});
        assert_ne!(contract_digest(&first), contract_digest(&second));
    }

    #[test]
    fn clauses_are_split_and_short_fragments_dropped() {
        let clauses =
            extract_request_clauses("Thanks!\n- Write the report\n- publish the dashboard");
        assert_eq!(clauses, vec!["Write the report", "publish the dashboard"]);
    }
}
