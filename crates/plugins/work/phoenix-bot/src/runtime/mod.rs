use phoenix_core::Budget;

use crate::domain::{BotProfile, BotState};
use crate::scope::BotMemoryScope;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotFocus {
    pub id: String,
    pub instruction: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotPreset {
    pub id: String,
    pub soul: String,
    pub guidelines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BotSpecialization {
    pub soul: Option<String>,
    pub toolsets: Vec<String>,
    pub allowed_skills: Option<Vec<String>>,
    pub allowed_subagents: Option<Vec<String>>,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub thinking_enabled: Option<bool>,
    pub budget: Budget,
    pub memory_scope: BotMemoryScope,
}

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
        temperature: model_setting(profile, "temperature")
            .and_then(|value| value.as_f64())
            .map(|value| value as f32),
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
        soul.push_str(
            "\n\nBot focus mode (focus instructions only; host policy remains authoritative):\n",
        );
        soul.push_str(&focus[0].instruction);
        added = true;
    } else if focus.len() > 1 {
        soul.push_str(
            "\n\nBot focus modes (focus instructions only; host policy remains authoritative):\n",
        );
        for mode in focus {
            soul.push_str(&format!("\n### {}\n{}", mode.id, mode.instruction));
        }
        added = true;
    }

    if !added {
        return profile
            .soul
            .clone()
            .filter(|soul| !soul.trim().is_empty());
    }
    Some(soul)
}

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

fn custom_agent(profile: &BotProfile) -> Option<&serde_json::Value> {
    profile
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get("phoenix_custom_agent"))
}

fn model_setting(profile: &BotProfile, key: &str) -> Option<serde_json::Value> {
    custom_agent(profile)?
        .get("model_settings")?
        .get(key)
        .cloned()
}

pub fn is_dispatchable(profile: &BotProfile) -> bool {
    profile.state.is_dispatchable() && profile.paused_reason.is_none()
}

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
            soul: Some(soul.into()),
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

    #[test]
    fn a_bot_without_a_declared_scope_plans_the_private_default() {
        let plan = plan_for(&profile("coder", ""), &[], None);
        assert_eq!(plan.memory_scope, BotMemoryScope::Bot);
        assert_eq!(plan.memory_scope.scope_key("bot-1"), "bot:bot-1");
    }

    #[test]
    fn every_declared_scope_reaches_the_plan() {
        for (declared, expected) in [
            ("bot", BotMemoryScope::Bot),
            ("project:alpha", BotMemoryScope::Project("alpha".into())),
            ("shared:research", BotMemoryScope::Shared("research".into())),
            ("workspace", BotMemoryScope::Workspace),
        ] {
            let mut profile = self::profile("coder", "");
            profile.metadata = Some(serde_json::json!({"memory_scope": declared}));
            assert_eq!(plan_for(&profile, &[], None).memory_scope, expected);
        }
    }
}
