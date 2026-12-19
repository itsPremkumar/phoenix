use crate::chat::{AssistantMessage, ChatEntry, MessageBlock, ToolCallCard, ToolResultView};
use phoenix_agent_types::daemon::{DaemonEventCursor, DaemonReplayInfo, DaemonReplayStatus};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

/// The daemon's answer to an attach command.
///
/// Aligned with the `SessionAttached` outbound contract: `state` and
/// `messages` are the top-level transcript fields, the nested `snapshot` is
/// optional, and there is no `client` field.
#[derive(Debug, Clone)]
pub struct AttachData {
    pub active_session_id: String,
    /// Canonical snapshot view. When the daemon sends no nested `snapshot`,
    /// this is synthesized from the top-level `state`/`messages`.
    pub snapshot: Value,
    /// What the daemon managed to replay before this attach. A non-complete
    /// status means the transcript may have gaps.
    pub replay: Option<DaemonReplayInfo>,
    pub last_event_sequence: Option<u64>,
    pub last_event_cursor: Option<DaemonEventCursor>,
}

impl AttachData {
    /// A warning when the replay before the attach was not complete.
    #[must_use]
    pub fn replay_gap_notice(&self) -> Option<String> {
        replay_gap_notice(self.replay.as_ref())
    }
}

/// The wire shape: the contract fields plus the legacy nested snapshot.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttachDataWire {
    active_session_id: String,
    #[serde(default)]
    state: Value,
    #[serde(default)]
    messages: Vec<Value>,
    #[serde(default)]
    snapshot: Option<Value>,
    #[serde(default)]
    replay: Option<DaemonReplayInfo>,
    #[serde(default)]
    last_event_sequence: Option<u64>,
    #[serde(default)]
    last_event_cursor: Option<DaemonEventCursor>,
    /// Contract fields flattened into `rest` (historyBeforeEntryId,
    /// lastUserPromptMs, ...) are preserved for the snapshot readers.
    #[serde(flatten)]
    rest: serde_json::Map<String, Value>,
}

/// Disclose a partial or unavailable event replay instead of presenting the
/// transcript as complete history.
#[must_use]
pub fn replay_gap_notice(replay: Option<&DaemonReplayInfo>) -> Option<String> {
    let replay = replay?;
    let from = replay
        .from_sequence
        .or_else(|| replay.from_cursor.as_ref().map(|cursor| cursor.sequence));
    let span = from.map_or_else(
        || format!("through event {}", replay.to_sequence),
        |from| format!("events {from}\u{2013}{}", replay.to_sequence),
    );
    let reason = replay.reason.as_deref().unwrap_or_default();
    let reason = if reason.is_empty() {
        String::new()
    } else {
        format!(" ({reason})")
    };
    match replay.status {
        DaemonReplayStatus::Complete => None,
        DaemonReplayStatus::Partial => Some(format!(
            "\u{26a0} Event replay was partial ({span}){reason}: some earlier events are missing from this transcript."
        )),
        DaemonReplayStatus::Unavailable => Some(format!(
            "\u{26a0} Event replay was unavailable ({span}){reason}: this transcript may be incomplete."
        )),
    }
}

#[derive(Debug, Clone, Default)]
pub struct Reconstructed {
    pub chat: Vec<ChatEntry>,
    pub model_id: Option<String>,
    pub model_provider: Option<String>,
    pub thinking_suffix: Option<String>,
    pub context_usage: Option<crate::chrome::ContextUsage>,
    pub session_name: Option<String>,
    pub session_id: String,
    pub event_generation: String,
    pub goal: Option<phoenix_agent_types::goal::GoalState>,
    pub last_event_sequence: u64,
    pub cursor_present: bool,
    pub queued: crate::queued::QueuedMessages,
    pub last_user_prompt_ms: Option<u64>,
    pub service_tier: Option<String>,
    pub model_fallback_message: Option<String>,
    pub history_before_entry_id: Option<String>,
    pub(crate) backfill_seam: BackfillSeam,
}

impl Reconstructed {
    pub fn push_message(&mut self, message: &Value) {
        if let Some(result) = tool_result_message_view(message) {
            if let Some(view) = apply_tool_result(&mut self.chat, result) {
                self.chat
                    .push(ChatEntry::Tool(Box::new(crate::chat::ToolCallCard {
                        id: view.id,
                        name: view.name,
                        args: serde_json::Value::Null,
                        started: true,
                        result: Some(view.view),
                        ..Default::default()
                    })));
            }
            return;
        }
        self.chat.extend(message_value_to_entries(message));
    }
}

struct ToolResultReplay {
    tool_call_id: String,
    tool_name: String,
    view: crate::chat::ToolResultView,
}

fn tool_result_message_view(message: &Value) -> Option<ToolResultReplay> {
    if message.get("role").and_then(Value::as_str) != Some("toolResult") {
        return None;
    }
    Some(ToolResultReplay {
        tool_call_id: message
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        tool_name: message
            .get("toolName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        view: crate::chat::ToolResultView {
            content: message
                .get("content")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            details: message.get("details").cloned().unwrap_or(Value::Null),
            is_error: message
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        },
    })
}

fn apply_tool_result(chat: &mut [ChatEntry], result: ToolResultReplay) -> Option<OrphanResult> {
    let ToolResultReplay {
        tool_call_id,
        tool_name,
        view,
    } = result;
    for entry in chat.iter_mut() {
        if let ChatEntry::Tool(card) = entry {
            if card.id == tool_call_id && card.result.is_none() {
                card.started = true;
                let now = std::time::Instant::now();
                card.started_at = Some(now);
                card.ended_at = Some(now);
                card.result = Some(view);
                card.result_partial = false;
                return None;
            }
        }
    }
    Some(OrphanResult {
        id: tool_call_id,
        name: tool_name,
        view,
    })
}

struct OrphanResult {
    id: String,
    name: String,
    view: crate::chat::ToolResultView,
}

#[must_use]
pub fn transcript_to_entries(messages: &[Value]) -> Vec<ChatEntry> {
    transcript_with_backfill_seam(messages).0
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) enum BackfillSeam {
    #[default]
    Preserve,
    RetryOutcome,
}

pub(crate) fn transcript_with_backfill_seam(messages: &[Value]) -> (Vec<ChatEntry>, BackfillSeam) {
    let mut seam = BackfillSeam::Preserve;
    let mut chat: Vec<ChatEntry> = Vec::new();
    let mut card_index: HashMap<String, Vec<usize>> = HashMap::new();
    for message in messages {
        if let Some(result) = tool_result_message_view(message) {
            let tool_call_id = result.tool_call_id.clone();
            if let Some(result) = settle_last_pending(
                &mut chat,
                card_index.get(&tool_call_id).map(Vec::as_slice),
                result,
            ) {
                chat.push(orphan_card(result));
            }
            continue;
        }
        if message.get("role").and_then(Value::as_str) == Some("custom")
            && message.get("customType").and_then(Value::as_str)
                == Some(crate::custom_message::PROVIDER_RETRY_OUTCOME_CUSTOM_TYPE)
        {
            pop_superseded_attempts(&mut chat);
            if chat.is_empty() {
                seam = BackfillSeam::RetryOutcome;
            }
        }
        let first_new = chat.len();
        chat.extend(message_value_to_entries(message));
        for (offset, entry) in chat[first_new..].iter().enumerate() {
            if let ChatEntry::Tool(card) = entry {
                card_index
                    .entry(card.id.clone())
                    .or_default()
                    .push(first_new + offset);
            }
        }
    }
    (chat, seam)
}

fn settle_last_pending(
    chat: &mut [ChatEntry],
    indices: Option<&[usize]>,
    result: ToolResultReplay,
) -> Option<ToolResultReplay> {
    let Some(indices) = indices else {
        return Some(result);
    };
    let pending = indices.iter().rev().copied().find(
        |&index| matches!(chat.get(index), Some(ChatEntry::Tool(card)) if card.result.is_none()),
    );
    let Some(index) = pending else {
        return Some(result);
    };
    let ToolResultReplay {
        tool_call_id: _,
        tool_name: _,
        view,
    } = result;
    if let Some(ChatEntry::Tool(card)) = chat.get_mut(index) {
        card.started = true;
        let now = std::time::Instant::now();
        card.started_at = Some(now);
        card.ended_at = Some(now);
        card.result = Some(view);
        card.result_partial = false;
    }
    None
}

fn orphan_card(result: ToolResultReplay) -> ChatEntry {
    let ToolResultReplay {
        tool_call_id,
        tool_name,
        view,
    } = result;
    ChatEntry::Tool(Box::new(crate::chat::ToolCallCard {
        id: tool_call_id,
        name: tool_name,
        args: serde_json::Value::Null,
        started: true,
        result: Some(view),
        ..Default::default()
    }))
}

fn pop_superseded_attempts(chat: &mut Vec<ChatEntry>) {
    while chat.last().is_some_and(is_superseded_attempt_row) {
        chat.pop();
    }
}

pub(crate) fn superseded_by_seam(head: &[ChatEntry], seam: BackfillSeam) -> usize {
    match seam {
        BackfillSeam::Preserve => 0,
        BackfillSeam::RetryOutcome => head
            .iter()
            .rev()
            .take_while(|entry| is_superseded_attempt_row(entry))
            .count(),
    }
}

pub(crate) fn join_backfilled_entries(head: &mut Vec<ChatEntry>, seam: BackfillSeam) {
    head.truncate(head.len() - superseded_by_seam(head, seam));
}

pub fn reconstruct(attach: &AttachData) -> Reconstructed {
    let snapshot = &attach.snapshot;
    let (messages, backfill_seam) = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .map(|messages| transcript_with_backfill_seam(messages))
        .unwrap_or_default();
    let state = snapshot.get("state");
    let (model_id, model_provider) = state
        .and_then(|state| state.get("model"))
        .and_then(model_identity_value)
        .map_or((None, None), |(id, provider)| (Some(id), provider));
    let thinking_suffix = state.and_then(crate::chrome::tray_thinking_suffix);
    let context_usage = state
        .and_then(|state| state.get("contextUsage"))
        .and_then(crate::chrome::ContextUsage::from_wire);
    let session_name = state
        .and_then(|state| state.get("sessionName"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let session_id = state
        .and_then(|state| state.get("sessionId"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let snapshot_sequence = snapshot.get("lastEventSequence").and_then(Value::as_u64);
    let last_event_sequence = snapshot_sequence
        .or(attach.last_event_sequence)
        .unwrap_or_default();
    let event_generation = attach
        .last_event_cursor
        .as_ref()
        .map(|cursor| cursor.generation.clone())
        .or_else(|| {
            snapshot
                .get("lastEventCursor")
                .and_then(|cursor| cursor.get("generation"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    let cursor_present = (snapshot_sequence.is_some() || attach.last_event_sequence.is_some())
        && !event_generation.is_empty()
        && !session_id.is_empty();
    let goal = state.and_then(|state| state.get("goal")).and_then(|goal| {
        serde_json::from_value::<phoenix_agent_types::goal::GoalState>(goal.clone()).ok()
    });
    let actions = state.and_then(|state| state.get("sessionActions")).cloned();
    let queued = crate::queued::QueuedMessages {
        steering: actions
            .as_ref()
            .map(|a| queue_lane(a, "steering"))
            .unwrap_or_default(),
        follow_ups: actions
            .as_ref()
            .map(|a| queue_lane(a, "followUps"))
            .unwrap_or_default(),
        starting: actions.as_ref().and_then(starting_from_actions),
        rlm_child_status: actions
            .as_ref()
            .map(|actions| queue_lane_indices(actions, "rlmChildStatus"))
            .unwrap_or_default(),
        injected_prompts: actions
            .as_ref()
            .map(|actions| queue_lane_indices(actions, "injectedPrompts"))
            .unwrap_or_default(),
    };

    let service_tier = state
        .and_then(|state| state.get("serviceTier"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let model_fallback_message = snapshot
        .get("summary")
        .and_then(|summary| summary.get("modelFallbackMessage"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let history_before_entry_id = snapshot
        .get("historyBeforeEntryId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let last_user_prompt_ms = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .and_then(|messages| {
            messages.iter().rev().find_map(|message| {
                (message.get("role").and_then(Value::as_str) == Some("user"))
                    .then(|| message_timestamp_ms(message))
                    .flatten()
            })
        })
        .or_else(|| {
            history_before_entry_id
                .as_ref()
                .and_then(|_| snapshot.get("lastUserPromptMs").and_then(Value::as_u64))
        });
    Reconstructed {
        chat: messages,
        model_id,
        model_provider,
        thinking_suffix,
        context_usage,
        session_name,
        session_id,
        event_generation,
        goal,
        last_event_sequence,
        cursor_present,
        queued,
        service_tier,
        model_fallback_message,
        last_user_prompt_ms,
        history_before_entry_id,
        backfill_seam,
    }
}

fn message_timestamp_ms(message: &Value) -> Option<u64> {
    match message.get("timestamp") {
        Some(Value::Number(number)) => number.as_u64().or_else(|| {
            number
                .as_f64()
                .filter(|value| value.is_finite())
                .map(|value| value.max(0.0) as u64)
        }),
        Some(Value::String(iso)) => phoenix_agent_types::incident::timestamp_to_ms(iso)
            .filter(|ms| *ms > 0)
            .map(|ms| ms as u64),
        _ => None,
    }
}

fn starting_from_actions(actions: &Value) -> Option<String> {
    let active = actions.get("active")?;
    let is_preparing_turn = active.get("kind").and_then(Value::as_str) == Some("turn")
        && active.get("phase").and_then(Value::as_str) == Some("preparing");
    is_preparing_turn.then(|| {
        active
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    })
}

fn queue_lane_indices(actions: &Value, rider: &str) -> crate::queued::QueueLaneIndices {
    let indices = |lane: &str| {
        actions
            .get(rider)
            .and_then(|rider| rider.get(lane))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_u64)
                    .map(|index| index as usize)
                    .collect::<Vec<usize>>()
            })
            .unwrap_or_default()
    };
    crate::queued::QueueLaneIndices {
        steering: indices("steering"),
        follow_up: indices("followUp"),
    }
}

fn queue_lane(actions: &Value, key: &str) -> Vec<String> {
    actions
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn model_identity_value(model: &Value) -> Option<(String, Option<String>)> {
    match model {
        Value::String(label) => Some((label.clone(), None)),
        Value::Object(map) => {
            let id = map.get("id").and_then(Value::as_str)?;
            let provider = map
                .get("provider")
                .and_then(Value::as_str)
                .map(str::to_string);
            Some((id.to_string(), provider))
        }
        _ => None,
    }
}

pub fn attach_data_from_response(data: Value) -> anyhow::Result<AttachData> {
    let wire: AttachDataWire = serde_json::from_value(data).map_err(|error| {
        anyhow::anyhow!("the daemon returned an unrecognizable attach result: {error}")
    })?;
    let snapshot = canonical_snapshot(wire.snapshot, wire.state, wire.messages, wire.rest);
    Ok(AttachData {
        active_session_id: wire.active_session_id,
        snapshot,
        replay: wire.replay,
        last_event_sequence: wire.last_event_sequence,
        last_event_cursor: wire.last_event_cursor,
    })
}

/// Prefer the daemon's nested snapshot but never lose the contract's
/// top-level state/messages (or other flattened fields) when the snapshot
/// omits them.
fn canonical_snapshot(
    snapshot: Option<Value>,
    state: Value,
    messages: Vec<Value>,
    rest: serde_json::Map<String, Value>,
) -> Value {
    let mut object = match snapshot {
        Some(Value::Object(object)) => object,
        Some(scalar) => {
            // A non-object snapshot carries nothing readable; keep it under a
            // key so the caller can still see what arrived.
            let mut object = serde_json::Map::new();
            object.insert("snapshot".to_string(), scalar);
            object
        }
        None => serde_json::Map::new(),
    };
    for (key, value) in rest {
        object.entry(key).or_insert(value);
    }
    let state_missing = object.get("state").is_none_or(Value::is_null);
    if state_missing && !state.is_null() {
        object.insert("state".to_string(), state);
    }
    let messages_missing = object
        .get("messages")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty);
    if messages_missing && !messages.is_empty() {
        object.insert("messages".to_string(), Value::Array(messages));
    }
    Value::Object(object)
}

pub use decoder::{
    custom_message_entries, event_to_update, message_text, message_value_to_entries,
    user_display_text, working_message_from_update, RetryStartReason, TurnUpdate,
};
mod decoder;

pub use tool_fold::{
    apply_streamed_tool_card, apply_tool_execution_start, assistant_error_row,
    assistant_message_parts, assistant_value_to_entries, is_superseded_attempt_row,
    settle_pending_tool_cards, AssistantErrorRow,
};
mod tool_fold;

#[cfg(test)]
mod tests;
