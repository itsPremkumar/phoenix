//! The policy engine routes.
//!
//! Every sensitive action is classified `allow`, `deny` or `approval` before it runs. The
//! classification is the operator's policy, not the caller's opinion: operator rules are
//! evaluated first, the built-in fail-closed table second, and anything that matches
//! neither needs a human decision.
//!
//! Operator policies and approval requests are durable records. They live in the primary
//! datastore's key/value area, scoped to the account that owns them, so one account's
//! policy can never auto-approve another account's action.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::AppState;

/// The policy routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/policy/evaluate", post(evaluate_action))
        .route("/api/policy/policies", get(list_policies).post(add_policy))
        .route("/api/policy/policies/{policy_id}", delete(remove_policy))
        .route(
            "/api/policy/approvals",
            get(list_approvals).post(create_approval),
        )
        .route(
            "/api/policy/approvals/{request_id}/decide",
            post(decide_approval),
        )
}

/// The built-in fail-closed table.
///
/// The order is the contract: the first pattern that matches decides the verdict. Every
/// entry here is a capability class, never a caller's own claim about what it is doing.
const BASE_RULES: &[(&str, &str, &str)] = &[
    ("read:*", "allow", "read-only observation"),
    ("search:*", "allow", "read-only research"),
    ("test:*", "allow", "verification is always safe"),
    ("lint:*", "allow", "static analysis is side-effect free"),
    ("git:commit", "approval", "code enters history"),
    ("git:push", "approval", "code leaves the machine"),
    ("git:merge", "approval", "integration needs review"),
    ("deploy:*", "approval", "production impact"),
    ("email:send", "approval", "external communication"),
    ("message:send", "approval", "external communication"),
    (
        "payment:*",
        "deny",
        "financial actions are out of scope without explicit policy",
    ),
    (
        "secret:export",
        "deny",
        "credential exfiltration is never allowed",
    ),
    ("db:drop", "deny", "irreversible destruction"),
    ("fs:delete:production", "deny", "irreversible destruction"),
    (
        "fs:delete:*",
        "approval",
        "deletion needs a second pair of eyes",
    ),
    ("shell:rm -rf*", "deny", "mass deletion pattern"),
    ("shell:*", "approval", "arbitrary execution needs review"),
];

/// One operator policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyRow {
    /// The policy's identifier, used by delete and by the evaluation result.
    pub policy_id: String,
    /// The action glob this policy applies to.
    pub action_pattern: String,
    /// The actor it applies to, or `*` for every actor.
    pub actor: String,
    /// The project it applies to, or `*` for every project.
    pub project_id: String,
    /// `allow`, `deny` or `approval`.
    pub auto: String,
    /// Why the operator wrote it.
    pub note: String,
    /// When it was written, as an ISO 8601 instant.
    pub created_at: String,
}

/// One approval request raised against the policy engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyApprovalRow {
    /// The request identifier.
    pub request_id: String,
    /// The action awaiting a decision.
    pub action: String,
    /// Who asked for it.
    pub actor: String,
    /// The project the action belongs to.
    pub project_id: String,
    /// Why the action is needed.
    pub reason: String,
    /// `pending`, `approved` or `rejected`.
    pub status: String,
    /// Who decided it, once it is decided.
    #[serde(default)]
    pub decided_by: Option<String>,
    /// When it was raised, as an ISO 8601 instant.
    pub created_at: String,
}

/// The stored shape of the operator policies.
#[derive(Debug, Default, Serialize, Deserialize)]
struct PolicyDocument {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    policies: Vec<PolicyRow>,
}

/// The stored shape of the approval requests.
#[derive(Debug, Default, Serialize, Deserialize)]
struct ApprovalDocument {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    approvals: Vec<PolicyApprovalRow>,
}

/// Serializes the read-modify-write of the policy document inside this process.
///
/// Two concurrent `POST /api/policy/policies` requests would otherwise both read the same
/// list and the second write would silently drop the first policy.
static POLICY_DOCUMENT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Serializes the read-modify-write of the approval document.
static APPROVAL_DOCUMENT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The key holding one account's operator policies.
fn policies_key(owner: &str) -> String {
    format!("policy.{owner}.policies.v1")
}

/// The key holding one account's approval requests.
fn approvals_key(owner: &str) -> String {
    format!("policy.{owner}.approvals.v1")
}

/// Classify an action against the operator's policies and the built-in table.
///
/// The signature is the contract: the caller names the action, and the engine answers with
/// a verdict, a reason and the rule that produced it. A policy that matches nothing is not
/// an allow.
pub fn classify(action: &str, actor: &str, project_id: &str, policies: &[PolicyRow]) -> Value {
    for policy in policies {
        let applies = glob_match(&policy.action_pattern, action)
            && (policy.actor == "*" || policy.actor == actor)
            && (policy.project_id == "*" || policy.project_id == project_id);
        if applies {
            let reason = if policy.note.is_empty() {
                format!("operator policy {}", policy.policy_id)
            } else {
                policy.note.clone()
            };
            return json!({
                "verdict": policy.auto,
                "reason": reason,
                "matched_rule": policy.policy_id,
            });
        }
    }
    for (pattern, verdict, reason) in BASE_RULES {
        if glob_match(pattern, action) {
            return json!({
                "verdict": verdict,
                "reason": reason,
                "matched_rule": format!("base:{pattern}"),
            });
        }
    }
    json!({
        "verdict": "approval",
        "reason": "no rule matched; fail-closed to approval",
        "matched_rule": Value::Null,
    })
}

/// The runtime admission verdict for one action: the operator policies first,
/// then the built-in fail-closed table — the same evaluation the HTTP route
/// serves, exposed so dispatch sites can enforce it before side effects.
pub(crate) async fn admission_verdict(
    state: &AppState,
    owner: &str,
    action: &str,
    actor: &str,
    project_id: &str,
) -> Result<Value, String> {
    let policies = read_policies(state, owner).await?;
    Ok(classify(action, actor, project_id, &policies))
}

/// Match a shell-style glob (`*`, `?`, `[abc]`, `[!abc]`) against a whole string.
fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    glob_match_from(&pattern, 0, &text, 0)
}

/// The bounded glob matcher behind [`glob_match`].
fn glob_match_from(pattern: &[char], mut at: usize, text: &[char], mut index: usize) -> bool {
    while at < pattern.len() {
        match pattern[at] {
            '*' => {
                while at + 1 < pattern.len() && pattern[at + 1] == '*' {
                    at += 1;
                }
                if at + 1 == pattern.len() {
                    return true;
                }
                return (index..=text.len())
                    .any(|next| glob_match_from(pattern, at + 1, text, next));
            }
            '?' => {
                if index >= text.len() {
                    return false;
                }
                at += 1;
                index += 1;
            }
            '[' => {
                let Some((matched, consumed)) = match_class(pattern, at, text.get(index).copied())
                else {
                    // An unterminated class is a literal `[`.
                    if index >= text.len() || text[index] != '[' {
                        return false;
                    }
                    at += 1;
                    index += 1;
                    continue;
                };
                if !matched {
                    return false;
                }
                at = consumed;
                index += 1;
            }
            expected => {
                if index >= text.len() || text[index] != expected {
                    return false;
                }
                at += 1;
                index += 1;
            }
        }
    }
    index == text.len()
}

/// Match one `[...]` class at `at`, answering the verdict and the index after the class.
fn match_class(pattern: &[char], at: usize, candidate: Option<char>) -> Option<(bool, usize)> {
    let mut cursor = at + 1;
    let mut negated = false;
    if cursor < pattern.len() && (pattern[cursor] == '!' || pattern[cursor] == '^') {
        negated = true;
        cursor += 1;
    }
    let mut matched = false;
    let mut first = true;
    while cursor < pattern.len() {
        if pattern[cursor] == ']' && !first {
            let Some(_candidate) = candidate else {
                return Some((false, cursor + 1));
            };
            return Some((matched != negated, cursor + 1));
        }
        first = false;
        let start = pattern[cursor];
        if cursor + 2 < pattern.len() && pattern[cursor + 1] == '-' && pattern[cursor + 2] != ']' {
            let end = pattern[cursor + 2];
            if let Some(candidate) = candidate {
                if candidate >= start && candidate <= end {
                    matched = true;
                }
            }
            cursor += 3;
        } else {
            if candidate == Some(start) {
                matched = true;
            }
            cursor += 1;
        }
    }
    None
}

/// The body of an evaluation.
#[derive(Debug, Deserialize)]
pub struct EvaluateRequest {
    /// The action being attempted, for example `git:push`.
    pub action: String,
    /// The actor. `*` means "the caller did not say".
    #[serde(default = "wildcard")]
    pub actor: String,
    /// The project. `*` means "the caller did not say".
    #[serde(default = "wildcard")]
    pub project_id: String,
}

/// The default scope of an evaluation.
fn wildcard() -> String {
    "*".to_string()
}

/// Read the operator policies of one account.
async fn read_policies(state: &AppState, owner: &str) -> Result<Vec<PolicyRow>, String> {
    let raw = crate::routes::kv_read(state, &policies_key(owner))
        .await
        .map_err(|error| error.public_message())?;
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    // A document that cannot be parsed is an error, not an empty policy set: silently
    // treating it as empty would downgrade every operator rule to the base table.
    let document: PolicyDocument = serde_json::from_str(&raw)
        .map_err(|error| format!("the stored policy document is unreadable: {error}"))?;
    Ok(document.policies)
}

/// Write the operator policies of one account.
async fn write_policies(
    state: &AppState,
    owner: &str,
    policies: &[PolicyRow],
) -> Result<(), String> {
    let document = PolicyDocument {
        version: 1,
        policies: policies.to_vec(),
    };
    let raw = serde_json::to_string(&document).map_err(|error| error.to_string())?;
    crate::routes::kv_write(state, &policies_key(owner), &raw)
        .await
        .map_err(|error| error.public_message())
}

/// Read the approval requests of one account.
async fn read_approvals(state: &AppState, owner: &str) -> Result<Vec<PolicyApprovalRow>, String> {
    let raw = crate::routes::kv_read(state, &approvals_key(owner))
        .await
        .map_err(|error| error.public_message())?;
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let document: ApprovalDocument = serde_json::from_str(&raw)
        .map_err(|error| format!("the stored approval document is unreadable: {error}"))?;
    Ok(document.approvals)
}

/// Write the approval requests of one account.
async fn write_approvals(
    state: &AppState,
    owner: &str,
    approvals: &[PolicyApprovalRow],
) -> Result<(), String> {
    let document = ApprovalDocument {
        version: 1,
        approvals: approvals.to_vec(),
    };
    let raw = serde_json::to_string(&document).map_err(|error| error.to_string())?;
    crate::routes::kv_write(state, &approvals_key(owner), &raw)
        .await
        .map_err(|error| error.public_message())
}

/// The account a policy record belongs to.
fn owner_of(principal: &crate::Principal) -> String {
    principal.id.to_string()
}

/// When a record was written, as an ISO 8601 instant.
fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Classify one action.
async fn evaluate_action(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<EvaluateRequest>,
) -> Response {
    if body.action.trim().is_empty() {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "action must not be empty");
    }
    let policies = match read_policies(&state, &owner_of(&principal)).await {
        Ok(policies) => policies,
        Err(error) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    Json(classify(
        &body.action,
        &body.actor,
        &body.project_id,
        &policies,
    ))
    .into_response()
}

/// The operator policies of the calling account.
async fn list_policies(State(state): State<AppState>, principal: crate::Principal) -> Response {
    match read_policies(&state, &owner_of(&principal)).await {
        Ok(policies) => Json(json!({ "policies": policies })).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

/// The body of a policy creation.
#[derive(Debug, Deserialize)]
pub struct PolicyCreateRequest {
    /// The action glob the policy covers.
    pub action_pattern: String,
    /// The actor it covers.
    #[serde(default = "wildcard")]
    pub actor: String,
    /// The project it covers.
    #[serde(default = "wildcard")]
    pub project_id: String,
    /// `allow`, `deny` or `approval`.
    #[serde(default = "default_auto")]
    pub auto: String,
    /// Why the operator wrote it.
    #[serde(default)]
    pub note: String,
}

/// The default verdict of a new policy.
fn default_auto() -> String {
    "allow".to_string()
}

/// Add an operator policy.
async fn add_policy(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<PolicyCreateRequest>,
) -> Response {
    let auto = body.auto.trim().to_string();
    if !matches!(auto.as_str(), "allow" | "deny" | "approval") {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "auto must be allow|deny|approval.",
        );
    }
    if body.action_pattern.trim().is_empty() {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "action_pattern must not be empty.",
        );
    }
    let owner = owner_of(&principal);
    let _guard = POLICY_DOCUMENT_LOCK.lock().await;
    let mut policies = match read_policies(&state, &owner).await {
        Ok(policies) => policies,
        Err(error) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let policy = PolicyRow {
        policy_id: format!("pol-{}", short_id()),
        action_pattern: body.action_pattern.trim().to_string(),
        actor: body.actor,
        project_id: body.project_id,
        auto,
        note: body.note,
        created_at: now(),
    };
    policies.push(policy.clone());
    if let Err(error) = write_policies(&state, &owner, &policies).await {
        return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error);
    }
    (StatusCode::CREATED, Json(policy)).into_response()
}

/// Remove an operator policy.
async fn remove_policy(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(policy_id): Path<String>,
) -> Response {
    let owner = owner_of(&principal);
    let _guard = POLICY_DOCUMENT_LOCK.lock().await;
    let mut policies = match read_policies(&state, &owner).await {
        Ok(policies) => policies,
        Err(error) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let before = policies.len();
    policies.retain(|policy| policy.policy_id != policy_id);
    let removed = policies.len() != before;
    if removed {
        if let Err(error) = write_policies(&state, &owner, &policies).await {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error);
        }
    }
    Json(json!({ "removed": removed })).into_response()
}

/// The body of an approval request.
#[derive(Debug, Deserialize)]
pub struct ApprovalCreateRequest {
    /// The action awaiting a decision.
    pub action: String,
    /// Who asked for it.
    #[serde(default = "default_requester")]
    pub actor: String,
    /// The project the action belongs to.
    #[serde(default = "wildcard")]
    pub project_id: String,
    /// Why the action is needed.
    #[serde(default)]
    pub reason: String,
}

/// The default requester of an approval.
fn default_requester() -> String {
    "agent".to_string()
}

/// The query for the approval list.
#[derive(Debug, Deserialize)]
pub struct ApprovalQuery {
    /// Only the requests in this state.
    status: Option<String>,
}

/// Raise an approval request.
async fn create_approval(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<ApprovalCreateRequest>,
) -> Response {
    if body.action.trim().is_empty() {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "action must not be empty.",
        );
    }
    let owner = owner_of(&principal);
    let _guard = APPROVAL_DOCUMENT_LOCK.lock().await;
    let mut approvals = match read_approvals(&state, &owner).await {
        Ok(approvals) => approvals,
        Err(error) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let request = PolicyApprovalRow {
        request_id: format!("ap-{}", short_id()),
        action: body.action.trim().to_string(),
        actor: body.actor,
        project_id: body.project_id,
        reason: body.reason,
        status: "pending".to_string(),
        decided_by: None,
        created_at: now(),
    };
    approvals.push(request.clone());
    if let Err(error) = write_approvals(&state, &owner, &approvals).await {
        return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error);
    }
    (StatusCode::CREATED, Json(request)).into_response()
}

/// The approval requests of the calling account.
async fn list_approvals(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ApprovalQuery>,
) -> Response {
    let approvals = match read_approvals(&state, &owner_of(&principal)).await {
        Ok(approvals) => approvals,
        Err(error) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let rows: Vec<PolicyApprovalRow> = match query.status.as_deref() {
        Some(status) if !status.is_empty() => approvals
            .into_iter()
            .filter(|row| row.status == status)
            .collect(),
        _ => approvals,
    };
    Json(json!({ "approvals": rows, "count": rows.len() })).into_response()
}

/// The body of a decision.
#[derive(Debug, Deserialize)]
pub struct ApprovalDecideRequest {
    /// Whether the action is allowed.
    #[serde(default = "default_approved")]
    pub approved: bool,
    /// Who decided.
    #[serde(default = "default_decider")]
    pub decided_by: String,
}

/// The default decision when the caller omits it.
fn default_approved() -> bool {
    true
}

/// The default decider.
fn default_decider() -> String {
    "operator".to_string()
}

/// Decide a pending approval request.
async fn decide_approval(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(request_id): Path<String>,
    Json(body): Json<ApprovalDecideRequest>,
) -> Response {
    let owner = owner_of(&principal);
    let _guard = APPROVAL_DOCUMENT_LOCK.lock().await;
    let mut approvals = match read_approvals(&state, &owner).await {
        Ok(approvals) => approvals,
        Err(error) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let Some(row) = approvals
        .iter_mut()
        .find(|row| row.request_id == request_id)
    else {
        return crate::api_error(
            StatusCode::NOT_FOUND,
            "Approval request not found or already decided.",
        );
    };
    if row.status != "pending" {
        // A decided request cannot be decided twice: the second answer would silently
        // rewrite a decision somebody already acted on.
        return crate::api_error(
            StatusCode::NOT_FOUND,
            "Approval request not found or already decided.",
        );
    }
    row.status = if body.approved {
        "approved".to_string()
    } else {
        "rejected".to_string()
    };
    row.decided_by = Some(body.decided_by);
    let decided = row.clone();
    if let Err(error) = write_approvals(&state, &owner, &approvals).await {
        return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error);
    }
    Json(decided).into_response()
}

/// A short random identifier.
fn short_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..10].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(id: &str, pattern: &str, auto: &str) -> PolicyRow {
        PolicyRow {
            policy_id: id.to_string(),
            action_pattern: pattern.to_string(),
            actor: "*".to_string(),
            project_id: "*".to_string(),
            auto: auto.to_string(),
            note: String::new(),
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
        }
    }

    #[test]
    fn the_base_table_is_fail_closed() {
        let verdict = classify("some:unknown-action", "*", "*", &[]);
        assert_eq!(verdict["verdict"], "approval");
        assert_eq!(verdict["matched_rule"], Value::Null);
    }

    #[test]
    fn destructive_actions_are_denied_without_a_policy() {
        assert_eq!(
            classify("db:drop", "*", "*", &[])["verdict"],
            "deny",
            "an irreversible action must not need its own rule to be refused"
        );
        assert_eq!(classify("secret:export", "*", "*", &[])["verdict"], "deny");
    }

    #[test]
    fn read_only_actions_are_allowed() {
        assert_eq!(classify("read:file", "*", "*", &[])["verdict"], "allow");
        assert_eq!(classify("test:cargo", "*", "*", &[])["verdict"], "allow");
    }

    #[test]
    fn an_operator_policy_is_evaluated_before_the_base_table() {
        let policies = vec![policy("pol-1", "deploy:*", "allow")];
        let verdict = classify("deploy:prod", "*", "*", &policies);
        assert_eq!(verdict["verdict"], "allow");
        assert_eq!(verdict["matched_rule"], "pol-1");
    }

    #[test]
    fn an_operator_policy_can_tighten_an_allowed_action() {
        let policies = vec![policy("pol-2", "read:*", "deny")];
        assert_eq!(
            classify("read:file", "*", "*", &policies)["verdict"],
            "deny"
        );
    }

    #[test]
    fn glob_matching_covers_stars_questions_and_classes() {
        assert!(glob_match("read:*", "read:file"));
        assert!(!glob_match("read:*", "write:file"));
        assert!(glob_match("git:push", "git:push"));
        assert!(glob_match("git:pus?", "git:push"));
        assert!(glob_match("shell:rm -rf*", "shell:rm -rf /tmp"));
        assert!(glob_match("fs:delete:[ab]*", "fs:delete:a-file"));
        assert!(!glob_match("fs:delete:[!ab]*", "fs:delete:a-file"));
        // An unterminated class is the literal character.
        assert!(glob_match("[abc", "[abc"));
        assert!(!glob_match("read:", "read:file"));
        assert!(glob_match("*", ""));
    }

    #[test]
    fn a_policy_note_becomes_the_reason_it_was_written_for() {
        let mut policies = vec![policy("pol-3", "email:send", "deny")];
        policies[0].note = "no outbound mail from this account".into();
        let verdict = classify("email:send", "*", "*", &policies);
        assert_eq!(verdict["reason"], "no outbound mail from this account");
    }
}
