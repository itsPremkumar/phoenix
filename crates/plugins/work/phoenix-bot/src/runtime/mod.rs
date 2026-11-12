//! The bot's plan: what it is and what it may do.
//!
//! The agent used to work this out for itself, by reading the bot's metadata
//! and deciding what the bot's soul was, which skills it could use and which
//! model it ran on. That made the rules about a bot live in the agent, and the
//! agent is not where a bot's rules belong.
//!
//! So the bot computes a plan and the agent applies it. The plan is a value:
//! the agent cannot decide anything the plan did not already say.

use phoenix_core::Budget;

use crate::domain::{BotProfile, BotState};
use crate::scope::BotMemoryScope;

/// A focus mode the bot selects, and what it tells the bot to attend to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotFocus {
    /// The mode's id.
    pub id: String,
    /// What the mode tells the bot to attend to.
    pub instruction: String,
}

/// The subagent preset the bot selects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotPreset {
    /// The preset's id.
    pub id: String,
    /// The preset's soul.
    pub soul: String,
    /// The preset's guidelines.
    pub guidelines: Vec<String>,
}

/// The plan for a bot.
#[derive(Debug, Clone, PartialEq)]
pub struct BotSpecialization {
    /// The soul the bot speaks with.
    pub soul: Option<String>,
    /// The toolsets the bot may use.
    pub toolsets: Vec<String>,
    /// The skills the bot may use. `None` means unrestricted.
    pub allowed_skills: Option<Vec<String>>,
    /// The subagents the bot may spawn. `None` means unrestricted.
    pub allowed_subagents: Option<Vec<String>>,
    /// The model the bot runs on. `None` means the host's default.
    pub model: Option<String>,
    /// The sampling temperature.
    pub temperature: Option<f32>,
    /// The output token ceiling.
    pub max_output_tokens: Option<u32>,
    /// The reasoning effort.
    pub reasoning_effort: Option<String>,
    /// Whether thinking is on.
    pub thinking_enabled: Option<bool>,
    /// The bot's resource budget.
    pub budget: Budget,
    /// The memory partition the bot writes to.
    pub memory_scope: BotMemoryScope,
}

/// The plan for a bot, given the focus modes and the preset it selects.
///
/// The focus modes and the preset are resolved by whoever holds the
/// registries — the agent, in this case — and handed in here. The bot owns
/// the *rule*: how a soul is composed, which skills a bot may use, and what a
/// bot's model settings mean.
pub fn plan_for(
    profile: &BotProfile,
    focus: &[BotFocus],
    preset: Option<&BotPreset>,
) -> BotSpecialization {
    BotSpecialization {
        soul: compose_soul(profile, focus, preset),
        toolsets: profile.toolsets.clone(),
        allowed_skills: allowed_skills(profile),
        allowed_subagents: allowed_subagents(profile),
        model: profile.model.clone(),
        temperature: model_setting(profile, "temperature").and_then(|value| value.as_f64()).map(|value| value as f32),
        max_output_tokens: model_setting(profile, "max_tokens")
            .and_then(|value| value.as_u64())
            .and_then(|value| u32::try_from(value).ok()),
        reasoning_effort: custom_agent(profile)
            .and_then(|profile| profile.get("reasoning_effort"))
            .and_then(|value| value.as_str())
            .map(str::to_string),
        thinking_enabled: custom_agent(profile)
            .and_then(|profile| profile.get("thinking_enabled"))
            .and_then(|value| value.as_bool()),
        budget: profile
            .budget
            .clone()
            .and_then(|budget| serde_json::from_value(budget).ok())
            .unwrap_or_default(),
        memory_scope: BotMemoryScope::parse(&profile.memory_scope()),
    }
}

/// The soul a bot speaks with.
///
/// It is the profile's own soul, plus the focus its role gives it, plus the
/// preset it selected, plus the focus modes it selected. Every part says what
/// it is, and none of them grants a permission: the host's policy is
/// authoritative.
pub(crate) fn compose_soul(
    profile: &BotProfile,
    focus: &[BotFocus],
    preset: Option<&BotPreset>,
) -> Option<String> {
    let mut soul = profile.soul.clone().unwrap_or_default();
    let mut added = false;

    if let Some(role) = phoenix_core::agent::SpecialistRole::parse(&profile.role) {
        soul.push_str("\n\nSpecialist role focus (host policy remains authoritative):\n");
        soul.push_str(role.instruction());
        added = true;
    }

    if let Some(preset) = preset {
        soul.push_str(&format!(
            "\n\nSubagent preset `{}` (task focus only; host policy remains authoritative):\n{}",
            preset.id, preset.soul
        ));
        if !preset.guidelines.is_empty() {
            soul.push_str("\nPreset guidelines:\n");
            for guideline in &preset.guidelines {
                soul.push_str("- ");
                soul.push_str(guideline);
                soul.push('\n');
            }
        }
        added = true;
    }

    if focus.len() == 1 {
        soul.push_str("\n\nBot focus mode (focus instructions only; host policy remains authoritative):\n");
        soul.push_str(&focus[0].instruction);
        added = true;
    } else if focus.len() > 1 {
        soul.push_str("\n\nBot focus modes (focus instructions only; host policy remains authoritative):\n");
        for mode in focus {
            soul.push_str(&format!("\n### {}\n{}", mode.id, mode.instruction));
        }
        added = true;
    }

    if !added {
        // Nothing was composed in, so the bot speaks with the soul it has.
        return profile.soul.clone();
    }
    Some(soul)
}

/// The skills a bot may use.
///
/// A bot that asks for no restriction may use every skill the library has.
/// Otherwise its declared skills are the ones, and a skill the bot asks for
/// that it does not have is simply not on the list.
pub fn allowed_skills(profile: &BotProfile) -> Option<Vec<String>> {
    if custom_agent(profile)
        .and_then(|profile| profile.get("skills_unrestricted"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let mut skills = profile.skills.clone();
    for skill in &mut skills {
        *skill = skill.to_ascii_lowercase();
    }
    skills.sort();
    skills.dedup();
    Some(skills)
}

/// The subagents a bot may spawn.
///
/// `None` means unrestricted — the host's own policy decides what a bot may
/// delegate.
pub fn allowed_subagents(profile: &BotProfile) -> Option<Vec<String>> {
    let value = custom_agent(profile)?.get("allowed_subagents")?;
    if value.is_null() {
        return None;
    }
    let values = value.as_array()?;
    let mut allowed = Vec::with_capacity(values.len());
    for value in values {
        let Some(name) = value.as_str() else {
            continue;
        };
        allowed.push(name.to_ascii_lowercase());
    }
    allowed.sort();
    allowed.dedup();
    Some(allowed)
}

/// The bot's custom-agent block, if it has one.
fn custom_agent(profile: &BotProfile) -> Option<&serde_json::Value> {
    profile
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get("phoenix_custom_agent"))
}

/// One of the bot's model settings.
fn model_setting(profile: &BotProfile, key: &str) -> Option<serde_json::Value> {
    custom_agent(profile)?
        .get("model_settings")?
        .get(key)
        .cloned()
}

/// Whether a bot may be given work at all.
///
/// The rule is one rule: the bot's state machine says whether it is
/// dispatchable, and a paused bot is not — a paused bot is still `active` and
/// can be resumed, but it is not given new work.
pub fn is_dispatchable(profile: &BotProfile) -> bool {
    profile.state.is_dispatchable() && profile.paused_reason.is_none()
}

/// The state a bot is in, for the dispatchability rule.
pub fn state_of(profile: &BotProfile) -> BotState {
    profile.state
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::BotProfile;

    fn profile(role: &str, soul: &str) -> BotProfile {
        BotProfile {
            id: "bot-1".into(),
            name: "bot-1".into(),
            role: role.into(),
            soul: soul.into(),
            ..BotProfile::default()
        }
    }

    #[test]
    fn the_role_focus_is_added_to_the_soul() {
        let soul = compose_soul(&profile("coder", "You are a coder."), &[], None).unwrap();
        assert!(soul.contains("You are a coder."));
        assert!(soul.contains("Specialist role focus"));
    }

    #[test]
    fn a_focus_mode_is_added_to_the_soul() {
        let focus = vec![BotFocus {
            id: "advanced".into(),
            instruction: "Preserve constraints.".into(),
        }];
        let soul = compose_soul(&profile("coder", "You are a coder."), &focus, None).unwrap();
        assert!(soul.contains("Preserve constraints."));
    }

    #[test]
    fn a_bot_with_no_soul_and_no_focus_has_no_soul() {
        assert!(compose_soul(&profile("", ""), &[], None).is_none());
    }

    #[test]
    fn an_unrestricted_bot_may_use_every_skill() {
        let mut profile = profile("coder", "");
        profile.metadata = Some(serde_json::json!({
            "phoenix_custom_agent": {"skills_unrestricted": true}
        }));
        assert_eq!(allowed_skills(&profile), None);
    }

    #[test]
    fn a_restricted_bot_gets_its_declared_skills() {
        let mut profile = profile("coder", "");
        profile.skills = vec!["Rust".into(), "rust".into(), "SQL".into()];
        assert_eq!(
            allowed_skills(&profile),
            Some(vec!["rust".to_string(), "sql".to_string()])
        );
    }

    #[test]
    fn a_paused_bot_is_not_dispatchable() {
        let mut profile = profile("coder", "");
        profile.state = BotState::Active;
        assert!(is_dispatchable(&profile));
        profile.paused_reason = Some("operator pause".into());
        assert!(!is_dispatchable(&profile));
    }
}
