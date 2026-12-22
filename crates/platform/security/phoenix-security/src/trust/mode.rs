use phoenix_core::{RiskLevel, ToolDecision};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SessionMode {
    #[serde(rename = "default", alias = "manual")]
    #[default]
    Default,
    #[serde(rename = "acceptEdits", alias = "accept_edits", alias = "accept-edits")]
    AcceptEdits,
    #[serde(rename = "plan", alias = "planMode", alias = "plan_mode")]
    Plan,
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "dontAsk", alias = "dont_ask", alias = "dont-ask")]
    DontAsk,
    #[serde(
        rename = "bypassPermissions",
        alias = "bypass_permissions",
        alias = "bypass-permissions"
    )]
    BypassPermissions,
}

impl SessionMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            SessionMode::Default => "default",
            SessionMode::AcceptEdits => "acceptEdits",
            SessionMode::Plan => "plan",
            SessionMode::Auto => "auto",
            SessionMode::DontAsk => "dontAsk",
            SessionMode::BypassPermissions => "bypassPermissions",
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            SessionMode::Default => "Ask before edits",
            SessionMode::AcceptEdits => "Edit automatically",
            SessionMode::Plan => "Plan mode",
            SessionMode::Auto => "Auto mode",
            SessionMode::DontAsk => "Allow only pre-approved tools",
            SessionMode::BypassPermissions => "Bypass permissions",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        Some(match normalized.as_str() {
            "default" | "manual" | "ask" => SessionMode::Default,
            "acceptedits" | "accept_edits" | "edit" => SessionMode::AcceptEdits,
            "plan" | "planmode" | "plan_mode" => SessionMode::Plan,
            "auto" => SessionMode::Auto,
            "dontask" | "dont_ask" => SessionMode::DontAsk,
            "bypasspermissions" | "bypass_permissions" | "yolo" => SessionMode::BypassPermissions,
            _ => return None,
        })
    }

    #[must_use]
    pub fn settable_from_settings(self) -> bool {
        !matches!(self, SessionMode::Auto | SessionMode::BypassPermissions)
    }

    #[must_use]
    pub fn bypasses_prompts(self) -> bool {
        matches!(self, SessionMode::BypassPermissions)
    }

    #[must_use]
    pub fn is_read_only(self) -> bool {
        matches!(self, SessionMode::Plan)
    }

    #[must_use]
    pub fn cycle(self) -> Self {
        match self {
            SessionMode::Default => SessionMode::AcceptEdits,
            SessionMode::AcceptEdits => SessionMode::Plan,
            SessionMode::Plan => SessionMode::Default,
            SessionMode::Auto | SessionMode::DontAsk | SessionMode::BypassPermissions => {
                SessionMode::Default
            }
        }
    }

    #[must_use]
    pub fn all() -> &'static [SessionMode] {
        &[
            SessionMode::Default,
            SessionMode::AcceptEdits,
            SessionMode::Plan,
            SessionMode::Auto,
            SessionMode::DontAsk,
            SessionMode::BypassPermissions,
        ]
    }

    #[must_use]
    pub fn authority(self) -> u8 {
        match self {
            SessionMode::Plan => 0,
            SessionMode::DontAsk => 1,
            SessionMode::Default => 2,
            SessionMode::AcceptEdits => 3,
            SessionMode::Auto => 4,
            SessionMode::BypassPermissions => 5,
        }
    }

    #[must_use]
    pub fn may_switch_to(self, next: SessionMode) -> bool {
        next.authority() <= self.authority()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeSource {
    Flag,
    Settings,
    Builtin,
}

impl ModeSource {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ModeSource::Flag => "flag",
            ModeSource::Settings => "settings",
            ModeSource::Builtin => "builtin",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeResolution {
    pub mode: SessionMode,
    pub source: ModeSource,
    pub rejected: Option<RejectedMode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectedMode {
    pub mode: SessionMode,
    pub reason: String,
}

#[must_use]
pub fn resolve_mode(
    flag: Option<SessionMode>,
    settings: Option<SessionMode>,
    builtin: SessionMode,
) -> ModeResolution {
    if let Some(mode) = flag {
        return ModeResolution {
            mode,
            source: ModeSource::Flag,
            rejected: None,
        };
    }
    match settings {
        Some(mode) if mode.settable_from_settings() => ModeResolution {
            mode,
            source: ModeSource::Settings,
            rejected: None,
        },
        Some(mode) => ModeResolution {
            mode: builtin,
            source: ModeSource::Builtin,
            rejected: Some(RejectedMode {
                mode,
                reason: format!(
                    "`{}` cannot be set from a settings file; it widens what the operator's \
                     rules allow, so it needs an explicit flag",
                    mode.as_str()
                ),
            }),
        },
        None => ModeResolution {
            mode: builtin,
            source: ModeSource::Builtin,
            rejected: None,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityClass {
    Read,
    Edit,
    Execute,
    External,
    Plan,
    Message,
    Discover,
    Other,
}

impl CapabilityClass {
    #[must_use]
    pub fn is_mutating(self) -> bool {
        matches!(
            self,
            CapabilityClass::Edit | CapabilityClass::Execute | CapabilityClass::External
        )
    }
}

#[must_use]
pub fn classify_capability(name: &str) -> CapabilityClass {
    let name = name.trim();
    let bare = name.rsplit("__").next().unwrap_or(name);
    match bare {
        "update_plan" => return CapabilityClass::Plan,
        "send_message" | "message_agent" => return CapabilityClass::Message,
        "list_agents" | "agent_inbox" | "acknowledge_agent_message" => {
            return CapabilityClass::Discover
        }
        "shell_exec" | "exec_command" | "write_stdin" | "execute_code" => {
            return CapabilityClass::Execute
        }
        "apply_patch" | "fs_write" | "fs_mkdir" | "fs_move" | "fs_copy" => {
            return CapabilityClass::Edit
        }
        "web_search" | "web_extract" | "web_crawl" | "web_archive" | "web_browse"
        | "url_inspect" | "image_generate" | "text_to_speech" | "transcribe_audio"
        | "vision_analyze" => return CapabilityClass::External,
        _ => {}
    }
    if bare.starts_with("fs_") || bare.starts_with("memory_") || bare.starts_with("text_") {
        return CapabilityClass::Read;
    }
    if matches!(
        bare,
        "skill"
            | "code_index"
            | "repo_map"
            | "session_search"
            | "view_image"
            | "time_now"
            | "uuid_generate"
            | "mixture"
            | "capability"
            | "deep_research"
            | "checkpoint"
            | "web_sources"
    ) {
        return CapabilityClass::Read;
    }
    CapabilityClass::Other
}

#[must_use]
pub fn fold_mode(
    mode: SessionMode,
    base: ToolDecision,
    class: CapabilityClass,
    risk: RiskLevel,
    ceiling: Option<RiskLevel>,
) -> ToolDecision {
    if let ToolDecision::Deny { reason } = &base {
        return ToolDecision::Deny {
            reason: reason.clone(),
        };
    }
    match mode {
        SessionMode::Default => base,
        SessionMode::AcceptEdits => {
            if class == CapabilityClass::Edit {
                ToolDecision::Allow
            } else {
                base
            }
        }
        SessionMode::Plan => {
            if class == CapabilityClass::Plan || risk == RiskLevel::ReadOnly {
                base
            } else {
                ToolDecision::Deny {
                    reason: format!(
                        "plan mode is read-only, so `{class:?}` work is refused; \
                         switch out of plan mode to make changes"
                    ),
                }
            }
        }
        SessionMode::Auto => match ceiling {
            Some(ceiling) if risk <= ceiling => ToolDecision::Allow,
            _ => base,
        },
        SessionMode::DontAsk => match base {
            ToolDecision::Ask { reason } => ToolDecision::Deny {
                reason: format!(
                    "{reason} (the session is in dontAsk mode, so it refuses to ask and \
                     refuses the call instead)"
                ),
            },
            other => other,
        },
        SessionMode::BypassPermissions => match base {
            ToolDecision::Ask { .. } => ToolDecision::Allow,
            other => other,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask() -> ToolDecision {
        ToolDecision::Ask {
            reason: "needs a decision".into(),
        }
    }

    fn deny() -> ToolDecision {
        ToolDecision::Deny {
            reason: "forbidden".into(),
        }
    }

    #[test]
    fn the_wire_names_are_the_ones_operators_know() {
        assert_eq!(SessionMode::AcceptEdits.as_str(), "acceptEdits");
        assert_eq!(SessionMode::BypassPermissions.as_str(), "bypassPermissions");
        assert_eq!(SessionMode::DontAsk.as_str(), "dontAsk");
        assert_eq!(
            SessionMode::parse("acceptEdits"),
            Some(SessionMode::AcceptEdits)
        );
        assert_eq!(
            SessionMode::parse("ACCEPT_EDITS"),
            Some(SessionMode::AcceptEdits)
        );
        assert_eq!(SessionMode::parse("nonsense"), None);
    }

    #[test]
    fn a_flag_beats_a_settings_file() {
        let resolution = resolve_mode(
            Some(SessionMode::Plan),
            Some(SessionMode::AcceptEdits),
            SessionMode::Default,
        );
        assert_eq!(resolution.mode, SessionMode::Plan);
        assert_eq!(resolution.source, ModeSource::Flag);
        assert!(resolution.rejected.is_none());
    }

    #[test]
    fn a_settings_file_sets_the_mode_when_no_flag_is_given() {
        let resolution = resolve_mode(None, Some(SessionMode::AcceptEdits), SessionMode::Default);
        assert_eq!(resolution.mode, SessionMode::AcceptEdits);
        assert_eq!(resolution.source, ModeSource::Settings);
    }

    #[test]
    fn a_widening_mode_is_refused_from_a_settings_file() {
        for mode in [SessionMode::Auto, SessionMode::BypassPermissions] {
            let resolution = resolve_mode(None, Some(mode), SessionMode::Default);
            assert_eq!(resolution.mode, SessionMode::Default);
            assert_eq!(resolution.source, ModeSource::Builtin);
            let rejected = resolution.rejected.expect("the refusal is reported");
            assert_eq!(rejected.mode, mode);
            assert!(rejected.reason.contains("explicit flag"));
        }
    }

    #[test]
    fn the_builtin_default_is_used_when_nothing_else_is_configured() {
        let resolution = resolve_mode(None, None, SessionMode::Default);
        assert_eq!(resolution.mode, SessionMode::Default);
        assert_eq!(resolution.source, ModeSource::Builtin);
        assert!(resolution.rejected.is_none());
    }

    #[test]
    fn a_denial_is_terminal_in_every_mode() {
        for mode in SessionMode::all() {
            let folded = fold_mode(
                *mode,
                deny(),
                CapabilityClass::Edit,
                RiskLevel::Mutating,
                Some(RiskLevel::Privileged),
            );
            assert_eq!(folded, deny(), "{mode:?} widened a denial");
        }
    }

    #[test]
    fn accept_edits_approves_edits_and_leaves_commands_alone() {
        let folded = fold_mode(
            SessionMode::AcceptEdits,
            ask(),
            CapabilityClass::Edit,
            RiskLevel::Mutating,
            None,
        );
        assert_eq!(folded, ToolDecision::Allow);

        let folded = fold_mode(
            SessionMode::AcceptEdits,
            ask(),
            CapabilityClass::Execute,
            RiskLevel::Destructive,
            None,
        );
        assert!(matches!(folded, ToolDecision::Ask { .. }));
    }

    #[test]
    fn plan_mode_refuses_everything_that_touches_the_world() {
        let folded = fold_mode(
            SessionMode::Plan,
            ToolDecision::Allow,
            CapabilityClass::Edit,
            RiskLevel::Mutating,
            None,
        );
        assert!(matches!(folded, ToolDecision::Deny { .. }));

        let folded = fold_mode(
            SessionMode::Plan,
            ToolDecision::Allow,
            CapabilityClass::Execute,
            RiskLevel::Destructive,
            None,
        );
        assert!(matches!(folded, ToolDecision::Deny { .. }));
    }

    #[test]
    fn plan_mode_still_reads_and_still_plans() {
        let folded = fold_mode(
            SessionMode::Plan,
            ToolDecision::Allow,
            CapabilityClass::Read,
            RiskLevel::ReadOnly,
            None,
        );
        assert_eq!(folded, ToolDecision::Allow);

        let folded = fold_mode(
            SessionMode::Plan,
            ToolDecision::Allow,
            CapabilityClass::Plan,
            RiskLevel::Mutating,
            None,
        );
        assert_eq!(folded, ToolDecision::Allow);
    }

    #[test]
    fn dont_ask_refuses_rather_than_prompting() {
        let folded = fold_mode(
            SessionMode::DontAsk,
            ask(),
            CapabilityClass::Execute,
            RiskLevel::Destructive,
            None,
        );
        assert!(matches!(folded, ToolDecision::Deny { .. }));
    }

    #[test]
    fn dont_ask_still_runs_what_was_pre_approved() {
        let folded = fold_mode(
            SessionMode::DontAsk,
            ToolDecision::Allow,
            CapabilityClass::Execute,
            RiskLevel::Destructive,
            None,
        );
        assert_eq!(folded, ToolDecision::Allow);
    }

    #[test]
    fn bypass_approves_what_was_only_asked_about() {
        let folded = fold_mode(
            SessionMode::BypassPermissions,
            ask(),
            CapabilityClass::Execute,
            RiskLevel::Privileged,
            None,
        );
        assert_eq!(folded, ToolDecision::Allow);
    }

    #[test]
    fn auto_approves_up_to_the_risk_ceiling() {
        let folded = fold_mode(
            SessionMode::Auto,
            ask(),
            CapabilityClass::Edit,
            RiskLevel::Mutating,
            Some(RiskLevel::Mutating),
        );
        assert_eq!(folded, ToolDecision::Allow);

        let folded = fold_mode(
            SessionMode::Auto,
            ask(),
            CapabilityClass::Execute,
            RiskLevel::Destructive,
            Some(RiskLevel::Mutating),
        );
        assert!(matches!(folded, ToolDecision::Ask { .. }));
    }

    #[test]
    fn auto_without_a_ceiling_widens_nothing() {
        let folded = fold_mode(
            SessionMode::Auto,
            ask(),
            CapabilityClass::Edit,
            RiskLevel::ReadOnly,
            None,
        );
        assert!(matches!(folded, ToolDecision::Ask { .. }));
    }

    #[test]
    fn the_cycle_visits_the_everyday_modes() {
        assert_eq!(SessionMode::Default.cycle(), SessionMode::AcceptEdits);
        assert_eq!(SessionMode::AcceptEdits.cycle(), SessionMode::Plan);
        assert_eq!(SessionMode::Plan.cycle(), SessionMode::Default);
        assert_eq!(SessionMode::BypassPermissions.cycle(), SessionMode::Default);
        assert_eq!(SessionMode::Auto.cycle(), SessionMode::Default);
    }

    #[test]
    fn capabilities_are_classified_by_what_they_do() {
        assert_eq!(classify_capability("fs_read"), CapabilityClass::Read);
        assert_eq!(classify_capability("fs_write"), CapabilityClass::Edit);
        assert_eq!(classify_capability("apply_patch"), CapabilityClass::Edit);
        assert_eq!(classify_capability("shell_exec"), CapabilityClass::Execute);
        assert_eq!(
            classify_capability("exec_command"),
            CapabilityClass::Execute
        );
        assert_eq!(classify_capability("web_search"), CapabilityClass::External);
        assert_eq!(classify_capability("update_plan"), CapabilityClass::Plan);
        assert_eq!(
            classify_capability("send_message"),
            CapabilityClass::Message
        );
        assert_eq!(
            classify_capability("list_agents"),
            CapabilityClass::Discover
        );
        assert_eq!(
            classify_capability("something_else"),
            CapabilityClass::Other
        );
    }

    #[test]
    fn a_namespaced_capability_is_classified_by_its_own_name() {
        assert_eq!(
            classify_capability("mcp__github__fs_write"),
            CapabilityClass::Edit
        );
    }

    #[test]
    fn a_session_may_hand_authority_back_but_never_take_it() {
        assert!(SessionMode::BypassPermissions.may_switch_to(SessionMode::Default));
        assert!(SessionMode::Default.may_switch_to(SessionMode::Plan));
        assert!(SessionMode::Default.may_switch_to(SessionMode::DontAsk));
        assert!(!SessionMode::Default.may_switch_to(SessionMode::AcceptEdits));
        assert!(!SessionMode::Default.may_switch_to(SessionMode::Auto));
        assert!(!SessionMode::Default.may_switch_to(SessionMode::BypassPermissions));
        assert!(!SessionMode::Plan.may_switch_to(SessionMode::AcceptEdits));
    }
}
