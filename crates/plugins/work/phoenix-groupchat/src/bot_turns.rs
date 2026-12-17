//! Durable bot turns for group rooms.
//!
//! A room mention does not run a model inside the HTTP request. The room route
//! writes one durable turn record per targeted bot into the shared
//! capability-ledger collection ([`GROUP_RUN_COLLECTION`]); the host's managed
//! runner claims a record, executes the turn with the bot's own identity and
//! posts the answer back through the real reply admission
//! (`plugin.bot_reply.admission.v1:`).
//!
//! This module owns the decisions: which bots a room message targets, whether
//! a turn may run (room mode, bot pause state), the durable record shape and
//! the prompt. The host only wires the concrete runner and storage.

use serde_json::{json, Value};

use phoenix_core::BotState;

/// Capability-ledger collection that carries queued group work, including
/// bot turns. Shared with the host's managed runner.
pub const GROUP_RUN_COLLECTION: &str = "group_run";

/// Discriminator that marks a ledger record as one room bot turn.
pub const BOT_TURN_KIND: &str = "bot_turn";

/// How many bots may answer one room message when the room policy is silent.
pub const DEFAULT_MAX_CONCURRENT_SPEAKERS: usize = 3;

/// Hard ceiling for a policy-supplied speaker count. A room policy is operator
/// input; an absurd value must not fan a single message out to every member.
pub const MAX_CONCURRENT_SPEAKERS: usize = 8;

/// Room mode that governs turn dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomTurnMode {
    Mention,
    Moderated,
    Quorum,
    Parallel,
    RoundRobin,
    Broadcast,
    /// A mode string the plugin does not know. Treated conservatively: no
    /// automatic turns are spent on a misconfigured room.
    Unknown,
}

impl RoomTurnMode {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "mention" => Self::Mention,
            "moderated" => Self::Moderated,
            "quorum" => Self::Quorum,
            "parallel" => Self::Parallel,
            "round_robin" => Self::RoundRobin,
            "broadcast" => Self::Broadcast,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mention => "mention",
            Self::Moderated => "moderated",
            Self::Quorum => "quorum",
            Self::Parallel => "parallel",
            Self::RoundRobin => "round_robin",
            Self::Broadcast => "broadcast",
            Self::Unknown => "unknown",
        }
    }
}

/// Why a message produced no bot turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnSuppression {
    /// Only an operator/user message may spawn bot turns; a bot must not
    /// trigger another bot (that would be an unbounded loop).
    NonHumanSender,
    /// The message asked for silence (`[SILENT]` / `NO_REPLY`).
    SilenceRequested,
    /// This slice dispatches only mention-mode rooms.
    NotMentionMode,
    /// No `@handle` resolved to an active member.
    NoMention,
}

impl TurnSuppression {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NonHumanSender => "sender is not a human operator",
            Self::SilenceRequested => "the message requested silence",
            Self::NotMentionMode => "the room mode does not dispatch mention turns",
            Self::NoMention => "no mention resolved to an active member",
        }
    }
}

/// The dispatch decision for one room message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnPlan {
    pub mode: RoomTurnMode,
    /// Canonical member names, in mention order, capped by the room policy.
    pub targets: Vec<String>,
    pub suppressed: Option<TurnSuppression>,
}

impl TurnPlan {
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// Why a particular bot was not targeted, for the durable record.
    pub fn skip_reason(&self, bot: &str) -> String {
        if self.suppressed == Some(TurnSuppression::NotMentionMode) {
            return format!(
                "the room mode `{}` does not dispatch mention turns",
                self.mode.as_str()
            );
        }
        if let Some(suppression) = self.suppressed {
            return suppression.as_str().to_string();
        }
        format!(
            "@{bot} is outside the {} speaker(s) allowed for this message",
            self.targets.len()
        )
    }
}

/// Effective room mode: the plugin policy first, then the room API's
/// announcement mode, then mention as the historical default.
pub fn room_turn_mode(policy: &str) -> RoomTurnMode {
    let value = parse_policy(policy);
    if let Some(mode) = value
        .pointer("/phoenix_group_chat/mode")
        .and_then(Value::as_str)
    {
        return RoomTurnMode::parse(mode).unwrap_or(RoomTurnMode::Unknown);
    }
    if value.get("mode").and_then(Value::as_str) == Some("broadcast") {
        return RoomTurnMode::Broadcast;
    }
    RoomTurnMode::Mention
}

/// Speaker cap for one source message: plugin policy, then top-level policy,
/// then [`DEFAULT_MAX_CONCURRENT_SPEAKERS`], always clamped to a sane range.
pub fn max_concurrent_speakers(policy: &str) -> usize {
    let value = parse_policy(policy);
    value
        .pointer("/phoenix_group_chat/max_concurrent_speakers")
        .or_else(|| value.get("max_concurrent_speakers"))
        .and_then(Value::as_u64)
        .and_then(|count| usize::try_from(count).ok())
        .unwrap_or(DEFAULT_MAX_CONCURRENT_SPEAKERS)
        .clamp(1, MAX_CONCURRENT_SPEAKERS)
}

fn parse_policy(policy: &str) -> Value {
    serde_json::from_str(policy).unwrap_or(Value::Null)
}

/// True for the identities the host room treats as the human operator.
pub fn is_human_sender(sender: &str) -> bool {
    matches!(
        sender.trim().to_ascii_lowercase().as_str(),
        "operator" | "user" | "human"
    )
}

/// Handles mentioned in a message, in order and deduplicated
/// case-insensitively. The handle keeps its original spelling; matching
/// against members is case-insensitive.
pub fn mentioned_handles(content: &str) -> Vec<String> {
    let mut handles: Vec<String> = Vec::new();
    for word in content.split_whitespace() {
        let Some(candidate) = word.strip_prefix('@') else {
            continue;
        };
        let clean = candidate.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
        if clean.is_empty()
            || handles
                .iter()
                .any(|handle| handle.eq_ignore_ascii_case(clean))
        {
            continue;
        }
        handles.push(clean.to_string());
    }
    handles
}

fn silence_requested(content: &str) -> bool {
    let upper = content.to_uppercase();
    upper.contains("[SILENT]") || upper.contains("NO_REPLY")
}

/// Decide which bots a message targets.
///
/// This slice dispatches mention-mode rooms only: a message with explicit
/// `@` handles that resolve to active members. A message without a mention
/// never spends tokens, even when the room's routing policy would name a
/// fallback speaker - the acknowledgement path keeps that behaviour.
pub fn plan_bot_turns(
    policy: &str,
    sender: &str,
    content: &str,
    active_members: &[String],
) -> TurnPlan {
    let mode = room_turn_mode(policy);
    let suppress = |suppressed: TurnSuppression| TurnPlan {
        mode,
        targets: Vec::new(),
        suppressed: Some(suppressed),
    };
    if !is_human_sender(sender) {
        return suppress(TurnSuppression::NonHumanSender);
    }
    if silence_requested(content) {
        return suppress(TurnSuppression::SilenceRequested);
    }
    if mode != RoomTurnMode::Mention {
        return suppress(TurnSuppression::NotMentionMode);
    }
    let mut targets = Vec::new();
    for handle in mentioned_handles(content) {
        let Some(member) = active_members
            .iter()
            .find(|member| member.eq_ignore_ascii_case(&handle))
        else {
            continue;
        };
        if targets
            .iter()
            .any(|target: &String| target.eq_ignore_ascii_case(member))
        {
            continue;
        }
        targets.push(member.clone());
    }
    if targets.is_empty() {
        return suppress(TurnSuppression::NoMention);
    }
    targets.truncate(max_concurrent_speakers(policy));
    TurnPlan {
        mode,
        targets,
        suppressed: None,
    }
}

/// One durable room bot turn, as stored in the capability ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotTurn {
    pub group_id: String,
    pub group_name: String,
    pub message_id: String,
    pub bot: String,
    /// The real reply admission (`plugin.bot_reply.admission.v1:`), never the
    /// system acknowledgement namespace.
    pub admission_key: String,
    /// Position among the message's targets; the speaker cap applies to it.
    pub rank: usize,
}

impl BotTurn {
    /// Stable ledger record id: a duplicate mention or a replayed enqueue
    /// addresses the same record.
    pub fn record_id(&self) -> String {
        format!("{}:{}", self.message_id, self.bot)
    }

    pub fn body(&self) -> Value {
        json!({
            "kind": BOT_TURN_KIND,
            "group_id": self.group_id,
            "group": self.group_name,
            "message_id": self.message_id,
            "bot": self.bot,
            "admission_key": self.admission_key,
            "rank": self.rank,
        })
    }

    /// Parse a ledger body. `Ok(None)` means the record is not a bot turn and
    /// belongs to another consumer of the collection.
    pub fn from_body(body: &Value) -> Result<Option<Self>, String> {
        if body.get("kind").and_then(Value::as_str) != Some(BOT_TURN_KIND) {
            return Ok(None);
        }
        let required = |field: &str| -> Result<String, String> {
            body.get(field)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("bot turn record is missing `{field}`"))
        };
        Ok(Some(Self {
            group_id: required("group_id")?,
            group_name: required("group")?,
            message_id: required("message_id")?,
            bot: required("bot")?,
            admission_key: required("admission_key")?,
            rank: body
                .get("rank")
                .and_then(Value::as_u64)
                .and_then(|rank| usize::try_from(rank).ok())
                .unwrap_or(0),
        }))
    }

    /// The stored admission must be the canonical reply namespace for this
    /// `(group, message, bot)` triple; a drifted key is refused, never run.
    pub fn validate_admission_key(&self, canonical: &str) -> Result<(), String> {
        if self.admission_key == canonical {
            Ok(())
        } else {
            Err(format!(
                "bot turn admission key `{}` does not match the canonical reply admission `{canonical}`",
                self.admission_key
            ))
        }
    }
}

/// Whether a bot may execute a turn, from its stored lifecycle fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotTurnEligibility {
    Eligible,
    Skipped { reason: String },
}

/// Pause/archive/state rules shared by the runner and its tests.
pub fn bot_turn_eligibility(
    state: &str,
    paused_reason: Option<&str>,
    archived_at: Option<&str>,
) -> BotTurnEligibility {
    let skip = |reason: String| BotTurnEligibility::Skipped { reason };
    if archived_at.is_some() {
        return skip("the bot is archived".into());
    }
    if let Some(reason) = paused_reason {
        return skip(format!("the bot is paused: {reason}"));
    }
    match BotState::parse(state) {
        None => skip(format!("the bot state `{state}` is unknown")),
        Some(parsed) if !parsed.is_dispatchable() => skip(format!(
            "the bot state `{}` is not dispatchable",
            parsed.as_str()
        )),
        Some(_) => BotTurnEligibility::Eligible,
    }
}

/// The user turn the bot receives. The runner owns the bot's soul, model and
/// toolsets through `specialize_for_bot`; the prompt only frames the room.
pub fn bot_turn_prompt(room: &str, bot: &str, sender: &str, content: &str) -> String {
    format!(
        "You are @{bot}, a specialist member of the group room #{room}. @{sender} mentioned you:\n\n{content}\n\nAnswer the mention as @{bot} with a concise, helpful reply. Do not invent tool results or claim work you did not do; if you cannot answer, say what is missing."
    )
}

/// Terminal result of one claimed turn, stored on the ledger record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotTurnOutcome {
    Completed {
        reply_id: Option<String>,
        run_id: Option<String>,
        summary: String,
    },
    Skipped {
        reason: String,
    },
    Failed {
        reason: String,
    },
}

impl BotTurnOutcome {
    pub fn state(&self) -> &'static str {
        match self {
            Self::Completed { .. } => "completed",
            Self::Skipped { .. } => "skipped",
            Self::Failed { .. } => "failed",
        }
    }

    pub fn as_json(&self) -> Value {
        match self {
            Self::Completed {
                reply_id,
                run_id,
                summary,
            } => json!({
                "state": self.state(),
                "reply_id": reply_id,
                "run_id": run_id,
                "summary": summary,
            }),
            Self::Skipped { reason } | Self::Failed { reason } => json!({
                "state": self.state(),
                "reason": reason,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn mention_mode_targets_each_active_member_once() {
        let plan = plan_bot_turns(
            "{}",
            "operator",
            "@Architect please review, @architect and @coder",
            &members(&["architect", "coder"]),
        );
        assert_eq!(plan.mode, RoomTurnMode::Mention);
        assert_eq!(plan.targets, vec!["architect", "coder"]);
        assert_eq!(plan.suppressed, None);
    }

    #[test]
    fn a_mention_without_a_member_spends_nothing() {
        let plan = plan_bot_turns("{}", "operator", "@ghost hello", &members(&["architect"]));
        assert!(plan.is_empty());
        assert_eq!(plan.suppressed, Some(TurnSuppression::NoMention));
    }

    #[test]
    fn a_message_without_a_mention_never_spends_tokens() {
        let plan = plan_bot_turns("{}", "operator", "just chatting", &members(&["architect"]));
        assert!(plan.is_empty());
        assert_eq!(plan.suppressed, Some(TurnSuppression::NoMention));
        assert_eq!(
            plan.skip_reason("architect"),
            TurnSuppression::NoMention.as_str()
        );
    }

    #[test]
    fn only_mention_mode_dispatches_in_this_slice() {
        for mode in [
            "parallel",
            "quorum",
            "round_robin",
            "moderated",
            "broadcast",
        ] {
            let policy = json!({ "phoenix_group_chat": { "mode": mode } }).to_string();
            let plan = plan_bot_turns(
                &policy,
                "operator",
                "@architect hi",
                &members(&["architect"]),
            );
            assert!(plan.is_empty(), "{mode} must not dispatch: {plan:?}");
            assert_eq!(plan.suppressed, Some(TurnSuppression::NotMentionMode));
        }
        let broadcast = json!({ "mode": "broadcast" }).to_string();
        let plan = plan_bot_turns(
            &broadcast,
            "operator",
            "@architect hi",
            &members(&["architect"]),
        );
        assert_eq!(plan.mode, RoomTurnMode::Broadcast);
        assert!(plan.is_empty());
    }

    #[test]
    fn an_unknown_mode_is_conservative() {
        let policy = json!({ "phoenix_group_chat": { "mode": "hyperdrive" } }).to_string();
        let plan = plan_bot_turns(
            &policy,
            "operator",
            "@architect hi",
            &members(&["architect"]),
        );
        assert_eq!(plan.mode, RoomTurnMode::Unknown);
        assert!(plan.is_empty());
    }

    #[test]
    fn bot_senders_and_silence_requests_are_suppressed() {
        let bot = plan_bot_turns("{}", "architect", "@coder hi", &members(&["coder"]));
        assert_eq!(bot.suppressed, Some(TurnSuppression::NonHumanSender));
        let silent = plan_bot_turns(
            "{}",
            "operator",
            "@architect NO_REPLY",
            &members(&["architect"]),
        );
        assert_eq!(silent.suppressed, Some(TurnSuppression::SilenceRequested));
    }

    #[test]
    fn the_speaker_cap_follows_the_room_policy() {
        let room = members(&["a", "b", "c", "d"]);
        let uncapped = plan_bot_turns("{}", "operator", "@a @b @c @d", &room);
        assert_eq!(uncapped.targets, vec!["a", "b", "c"]);
        let capped = plan_bot_turns(
            &json!({ "phoenix_group_chat": { "max_concurrent_speakers": 2 } }).to_string(),
            "operator",
            "@a @b @c @d",
            &room,
        );
        assert_eq!(capped.targets, vec!["a", "b"]);
        let top_level = plan_bot_turns(
            &json!({ "max_concurrent_speakers": 1 }).to_string(),
            "operator",
            "@a @b",
            &room,
        );
        assert_eq!(top_level.targets, vec!["a"]);
        assert_eq!(
            max_concurrent_speakers("{}"),
            DEFAULT_MAX_CONCURRENT_SPEAKERS
        );
        assert_eq!(
            max_concurrent_speakers(&json!({ "max_concurrent_speakers": 999 }).to_string()),
            MAX_CONCURRENT_SPEAKERS
        );
        assert_eq!(
            max_concurrent_speakers(&json!({ "max_concurrent_speakers": 0 }).to_string()),
            1
        );
    }

    #[test]
    fn a_turn_record_round_trips_and_duplicates_share_an_id() {
        let turn = BotTurn {
            group_id: "grp_a".into(),
            group_name: "general".into(),
            message_id: "gmsg_1".into(),
            bot: "architect".into(),
            admission_key: "plugin.bot_reply.admission.v1:grp_a:gmsg_1:architect".into(),
            rank: 0,
        };
        let parsed = BotTurn::from_body(&turn.body()).unwrap().unwrap();
        assert_eq!(parsed, turn);
        assert_eq!(parsed.record_id(), "gmsg_1:architect");
        assert_eq!(
            BotTurn {
                rank: 2,
                ..turn.clone()
            }
            .record_id(),
            parsed.record_id()
        );
        assert_eq!(
            BotTurn::from_body(&json!({"objective": "x"})).unwrap(),
            None
        );
        assert!(BotTurn::from_body(&json!({"kind": BOT_TURN_KIND})).is_err());
    }

    #[test]
    fn a_drifted_admission_key_is_refused() {
        let turn = BotTurn {
            group_id: "grp_a".into(),
            group_name: "general".into(),
            message_id: "gmsg_1".into(),
            bot: "architect".into(),
            admission_key: "plugin.system_ack.admission.v1:grp_a:gmsg_1:architect".into(),
            rank: 0,
        };
        let canonical = "plugin.bot_reply.admission.v1:grp_a:gmsg_1:architect";
        assert!(turn.validate_admission_key(canonical).is_err());
        let honest = BotTurn {
            admission_key: canonical.into(),
            ..turn
        };
        assert!(honest.validate_admission_key(canonical).is_ok());
    }

    #[test]
    fn pause_and_lifecycle_rules_are_explicit() {
        assert_eq!(
            bot_turn_eligibility("active", None, None),
            BotTurnEligibility::Eligible
        );
        assert_eq!(
            bot_turn_eligibility("sleeping", None, None),
            BotTurnEligibility::Eligible
        );
        for (state, paused, archived) in [
            ("active", Some("operator pause"), None),
            ("suspended", None, None),
            ("archived", None, None),
            ("active", None, Some("2026-01-01")),
            ("mystery", None, None),
        ] {
            assert!(
                matches!(
                    bot_turn_eligibility(state, paused, archived),
                    BotTurnEligibility::Skipped { .. }
                ),
                "{state}/{paused:?}/{archived:?} must not run"
            );
        }
    }

    #[test]
    fn the_prompt_frames_the_room_without_faking_tools() {
        let prompt = bot_turn_prompt("general", "architect", "operator", "@architect review this");
        assert!(prompt.contains("#general"));
        assert!(prompt.contains("@architect"));
        assert!(prompt.contains("@operator"));
        assert!(prompt.contains("Do not invent tool results"));
    }

    #[test]
    fn outcomes_report_their_terminal_state() {
        let completed = BotTurnOutcome::Completed {
            reply_id: Some("reply_1".into()),
            run_id: Some("run_1".into()),
            summary: "done".into(),
        };
        assert_eq!(completed.state(), "completed");
        assert_eq!(completed.as_json()["reply_id"], "reply_1");
        assert_eq!(
            BotTurnOutcome::Failed {
                reason: "provider timeout".into()
            }
            .state(),
            "failed"
        );
    }
}
