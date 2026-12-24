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

use crate::project_context::{render_project_context, ProjectContext};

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

/// Handles that request sharing with every active member of the room.
///
/// This is the explicit share-all form of a room message. A member literally
/// named `all` or `everyone` cannot be addressed individually: the token
/// always means the whole room. Ordinary messages never fan out.
pub const SHARE_ALL_HANDLES: &[&str] = &["all", "everyone"];

/// Message kinds the room records as compact system notices, never as chat
/// messages: a mention ACK, an honest state notice, a failed bot turn.
///
/// Keep in sync with `phoenix_messages::SYSTEM_NOTICE_KINDS`.
pub const SYSTEM_NOTICE_KINDS: &[&str] = &["system_ack", "system_notice", "bot_turn_failed"];

/// Whether a stored room row kind is a system notice rather than a message.
pub fn is_system_notice(kind: &str) -> bool {
    SYSTEM_NOTICE_KINDS.iter().any(|notice| *notice == kind)
}

/// Whether the message explicitly asks to share with every active member.
pub fn share_all_requested(content: &str) -> bool {
    mentioned_handles(content).iter().any(|handle| {
        SHARE_ALL_HANDLES
            .iter()
            .any(|token| handle.eq_ignore_ascii_case(token))
    })
}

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
    /// A share-all request reached a room without active members.
    NoActiveMembers,
}

impl TurnSuppression {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NonHumanSender => "sender is not a human operator",
            Self::SilenceRequested => "the message requested silence",
            Self::NotMentionMode => "the room mode does not dispatch mention turns",
            Self::NoMention => "no mention resolved to an active member",
            Self::NoActiveMembers => "the room has no active members",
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
/// An explicit share-all request (`@all` / `@everyone`) targets every active
/// member, capped by the room policy. Any other message in this slice
/// dispatches mention-mode rooms only: explicit `@` handles that resolve to
/// active members. A message without a mention never spends tokens, even when
/// the room's routing policy would name a fallback speaker - the
/// acknowledgement path keeps that behaviour.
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
    if share_all_requested(content) {
        // Deterministic order shared with the host's enqueue planner: the
        // runner authorizes exactly the bots the durable plan selected.
        let mut targets: Vec<String> = active_members
            .iter()
            .map(|member| member.trim().to_ascii_lowercase())
            .filter(|member| !member.is_empty())
            .collect();
        targets.sort();
        targets.dedup();
        if targets.is_empty() {
            return suppress(TurnSuppression::NoActiveMembers);
        }
        targets.truncate(max_concurrent_speakers(policy));
        return TurnPlan {
            mode,
            targets,
            suppressed: None,
        };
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
    /// True when the source message asked to share with the whole room rather
    /// than mentioning this bot by name.
    pub share_all: bool,
    /// Bounded project context assembled by the enqueuer, if the room belongs
    /// to a project. Rendered into the prompt by [`Self::prompt`].
    pub project_context: Option<ProjectContext>,
}

impl BotTurn {
    /// Stable ledger record id: a duplicate mention or a replayed enqueue
    /// addresses the same record.
    pub fn record_id(&self) -> String {
        format!("{}:{}", self.message_id, self.bot)
    }

    pub fn body(&self) -> Value {
        let mut body = json!({
            "kind": BOT_TURN_KIND,
            "group_id": self.group_id,
            "group": self.group_name,
            "message_id": self.message_id,
            "bot": self.bot,
            "admission_key": self.admission_key,
            "rank": self.rank,
            "share_all": self.share_all,
        });
        if let Some(context) = &self.project_context {
            if let Ok(serialized) = serde_json::to_value(context) {
                body["project_context"] = serialized;
            }
        }
        body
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
        let project_context = match body.get("project_context") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                serde_json::from_value::<ProjectContext>(value.clone()).map_err(|error| {
                    format!("bot turn record has a malformed `project_context`: {error}")
                })?,
            ),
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
            share_all: body
                .get("share_all")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            project_context,
        }))
    }

    /// The user turn this bot receives for this record.
    pub fn prompt(&self, room: &str, sender: &str, content: &str) -> String {
        bot_turn_prompt_with_context(
            room,
            &self.bot,
            sender,
            content,
            self.project_context.as_ref(),
        )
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

/// The room turn prompt with the bounded project context appended when the
/// room belongs to a project.
///
/// The context is assembled and bounded by the enqueuer and re-bounded here by
/// [`render_project_context`], so a malformed or oversized durable record can
/// never flood the prompt.
pub fn bot_turn_prompt_with_context(
    room: &str,
    bot: &str,
    sender: &str,
    content: &str,
    context: Option<&ProjectContext>,
) -> String {
    let prompt = bot_turn_prompt(room, bot, sender, content);
    match context.and_then(render_project_context) {
        Some(rendered) => format!("{prompt}\n\n{}", rendered.text),
        None => prompt,
    }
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
    fn a_system_ack_never_spawns_turns() {
        let ack = "@operator Acknowledged by @architect. Inspecting group context in #general and standing by.";
        let plan = plan_bot_turns("{}", "system", ack, &members(&["architect"]));
        assert!(
            plan.is_empty(),
            "an ACK is a notice, not a mention: {plan:?}"
        );
        assert_eq!(plan.suppressed, Some(TurnSuppression::NonHumanSender));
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
    fn share_all_targets_every_active_member_capped_by_policy() {
        let room = members(&["a", "b", "c", "d"]);
        let plan = plan_bot_turns("{}", "operator", "@all please sync", &room);
        assert_eq!(plan.mode, RoomTurnMode::Mention);
        assert_eq!(plan.targets, vec!["a", "b", "c"]);
        assert_eq!(plan.suppressed, None);
        let capped = plan_bot_turns(
            &json!({ "phoenix_group_chat": { "max_concurrent_speakers": 2 } }).to_string(),
            "operator",
            "@everyone sync",
            &room,
        );
        assert_eq!(capped.targets, vec!["a", "b"]);
    }

    #[test]
    fn share_all_is_explicit_and_never_an_ordinary_word() {
        assert!(!share_all_requested("hello all"));
        assert!(!share_all_requested("@allison hi"));
        assert!(share_all_requested("@ALL hi"));
        assert!(share_all_requested("@everyone hi"));
    }

    #[test]
    fn the_system_notice_kinds_are_pinned_across_crates() {
        assert_eq!(
            SYSTEM_NOTICE_KINDS,
            &["system_ack", "system_notice", "bot_turn_failed"]
        );
        assert!(is_system_notice("system_ack"));
        assert!(!is_system_notice("note"));
        assert!(!is_system_notice("bot_reply"));
    }

    #[test]
    fn share_all_respects_room_mode_and_human_sender() {
        let room = members(&["a"]);
        let parallel = json!({ "phoenix_group_chat": { "mode": "parallel" } }).to_string();
        let plan = plan_bot_turns(&parallel, "operator", "@all hi", &room);
        assert!(plan.is_empty());
        assert_eq!(plan.suppressed, Some(TurnSuppression::NotMentionMode));
        let bot = plan_bot_turns("{}", "architect", "@all hi", &room);
        assert_eq!(bot.suppressed, Some(TurnSuppression::NonHumanSender));
    }

    #[test]
    fn share_all_in_an_empty_room_spends_nothing() {
        let plan = plan_bot_turns("{}", "operator", "@all hi", &[]);
        assert!(plan.is_empty());
        assert_eq!(plan.suppressed, Some(TurnSuppression::NoActiveMembers));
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
            share_all: false,
            project_context: None,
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
            share_all: false,
            project_context: None,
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
    fn project_context_round_trips_and_reaches_the_prompt() {
        let context = ProjectContext {
            project_id: "prj_1".into(),
            name: "Phoenix".into(),
            description: Some("Local-first agent OS".into()),
            instructions: Some("Keep the build clean".into()),
            crew: vec!["alice".into(), "bob".into()],
            open_tasks: vec!["[ready] Fix login".into()],
            recent_messages: vec!["operator: ship it".into()],
        };
        let turn = BotTurn {
            group_id: "grp_a".into(),
            group_name: "general".into(),
            message_id: "gmsg_1".into(),
            bot: "architect".into(),
            admission_key: "plugin.bot_reply.admission.v1:grp_a:gmsg_1:architect".into(),
            rank: 1,
            share_all: true,
            project_context: Some(context.clone()),
        };
        let parsed = BotTurn::from_body(&turn.body())
            .expect("body parses")
            .expect("a bot turn");
        assert_eq!(parsed, turn);
        assert!(parsed.share_all);
        assert_eq!(parsed.project_context, Some(context.clone()));
        let prompt = parsed.prompt("general", "operator", "@all review this");
        assert!(prompt.contains("Project: Phoenix (prj_1)"));
        assert!(prompt.contains("alice"));
        assert!(prompt.contains("Fix login"));
        assert!(prompt.contains("ship it"));
        let without = bot_turn_prompt_with_context("general", "architect", "operator", "hi", None);
        assert!(!without.contains("Project:"));
        assert_eq!(
            without,
            bot_turn_prompt("general", "architect", "operator", "hi")
        );
    }

    #[test]
    fn a_malformed_project_context_is_rejected_not_ignored() {
        let mut body = BotTurn {
            group_id: "grp_a".into(),
            group_name: "general".into(),
            message_id: "gmsg_1".into(),
            bot: "architect".into(),
            admission_key: "plugin.bot_reply.admission.v1:grp_a:gmsg_1:architect".into(),
            rank: 0,
            share_all: false,
            project_context: None,
        }
        .body();
        body["project_context"] = json!({ "project_id": 7 });
        let error = BotTurn::from_body(&body).expect_err("a malformed context must be reported");
        assert!(error.contains("project_context"), "{error}");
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
