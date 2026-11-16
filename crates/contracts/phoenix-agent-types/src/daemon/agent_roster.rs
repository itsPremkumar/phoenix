use crate::JsonMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentRosterStatus {
    Running,
    Idle,
    Inactive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentStatusInput {
    pub resident: bool,
    pub queued_child: bool,
    pub busy: bool,
}

#[must_use]
pub fn classify_agent_status(input: AgentStatusInput) -> AgentRosterStatus {
    if input.queued_child {
        return AgentRosterStatus::Running;
    }
    if !input.resident {
        return AgentRosterStatus::Inactive;
    }
    if input.busy {
        AgentRosterStatus::Running
    } else {
        AgentRosterStatus::Idle
    }
}

#[must_use]
pub fn classify_session_roster_status(
    resident: bool,
    activity: &str,
    session_active: bool,
    queued_child: bool,
) -> AgentRosterStatus {
    classify_agent_status(AgentStatusInput {
        resident,
        queued_child,
        busy: activity == "working" || session_active,
    })
}

pub fn classify_summary_value(summary: &Value, queued_child: bool) -> AgentRosterStatus {
    let resident = summary
        .get("activeSessionId")
        .is_some_and(|id| !id.is_null() && id.as_str() != Some(""));
    let activity = summary
        .get("activity")
        .and_then(Value::as_str)
        .unwrap_or("idle");
    let session_active = summary
        .get("isSessionActive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    classify_session_roster_status(resident, activity, session_active, queued_child)
}

#[must_use]
pub fn roster_agent_id(
    session_id: &str,
    runtime_kind: &str,
    rlm_child_id: Option<&str>,
    parent_key: Option<&str>,
) -> String {
    if runtime_kind == "subagent" {
        if let Some(child_id) = rlm_child_id {
            return match parent_key {
                Some(key) if !key.is_empty() => format!("{key}#{child_id}"),
                _ => child_id.to_string(),
            };
        }
    }
    session_id.to_string()
}

pub fn roster_agent_id_for_summary(summary: &Value) -> String {
    let session_id = summary
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let runtime_kind = summary
        .get("runtimeKind")
        .and_then(Value::as_str)
        .unwrap_or("top-level");
    let child_id = summary.get("rlmChildId").and_then(Value::as_str);
    let parent_key = summary
        .get("parentSessionPath")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .or_else(|| {
            summary
                .get("parentActiveSessionId")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
        });
    roster_agent_id(session_id, runtime_kind, child_id, parent_key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionActivityOptions {
    pub heartbeat_label: String,
    pub idle_label: String,
}

pub fn session_activity_detail(summary: &Value, options: &SessionActivityOptions) -> String {
    let str_field = |name: &str| summary.get(name).and_then(Value::as_str);
    let active = |name: &str| summary.get(name).and_then(Value::as_bool) == Some(true);
    if let Some(worker_state) = str_field("workerState") {
        if str_field("statusLabel").is_none() && worker_state != "ready" {
            return worker_state.to_string();
        }
    }
    if summary
        .get("isCompacting")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return "compacting".to_string();
    }
    if summary
        .get("isStreaming")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return if active("isRunningTools") {
            "running tools"
        } else {
            "thinking"
        }
        .to_string();
    }
    if active("isRunningTools") {
        return "running tools".to_string();
    }
    if active("isBashRunning") {
        return "running bash".to_string();
    }
    if active("hasRunningSubagents") {
        return "subagents running".to_string();
    }
    if str_field("lifecycle") == Some("archived") {
        return "archived".to_string();
    }
    if summary
        .get("hasActiveHeartbeat")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return options.heartbeat_label.clone();
    }
    if str_field("runtimeKind") == Some("subagent") && active("repliedSinceTask") {
        return "replied".to_string();
    }
    if str_field("activity") == Some("working") {
        return "working".to_string();
    }
    if str_field("taskState") == Some("error") {
        return "error".to_string();
    }
    if str_field("taskState") == Some("completed") {
        return "completed".to_string();
    }
    options.idle_label.clone()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRosterEntry {
    pub agent_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued_child: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seeded_cwd: Option<bool>,
    pub summary: Value,
    pub status: AgentRosterStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_heard_from_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<String>,
    #[serde(flatten)]
    pub rest: JsonMap,
}

#[must_use]
pub fn slim_roster_summary(summary: Value) -> Value {
    let mut summary = summary;
    if let Value::Object(map) = &mut summary {
        map.remove("streamingMessage");
        map.remove("sessionActions");
        map.remove("diagnostics");
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_formula_matches_ts() {
        use AgentRosterStatus::*;
        let input = |resident, queued_child, busy| AgentStatusInput {
            resident,
            queued_child,
            busy,
        };
        assert_eq!(classify_agent_status(input(false, false, false)), Inactive);
        assert_eq!(classify_agent_status(input(false, true, false)), Running);
        assert_eq!(classify_agent_status(input(true, false, false)), Idle);
        assert_eq!(classify_agent_status(input(true, false, true)), Running);
        assert_eq!(classify_agent_status(input(true, true, false)), Running);
    }

    #[test]
    fn session_classification_reads_activity_and_active_turn() {
        let summary = json!({ "activeSessionId": "a1", "activity": "working" });
        assert_eq!(
            classify_summary_value(&summary, false),
            AgentRosterStatus::Running
        );
        let summary = json!({ "activeSessionId": "a1", "activity": "idle" });
        assert_eq!(
            classify_summary_value(&summary, false),
            AgentRosterStatus::Idle
        );
        let summary =
            json!({ "activeSessionId": "a1", "activity": "idle", "isSessionActive": true });
        assert_eq!(
            classify_summary_value(&summary, false),
            AgentRosterStatus::Running
        );
        let summary = json!({
            "activeSessionId": "a1",
            "activity": "working",
            "isSessionActive": false,
            "hasRunningSubagents": true,
        });
        assert_eq!(
            classify_summary_value(&summary, false),
            AgentRosterStatus::Running
        );
        let summary = json!({ "activity": "working" });
        assert_eq!(
            classify_summary_value(&summary, false),
            AgentRosterStatus::Inactive
        );
    }

    #[test]
    fn agent_ids_qualify_children_by_parent_key() {
        assert_eq!(roster_agent_id("s1", "top-level", None, None), "s1");
        assert_eq!(
            roster_agent_id("s2", "subagent", Some("7"), Some("/x/sess.jsonl")),
            "/x/sess.jsonl#7"
        );
        assert_eq!(
            roster_agent_id("s2", "subagent", Some("7"), Some("a1")),
            "a1#7"
        );
        assert_eq!(roster_agent_id("s2", "subagent", Some("7"), None), "7");
    }

    #[test]
    fn agent_id_from_summary_wire_form() {
        let summary = json!({
            "sessionId": "s2",
            "runtimeKind": "subagent",
            "rlmChildId": "7",
            "parentActiveSessionId": "a1",
        });
        assert_eq!(roster_agent_id_for_summary(&summary), "a1#7");
        let summary = json!({
            "sessionId": "s2",
            "runtimeKind": "subagent",
            "rlmChildId": "7",
            "parentSessionPath": "/x/sess.jsonl",
            "parentActiveSessionId": "a1",
        });
        assert_eq!(roster_agent_id_for_summary(&summary), "/x/sess.jsonl#7");
    }

    fn activity_summary(overrides: Value) -> Value {
        let mut summary = json!({
            "id": "s",
            "lifecycle": "live",
            "activity": "idle",
            "isStreaming": false,
            "isCompacting": false,
        });
        match (&mut summary, overrides) {
            (Value::Object(base), Value::Object(over)) => {
                for (key, value) in over {
                    base.insert(key, value);
                }
            }
            _ => panic!("summary fixtures must be objects"),
        }
        summary
    }

    #[test]
    fn activity_detail_branches_match_the_shared_wording() {
        let options = SessionActivityOptions {
            heartbeat_label: "heartbeat".to_string(),
            idle_label: String::new(),
        };
        let detail =
            |overrides: Value| session_activity_detail(&activity_summary(overrides), &options);
        assert_eq!(
            detail(json!({ "activity": "working", "isStreaming": true, "isRunningTools": true })),
            "running tools"
        );
        assert_eq!(
            detail(json!({ "activity": "working", "isStreaming": true })),
            "thinking"
        );
        assert_eq!(
            detail(json!({ "activity": "working", "isBashRunning": true })),
            "running bash"
        );
        assert_eq!(
            detail(json!({ "activity": "working", "isCompacting": true })),
            "compacting"
        );
        assert_eq!(
            detail(json!({ "activity": "working", "hasRunningSubagents": true })),
            "subagents running"
        );
        assert_eq!(
            detail(json!({ "activity": "working", "workerState": "starting" })),
            "starting"
        );
        assert_eq!(detail(json!({ "lifecycle": "archived" })), "archived");
        assert_eq!(
            detail(json!({ "runtimeKind": "subagent", "repliedSinceTask": true })),
            "replied"
        );
        assert_eq!(detail(json!({ "activity": "working" })), "working");
        assert_eq!(detail(json!({ "taskState": "error" })), "error");
        assert_eq!(detail(json!({ "taskState": "completed" })), "completed");
        assert_eq!(detail(json!({})), "");
    }

    #[test]
    fn activity_detail_labels_carry_the_surface_options() {
        let view = SessionActivityOptions {
            heartbeat_label: "heartbeat \u{b7} next 3m".to_string(),
            idle_label: "needs input".to_string(),
        };
        assert_eq!(
            session_activity_detail(
                &activity_summary(json!({ "hasActiveHeartbeat": true })),
                &view
            ),
            "heartbeat \u{b7} next 3m"
        );
        assert_eq!(
            session_activity_detail(&activity_summary(json!({})), &view),
            "needs input"
        );
        let table = SessionActivityOptions {
            heartbeat_label: "heartbeat".to_string(),
            idle_label: String::new(),
        };
        assert_eq!(
            session_activity_detail(
                &activity_summary(json!({ "hasActiveHeartbeat": true })),
                &table
            ),
            "heartbeat"
        );
        assert_eq!(
            session_activity_detail(&activity_summary(json!({})), &table),
            ""
        );
    }

    #[test]
    fn activity_detail_worker_state_waits_for_no_ledger_mark() {
        let options = SessionActivityOptions {
            heartbeat_label: "heartbeat".to_string(),
            idle_label: String::new(),
        };
        assert_eq!(
            session_activity_detail(
                &activity_summary(json!({ "workerState": "ready" })),
                &options
            ),
            ""
        );
        assert_eq!(
            session_activity_detail(
                &activity_summary(
                    json!({ "statusLabel": "queued", "workerState": "starting", "activity": "working" })
                ),
                &options,
            ),
            "working"
        );
        assert_eq!(
            session_activity_detail(
                &activity_summary(json!({ "workerState": "recovering" })),
                &options
            ),
            "recovering"
        );
    }

    #[test]
    fn entry_round_trips_the_wire_shape() {
        let entry = AgentRosterEntry {
            agent_id: "s1".to_string(),
            queued_child: None,
            seeded_cwd: None,
            summary: json!({ "sessionId": "s1" }),
            status: AgentRosterStatus::Idle,
            status_label: None,
            last_heard_from_at: None,
            worker_id: Some("w1".to_string()),
            rest: JsonMap::default(),
        };
        let value = serde_json::to_value(&entry).unwrap();
        assert_eq!(value["agentId"], "s1");
        assert_eq!(value["status"], "idle");
        assert_eq!(value["workerId"], "w1");
        let back: AgentRosterEntry = serde_json::from_value(value).unwrap();
        assert_eq!(back, entry);
    }

    #[test]
    fn slim_summary_drops_view_only_fields() {
        let summary = json!({
            "sessionId": "s1",
            "streamingMessage": { "role": "assistant" },
            "sessionActions": { "queuedCount": 0 },
            "diagnostics": [],
        });
        let slim = slim_roster_summary(summary);
        assert_eq!(slim["sessionId"], "s1");
        assert!(slim.get("streamingMessage").is_none());
        assert!(slim.get("sessionActions").is_none());
        assert!(slim.get("diagnostics").is_none());
    }
}
