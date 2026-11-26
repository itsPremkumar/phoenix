pub(crate) mod geometry;
pub(crate) use geometry::agent_message_body_count;
pub(crate) mod injected_prompt;
pub(crate) mod refinement;
pub(crate) mod render;
pub mod skill_invocation;

pub use skill_invocation::{skill_invocation_entries, SkillInvocationRow};

use injected_prompt::injected_prompt_row;
pub use injected_prompt::{InjectedPromptKind, InjectedPromptRow};

use crate::chat::{ChatEntry, StatusKind};
use crate::theme::ThemeColor;
use serde_json::Value;

pub const AGENT_MESSAGE_CUSTOM_TYPE: &str = "agent_message";
pub const HEARTBEAT_PROMPT_CUSTOM_TYPE: &str = "heartbeat_prompt";
pub const GOAL_CONTEXT_CUSTOM_TYPE: &str = "goal_context";
pub const IPYTHON_STATE_RESTORED_CUSTOM_TYPE: &str = "ipython_state_restored";
pub const PYTHON_SKILLS_UNAVAILABLE_CUSTOM_TYPE: &str = "python_skills_unavailable";
pub const RLM_CHILD_FAILURE_CUSTOM_TYPE: &str = "rlm_child_failure";
pub const RLM_CHILD_TERMINAL_NOTICE_CUSTOM_TYPE: &str = "rlm_child_terminal_notice";
pub const ASYNC_BASH_COMPLETION_CUSTOM_TYPE: &str = "async_bash_completion";
pub const COMPACTION_OUTCOME_CUSTOM_TYPE: &str = "compaction_outcome";
pub const REFINEMENT_OUTCOME_CUSTOM_TYPE: &str = "refinement_outcome";
pub const PROVIDER_RETRY_OUTCOME_CUSTOM_TYPE: &str = "provider_retry_outcome";
pub const MODEL_PROMPT_ERROR_CUSTOM_TYPE: &str = "model_prompt_error";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMessageDirection {
    Received,
    Sent,
    Queued,
}

pub(crate) const AGENT_MESSAGE_LABEL: &str = "Agent message";

#[derive(Debug, Clone, PartialEq)]
pub struct AgentMessageRow {
    pub direction: AgentMessageDirection,
    pub counterpart: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShellCompletionRow {
    pub pid: Option<i64>,
    pub exit_code: Option<i64>,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RefinementOutcomeRow {
    pub header: String,
    pub summary: String,
    pub meta: String,
    pub edits: Vec<RefinementEditRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RefinementEditRow {
    pub label: Vec<LabelPart>,
    pub reason: Option<String>,
    pub fields: Vec<EditField>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LabelPart {
    pub text: String,
    pub color: Option<ThemeColor>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditField {
    pub label: String,
    pub value: Vec<String>,
    pub change: Option<(Vec<String>, Vec<String>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CustomPanelRow {
    pub custom_type: String,
    pub content: String,
}

pub fn custom_message_entries(message: &Value) -> Vec<ChatEntry> {
    use phoenix_agent_types::slash_commands::{
        SESSION_SLASH_COMMAND_CUSTOM_TYPE, SESSION_SLASH_COMMAND_RESULT_CUSTOM_TYPE,
    };
    let custom_type = message
        .get("customType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let display = message
        .get("display")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if !display {
        return Vec::new();
    }
    let content = crate::snapshot::message_text(message);
    let details = message.get("details").unwrap_or(&Value::Null);
    match custom_type {
        SESSION_SLASH_COMMAND_CUSTOM_TYPE | SESSION_SLASH_COMMAND_RESULT_CUSTOM_TYPE => {
            slash_row_entries(message, custom_type, &content, details)
        }
        COMPACTION_OUTCOME_CUSTOM_TYPE => vec![compaction_outcome_entry(message, details)],
        PROVIDER_RETRY_OUTCOME_CUSTOM_TYPE => {
            vec![ChatEntry::Status {
                text: content,
                kind: if details.get("success").and_then(Value::as_bool) == Some(true) {
                    crate::chat::StatusKind::Info
                } else {
                    crate::chat::StatusKind::Error
                },
            }]
        }
        MODEL_PROMPT_ERROR_CUSTOM_TYPE => vec![ChatEntry::Status {
            text: content,
            kind: crate::chat::StatusKind::Warning,
        }],
        REFINEMENT_OUTCOME_CUSTOM_TYPE => refinement::refinement_outcome_entries(message, details),
        AGENT_MESSAGE_CUSTOM_TYPE => agent_message_entry(details).map_or_else(
            || vec![generic_panel_entry(custom_type, message)],
            |entry| vec![entry],
        ),
        ASYNC_BASH_COMPLETION_CUSTOM_TYPE => vec![ChatEntry::ShellCompletion(Box::new(
            shell_completion_row(message, details),
        ))],
        HEARTBEAT_PROMPT_CUSTOM_TYPE
        | GOAL_CONTEXT_CUSTOM_TYPE
        | IPYTHON_STATE_RESTORED_CUSTOM_TYPE
        | PYTHON_SKILLS_UNAVAILABLE_CUSTOM_TYPE => {
            vec![ChatEntry::InjectedPrompt(Box::new(injected_prompt_row(
                custom_type,
                message,
                details,
            )))]
        }
        RLM_CHILD_FAILURE_CUSTOM_TYPE | RLM_CHILD_TERMINAL_NOTICE_CUSTOM_TYPE => {
            vec![ChatEntry::AgentMessage(Box::new(rlm_child_status_row(
                message, details,
            )))]
        }
        _ => vec![generic_panel_entry(custom_type, message)],
    }
}

fn generic_panel_entry(custom_type: &str, message: &Value) -> ChatEntry {
    ChatEntry::CustomPanel(Box::new(CustomPanelRow {
        custom_type: custom_type.to_string(),
        content: custom_content_text(message),
    }))
}

fn slash_row_entries(
    message: &Value,
    custom_type: &str,
    content: &str,
    details: &Value,
) -> Vec<ChatEntry> {
    use phoenix_agent_types::slash_commands::SESSION_SLASH_COMMAND_CUSTOM_TYPE;
    let is_command_row = custom_type == SESSION_SLASH_COMMAND_CUSTOM_TYPE;
    let content_is_text = match message.get("content") {
        Some(Value::String(_)) => true,
        Some(Value::Array(blocks)) => {
            blocks.len() == 1
                && matches!(
                    blocks[0].get("type").and_then(Value::as_str),
                    Some("text") | None
                )
        }
        _ => false,
    };
    let command_details_valid = details.get("command").is_some_and(|command| {
        command.get("name").is_some()
            && command.get("args").is_some()
            && command.get("text").is_some()
    });
    if !content_is_text || (is_command_row && !command_details_valid) {
        return vec![ChatEntry::User {
            text: "[Malformed session command message]".to_string(),
        }];
    }
    if is_command_row {
        vec![ChatEntry::SlashCommand {
            text: content.to_string(),
        }]
    } else {
        let kind = match details.get("severity").and_then(Value::as_str) {
            Some("error") => StatusKind::Error,
            Some("warning") => StatusKind::Warning,
            _ => StatusKind::Info,
        };
        vec![ChatEntry::Status {
            text: content.to_string(),
            kind,
        }]
    }
}

fn compaction_outcome_entry(message: &Value, details: &Value) -> ChatEntry {
    let valid = message.get("content").is_some_and(Value::is_string)
        && matches!(
            details.get("reason").and_then(Value::as_str),
            Some("threshold" | "overflow" | "requested")
        )
        && matches!(
            details.get("outcome").and_then(Value::as_str),
            Some("skipped" | "cancelled" | "failed")
        );
    if !valid {
        return ChatEntry::Status {
            text: "[Malformed compaction outcome message]".to_string(),
            kind: StatusKind::Error,
        };
    }
    let outcome = details
        .get("outcome")
        .and_then(Value::as_str)
        .unwrap_or("failed");
    ChatEntry::Status {
        text: crate::snapshot::message_text(message),
        kind: if outcome == "skipped" {
            StatusKind::Warning
        } else {
            StatusKind::Error
        },
    }
}

fn agent_message_entry(details: &Value) -> Option<ChatEntry> {
    details.get("id").and_then(Value::as_str)?;
    let message = details.get("message").and_then(Value::as_str)?;
    let from = details.get("from").unwrap_or(&Value::Null);
    let counterpart = ["sessionName", "activeSessionId", "clientId", "sessionId"]
        .iter()
        .find_map(|key| {
            from.get(*key)
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|name| !name.trim().is_empty())
        })
        .unwrap_or_else(|| "unknown".to_string());
    Some(ChatEntry::AgentMessage(Box::new(AgentMessageRow {
        direction: AgentMessageDirection::Received,
        counterpart,
        message: message.to_string(),
    })))
}

fn rlm_child_status_row(message: &Value, details: &Value) -> AgentMessageRow {
    let content = custom_content_text(message);
    AgentMessageRow {
        direction: AgentMessageDirection::Received,
        counterpart: rlm_child_session_name(details, &content),
        message: content,
    }
}

fn rlm_child_session_name(details: &Value, content: &str) -> String {
    details
        .get("sessionName")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .or_else(|| {
            content
                .split_once("child:")
                .and_then(|(_, rest)| rest.split(']').next())
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unknown".to_string())
}

fn shell_completion_row(message: &Value, details: &Value) -> ShellCompletionRow {
    let pid = details.get("pid").and_then(Value::as_i64);
    let command = details.get("command").and_then(Value::as_str);
    let exit_code = details.get("exitCode").and_then(Value::as_i64);
    let valid = details.is_object()
        && pid.is_some_and(|pid| pid > 0)
        && command.is_some()
        && exit_code.is_some();
    if valid {
        ShellCompletionRow {
            pid,
            exit_code,
            content: custom_content_text(message),
        }
    } else {
        ShellCompletionRow {
            pid: None,
            exit_code: None,
            content: match message.get("content") {
                Some(Value::String(_)) => custom_content_text(message),
                Some(value) => serde_json::to_string(value).unwrap_or_default(),
                None => String::new(),
            },
        }
    }
}

pub(crate) fn custom_content_text(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .map(|block| {
                if block.get("type").and_then(Value::as_str) == Some("text") {
                    block
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                } else {
                    "[image]".to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Line, Span};
    use serde_json::json;

    fn decoded(message: &serde_json::Value) -> Vec<ChatEntry> {
        custom_message_entries(message)
    }

    #[test]
    fn non_display_rows_render_nothing() {
        for custom_type in [
            "harness_digest",
            "refinement_notice",
            "phoenix-agent.worker_recovery",
            AGENT_MESSAGE_CUSTOM_TYPE,
        ] {
            let entries = decoded(&json!({
                "role": "custom",
                "customType": custom_type,
                "content": "kept out of the transcript",
                "display": false,
                "details": { "id": "agentmsg_1", "message": "body" },
            }));
            assert!(entries.is_empty(), "{custom_type} rendered {entries:?}");
        }
    }

    #[test]
    fn bookkeeping_types_render_the_generic_box_when_displayed() {
        for custom_type in [
            "harness_digest",
            "refinement_notice",
            "phoenix-agent.worker_recovery",
            "ipython_state",
            "thread_goal_state",
        ] {
            let entries = decoded(&json!({
                "role": "custom",
                "customType": custom_type,
                "content": "digest",
                "display": true,
            }));
            assert!(
                matches!(
                    entries.as_slice(),
                    [ChatEntry::CustomPanel(row)]
                        if row.custom_type == custom_type
                            && row.content == "digest"
                ),
                "{custom_type} rendered {entries:?}"
            );
        }
    }

    #[test]
    fn agent_message_decodes_counterpart_and_body() {
        let entries = decoded(&json!({
            "role": "custom",
            "customType": AGENT_MESSAGE_CUSTOM_TYPE,
            "content": "[agent-message from child:model-probe]\n\nready",
            "display": true,
            "details": {
                "id": "agentmsg_1",
                "message": "ready",
                "from": {
                    "sessionName": "model-probe",
                    "sessionId": "sess-1",
                    "activeSessionId": "aaa111",
                    "runtimeKind": "subagent",
                },
                "fromRelationship": "child",
            },
        }));
        let [ChatEntry::AgentMessage(row)] = entries.as_slice() else {
            panic!("agent message row: {entries:?}");
        };
        assert_eq!(row.counterpart, "model-probe");
        assert_eq!(row.message, "ready");
    }

    #[test]
    fn agent_message_counterpart_falls_back_to_ids() {
        let base = |from: serde_json::Value| {
            decoded(&json!({
                "role": "custom",
                "customType": AGENT_MESSAGE_CUSTOM_TYPE,
                "content": "[agent-message from x]\n\nhi",
                "display": true,
                "details": {
                    "id": "agentmsg_2",
                    "message": "hi",
                    "from": from,
                    "fromRelationship": "child",
                },
            }))
        };
        let entry = |entries: Vec<ChatEntry>| match entries.as_slice() {
            [ChatEntry::AgentMessage(row)] => row.counterpart.clone(),
            other => panic!("agent message row: {other:?}"),
        };
        assert_eq!(
            entry(base(
                json!({ "activeSessionId": "aaa111", "sessionId": "s1" })
            )),
            "aaa111"
        );
        assert_eq!(
            entry(base(json!({ "clientId": "client-9", "sessionId": "s1" }))),
            "client-9"
        );
        assert_eq!(entry(base(json!({ "sessionId": "s1" }))), "s1");
        assert_eq!(entry(base(json!(null))), "unknown");
        assert_eq!(
            entry(base(json!({ "sessionName": "model-probe" }))),
            "model-probe"
        );
        let entries = decoded(&json!({
            "role": "custom",
            "customType": AGENT_MESSAGE_CUSTOM_TYPE,
            "content": "[agent-message from x]",
            "display": true,
            "details": { "id": 1, "message": null },
        }));
        assert!(matches!(entries.as_slice(), [ChatEntry::CustomPanel(_)]));
    }

    #[test]
    fn injected_prompt_kinds_decode() {
        let heartbeat = decoded(&json!({
            "role": "custom",
            "customType": HEARTBEAT_PROMPT_CUSTOM_TYPE,
            "content": "[heartbeat: every 10m run#0]\n\nnudge",
            "display": true,
            "details": { "jobId": "j1", "schedule": "every 10m", "runCount": 0 },
        }));
        assert!(matches!(
            heartbeat.as_slice(),
            [ChatEntry::InjectedPrompt(boxed)]
                if matches!(boxed.kind, InjectedPromptKind::Heartbeat { ref schedule }
                    if schedule.as_deref() == Some("every 10m"))
        ));
        let goal = decoded(&json!({
            "role": "custom",
            "customType": GOAL_CONTEXT_CUSTOM_TYPE,
            "content": "[goal: continuation]",
            "display": true,
            "details": { "kind": "continuation", "objective": "ship it" },
        }));
        assert!(matches!(
            goal.as_slice(),
            [ChatEntry::InjectedPrompt(boxed)]
                if matches!(&boxed.kind,
                    InjectedPromptKind::Goal { kind, objective }
                        if kind.as_deref() == Some("continuation")
                            && objective.as_deref() == Some("ship it"))
        ));
        let restored = decoded(&json!({
            "role": "custom",
            "customType": IPYTHON_STATE_RESTORED_CUSTOM_TYPE,
            "content": "[python-state-restored]",
            "display": true,
            "details": { "restored": false },
        }));
        assert!(matches!(
            restored.as_slice(),
            [ChatEntry::InjectedPrompt(boxed)]
                if matches!(boxed.kind, InjectedPromptKind::KernelRestored { restored: false })
        ));
        let restored = decoded(&json!({
            "role": "custom",
            "customType": IPYTHON_STATE_RESTORED_CUSTOM_TYPE,
            "content": "[python-state-restored]",
            "display": true,
            "details": { "restored": true },
        }));
        assert!(matches!(
            restored.as_slice(),
            [ChatEntry::InjectedPrompt(boxed)] if boxed.body.is_none()
        ));
    }

    #[test]
    fn rlm_child_notice_rows_decode_to_the_agent_message_class() {
        let notices = [
            (
                RLM_CHILD_FAILURE_CUSTOM_TYPE,
                "[child-failed child:lane]\n\nboom",
                json!({ "childId": "sub-1", "sessionName": "lane", "error": "boom" }),
            ),
            (
                RLM_CHILD_TERMINAL_NOTICE_CUSTOM_TYPE,
                "[child-exited: no-reply child:lane]\n\nLast assistant text: done",
                json!({ "childId": "sub-2", "sessionName": "lane", "kind": "completed_without_reply" }),
            ),
            (
                RLM_CHILD_TERMINAL_NOTICE_CUSTOM_TYPE,
                "[child-exited: cancelled child:cancel-worker]\n\nDeleted by parent",
                json!({ "childId": "sub-3", "sessionName": "cancel-worker", "kind": "cancelled", "reason": "Deleted by parent" }),
            ),
        ];
        for (custom_type, content, details) in notices {
            let entries = decoded(&json!({
                "role": "custom",
                "customType": custom_type,
                "content": content,
                "display": true,
                "details": details,
            }));
            let row = match entries.as_slice() {
                [ChatEntry::AgentMessage(row)] => row,
                other => panic!("{custom_type} must decode to the agent-message class: {other:?}"),
            };
            assert_eq!(row.direction, AgentMessageDirection::Received);
            assert_eq!(row.counterpart, details["sessionName"]);
            assert_eq!(row.message, content);
            assert!(
                !matches!(
                    entries.as_slice(),
                    [ChatEntry::InjectedPrompt(_) | ChatEntry::User { .. }]
                ),
                "{custom_type} must not render as a turn-prompt/user row"
            );
        }
        let entries = decoded(&json!({
            "role": "custom",
            "customType": RLM_CHILD_FAILURE_CUSTOM_TYPE,
            "content": "[child-failed child:legacy-worker]\n\nspawn failed",
            "display": true,
            "details": serde_json::Value::Null,
        }));
        assert!(matches!(
            entries.as_slice(),
            [ChatEntry::AgentMessage(row)]
                if row.counterpart == "legacy-worker"
                    && row.message == "[child-failed child:legacy-worker]\n\nspawn failed"
        ));
    }

    #[test]
    fn python_skills_unavailable_row_decodes() {
        let unavailable = decoded(&json!({
            "role": "custom",
            "customType": PYTHON_SKILLS_UNAVAILABLE_CUSTOM_TYPE,
            "content": "[python-skills-unavailable]\n\n- websearch: No module named 'websearch'",
            "display": true,
            "details": { "skills": ["websearch", "edit"] },
        }));
        assert!(matches!(
            unavailable.as_slice(),
            [ChatEntry::InjectedPrompt(boxed)]
                if matches!(&boxed.kind,
                    InjectedPromptKind::PythonSkillsUnavailable { skills }
                        if skills == &vec!["websearch".to_string(), "edit".to_string()])
                    && boxed.body.as_deref() == Some("[python-skills-unavailable]\n\n- websearch: No module named 'websearch'")
        ));
    }

    #[test]
    fn shell_completion_decodes_details() {
        let entries = decoded(&json!({
            "role": "custom",
            "customType": ASYNC_BASH_COMPLETION_CUSTOM_TYPE,
            "content": "[bash-done pid:4371 exit:0]\n\nCommand: \"ls\"",
            "display": true,
            "details": { "pid": 4371, "command": "ls", "exitCode": 0 },
        }));
        assert!(matches!(
            entries.as_slice(),
            [ChatEntry::ShellCompletion(row)]
                if row.pid == Some(4371) && row.exit_code == Some(0)
        ));
        let entries = decoded(&json!({
            "role": "custom",
            "customType": ASYNC_BASH_COMPLETION_CUSTOM_TYPE,
            "content": [{ "type": "text", "text": "[bash-done]" }],
            "display": true,
            "details": { "pid": -1, "exitCode": 3 },
        }));
        assert!(matches!(
            entries.as_slice(),
            [ChatEntry::ShellCompletion(row)]
                if row.pid.is_none() && row.exit_code.is_none()
        ));
    }

    #[test]
    fn agent_message_accepts_empty_string_details() {
        let entries = decoded(&json!({
            "role": "custom",
            "customType": AGENT_MESSAGE_CUSTOM_TYPE,
            "content": "[agent-message from x]",
            "display": true,
            "details": { "id": "", "message": "" },
        }));
        assert!(matches!(entries.as_slice(), [ChatEntry::AgentMessage(_)]));
    }

    #[test]
    fn compaction_outcome_maps_to_status_rows() {
        let skipped = decoded(&json!({
            "role": "custom",
            "customType": COMPACTION_OUTCOME_CUSTOM_TYPE,
            "content": "Compaction skipped: below threshold",
            "display": true,
            "details": { "reason": "threshold", "outcome": "skipped" },
        }));
        assert_eq!(
            skipped,
            vec![ChatEntry::Status {
                text: "Compaction skipped: below threshold".to_string(),
                kind: StatusKind::Warning,
            }]
        );
        let failed = decoded(&json!({
            "role": "custom",
            "customType": COMPACTION_OUTCOME_CUSTOM_TYPE,
            "content": "Compaction failed",
            "display": true,
            "details": { "reason": "requested", "outcome": "failed" },
        }));
        assert_eq!(
            failed,
            vec![ChatEntry::Status {
                text: "Compaction failed".to_string(),
                kind: StatusKind::Error,
            }]
        );
        let malformed = decoded(&json!({
            "role": "custom",
            "customType": COMPACTION_OUTCOME_CUSTOM_TYPE,
            "content": "Compaction?",
            "display": true,
            "details": { "reason": "wat" },
        }));
        assert_eq!(
            malformed,
            vec![ChatEntry::Status {
                text: "[Malformed compaction outcome message]".to_string(),
                kind: StatusKind::Error,
            }]
        );
    }

    #[test]
    fn unknown_displayed_types_render_the_generic_box() {
        let entries = decoded(&json!({
            "role": "custom",
            "customType": "autonomous_status",
            "content": "[autonomous-status: on]",
            "display": true,
            "details": { "enabled": true },
        }));
        assert!(matches!(
            entries.as_slice(),
            [ChatEntry::CustomPanel(row)]
                if row.custom_type == "autonomous_status"
                    && row.content == "[autonomous-status: on]"
        ));
    }

    fn plain_rows(rows: &[Line]) -> Vec<String> {
        rows.iter()
            .map(|row| {
                row.iter()
                    .map(|span| span.content.as_str())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn expandable_bodies_hang_on_one_gutter() {
        use crate::chat::Detail;
        use crate::compaction_row::render_compaction_summary;
        let theme = crate::theme::Theme::builtin("phoenix", crate::theme::ColorMode::TrueColor);
        let gutter = Span::styled(
            crate::branch::BRANCH_GUTTER.to_string(),
            theme.fg_style(ThemeColor::Dim),
        );
        let body = "w".repeat(57);
        let head = format!(" {}{}", crate::branch::BRANCH_GUTTER, "w".repeat(56));
        let tail = format!("{}w", crate::branch::BRANCH_INDENT);
        let skill = SkillInvocationRow {
            name: "review".to_string(),
            content: body.clone(),
        };
        let goal = InjectedPromptRow {
            kind: InjectedPromptKind::Goal {
                kind: Some("continuation".to_string()),
                objective: Some("Ship.".to_string()),
            },
            body: Some(body.clone()),
        };
        let shell = ShellCompletionRow {
            pid: None,
            exit_code: Some(0),
            content: body.clone(),
        };
        let panel = CustomPanelRow {
            custom_type: "notice".to_string(),
            content: body.clone(),
        };
        let compacted = format!(" {body}");
        let cases = vec![
            (
                Some((
                    skill_invocation::render_skill_invocation(
                        &skill,
                        Detail::Overview,
                        &theme,
                        60,
                        false,
                    ),
                    vec![" [skill] review"],
                )),
                skill_invocation::render_skill_invocation(&skill, Detail::All, &theme, 60, false),
                vec![" [skill] review"],
            ),
            (
                Some((
                    injected_prompt::render_injected_prompt(&goal, Detail::Overview, &theme, 60),
                    vec!["", " Goal continuation \u{b7} Ship."],
                )),
                injected_prompt::render_injected_prompt(&goal, Detail::All, &theme, 60),
                vec!["", " Goal continuation \u{b7} Ship."],
            ),
            (
                Some((
                    render::render_shell_completion(&shell, Detail::Overview, &theme, 60, false),
                    vec![" \u{2713} Background shell command finished"],
                )),
                render::render_shell_completion(&shell, Detail::All, &theme, 60, false),
                vec![" \u{2713} Background shell command finished"],
            ),
            (
                None,
                render::render_custom_panel(&panel, &theme, 60),
                vec!["", " [notice]"],
            ),
            (
                Some((
                    render_compaction_summary(&body, 480, None, false, &theme, 60),
                    vec![" \u{25c6} Context compacted", compacted.as_str()],
                )),
                render_compaction_summary(&body, 480, None, true, &theme, 60),
                vec![" \u{25c6} Context compacted \u{b7} Compacted from 480 tokens"],
            ),
        ];
        for (collapsed, expanded, header) in cases {
            if let Some((rows, text)) = collapsed {
                assert_eq!(plain_rows(&rows), text, "{rows:?}");
            }
            let mut text = header.clone();
            text.extend([head.as_str(), tail.as_str()]);
            assert_eq!(plain_rows(&expanded), text, "{expanded:?}");
            assert_eq!(expanded[header.len()][1], gutter, "{expanded:?}");
        }
    }
}
