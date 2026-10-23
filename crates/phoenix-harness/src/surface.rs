//! The surfaces: the editable shape of one agent framework.
//!
//! Phoenix is the first-class substrate here. The OpenCode and Codex surfaces are carried
//! because the method was defined against them and their prompt fragments are part of the
//! published method; a deployment that drives one of those frameworks can adopt them unchanged.

use crate::tree::{HookSchema, SkillNameRule, SurfaceSpec};

/// The Phoenix surface.
///
/// Phoenix's harness is the text and the components that surround the model: the system
/// prompt, the standing rules, the durable memory, the tool guidance, the skills, the
/// sub-agents, the helper scripts and the hooks.
pub fn phoenix_surface() -> SurfaceSpec {
    SurfaceSpec {
        name: "phoenix".to_string(),
        always_on: vec![
            "systemprompt.md".to_string(),
            "guardrails.md".to_string(),
            "LongTermMEMORY.md".to_string(),
            "tool_descriptions/tool_guidance.md".to_string(),
        ],
        always_on_max: 24_000,
        always_on_cap_reason: "every token here competes with the agent's own output budget"
            .to_string(),
        skill_dir: "skills".to_string(),
        skill_name_rule: SkillNameRule::MustMatch,
        trigger_hint: "Fix it by adding a trigger line naming `{name}` to systemprompt.md or \
                       guardrails.md, e.g. \"When <the situation this skill handles>, load the \
                       `{name}` skill.\""
            .to_string(),
        autotrigger_file: "guardrails.md".to_string(),
        trigger_line: "- When {desc}, load the `{name}` skill.\n".to_string(),
        subagent_requires_mode: true,
        plugin_dir: None,
        hooks_file: Some("phoenix-hooks.json".to_string()),
        hook_events: vec![
            "pre_tool_use".to_string(),
            "post_tool_use".to_string(),
            "post_turn".to_string(),
            "pre_model_request".to_string(),
            "post_model_request".to_string(),
        ],
        hook_schema: HookSchema::Phoenix,
        compile_skill_scripts: true,
        reject_empty_always_on: true,
        stubs: vec![
            (
                "scripts/README.md".to_string(),
                "<!-- c7: deterministic helpers, run as `python3 scripts/<name>.py`. \
                 Add one by emitting scripts/<name>.py. -->\n"
                    .to_string(),
            ),
            (
                "sub_agents/README.md".to_string(),
                "<!-- c5: delegated Phoenix agent roles, each spawned in its OWN context. Add \
                 one as sub_agents/<name>/AGENT.md with frontmatter `mode: subagent` and \
                 `description:`. -->\n"
                    .to_string(),
            ),
            (
                "phoenix-hooks.json".to_string(),
                "{\n  \"hooks\": []\n}\n".to_string(),
            ),
            (
                "skills/README.md".to_string(),
                "<!-- c6: reusable workflows. Add one as skills/<name>/SKILL.md with frontmatter \
                 `name:` matching the directory and a `description:`. -->\n"
                    .to_string(),
            ),
        ],
    }
}

/// The OpenCode surface: the framework the published method was first written against.
pub fn opencode_surface() -> SurfaceSpec {
    SurfaceSpec {
        name: "opencode".to_string(),
        always_on: vec![
            "systemprompt.md".to_string(),
            "guardrails.md".to_string(),
            "LongTermMEMORY.md".to_string(),
            "tool_descriptions/tool_guidance.md".to_string(),
        ],
        always_on_max: 24_000,
        always_on_cap_reason: "every token here competes with the agent's own output budget"
            .to_string(),
        skill_dir: "skills".to_string(),
        skill_name_rule: SkillNameRule::MustMatch,
        trigger_hint: "Fix it by adding a trigger line naming `{name}` to systemprompt.md or \
                       guardrails.md, e.g. \"When <the situation this skill handles>, load the \
                       `{name}` skill.\""
            .to_string(),
        autotrigger_file: "guardrails.md".to_string(),
        trigger_line: "- When {desc}, load the `{name}` skill.\n".to_string(),
        subagent_requires_mode: true,
        plugin_dir: Some("plugin".to_string()),
        hooks_file: None,
        hook_events: Vec::new(),
        hook_schema: HookSchema::ClaudeCode,
        compile_skill_scripts: false,
        reject_empty_always_on: false,
        stubs: vec![
            (
                "scripts/README.md".to_string(),
                "<!-- c7: deterministic helpers, run as `python3 scripts/<name>.py`. \
                 Add one by emitting scripts/<name>.py. -->\n"
                    .to_string(),
            ),
            (
                "sub_agents/README.md".to_string(),
                "<!-- c5: delegated subagents, invoked with the `task` tool in their OWN context. \
                 Add one as sub_agents/<name>/AGENT.md with frontmatter `mode: subagent` and \
                 `description:`. -->\n"
                    .to_string(),
            ),
            (
                "plugin/README.md".to_string(),
                "<!-- c8: OpenCode plugins. Acts INSIDE the tool loop -- the only lever that can \
                 enforce something the model cannot skip. Add one as plugin/<name>.ts. -->\n"
                    .to_string(),
            ),
            (
                "skills/README.md".to_string(),
                "<!-- c6: reusable workflows loaded on demand via the `skill` tool. Add one as \
                 skills/<name>/SKILL.md with frontmatter `name:` matching the directory and a \
                 `description:`. -->\n"
                    .to_string(),
            ),
        ],
    }
}

/// The Codex surface: one always-on file, skills under `.agents/skills`, and a hooks file.
pub fn codex_surface() -> SurfaceSpec {
    SurfaceSpec {
        name: "codex".to_string(),
        always_on: vec!["AGENTS.md".to_string()],
        always_on_max: 8_000,
        always_on_cap_reason:
            "AGENTS.md is injected whole into EVERY turn, and codex additionally truncates it \
             silently at 32,768 bytes"
                .to_string(),
        skill_dir: ".agents/skills".to_string(),
        skill_name_rule: SkillNameRule::OverridesDir,
        trigger_hint: "Fix it by adding a trigger line naming `{name}` to AGENTS.md, e.g. \"When \
                       <the situation this skill handles>, read .agents/skills/{name}/SKILL.md \
                       and follow it.\""
            .to_string(),
        autotrigger_file: "AGENTS.md".to_string(),
        trigger_line: "- When {desc}, read .agents/skills/{name}/SKILL.md and follow it.\n"
            .to_string(),
        subagent_requires_mode: false,
        plugin_dir: None,
        hooks_file: Some(".codex/hooks.json".to_string()),
        hook_events: vec![
            "PreToolUse".to_string(),
            "PostToolUse".to_string(),
            "PermissionRequest".to_string(),
            "PreCompact".to_string(),
            "PostCompact".to_string(),
            "SessionStart".to_string(),
            "SubagentStart".to_string(),
            "SubagentStop".to_string(),
            "UserPromptSubmit".to_string(),
            "Stop".to_string(),
        ],
        hook_schema: HookSchema::ClaudeCode,
        compile_skill_scripts: true,
        reject_empty_always_on: true,
        stubs: vec![
            (
                "scripts/README.md".to_string(),
                "<!-- c7: deterministic helpers, run as `python3 scripts/<name>.py`. \
                 Add one by emitting scripts/<name>.py. -->\n"
                    .to_string(),
            ),
            (
                "sub_agents/README.md".to_string(),
                "<!-- c5: delegated codex agent roles, each spawned in its OWN context. Add one as \
                 sub_agents/<name>/AGENT.md with frontmatter `description:`; the runner installs \
                 it as a [agents.<name>] role. -->\n"
                    .to_string(),
            ),
            (
                ".codex/README.md".to_string(),
                "<!-- c8: codex lifecycle hooks -- the only lever that acts INSIDE the tool loop, \
                 so the model cannot skip it. Add ONE file, .codex/hooks.json, Claude-Code hook \
                 schema: {\"hooks\": {\"PostToolUse\": [{\"matcher\": \"Bash\", \"hooks\": \
                 [{\"type\": \"command\", \"command\": \"...\"}]}]}}. A PostToolUse command that \
                 prints '{\"decision\":\"block\",\"reason\":\"...\"}' feeds the reason back to the \
                 model. -->\n"
                    .to_string(),
            ),
            (
                ".agents/skills/README.md".to_string(),
                "<!-- c6: reusable workflows. Add one as .agents/skills/<name>/SKILL.md with YAML \
                 frontmatter: `description:` is REQUIRED (no frontmatter = skill silently \
                 dropped); `name:` is optional and must match the directory. Only \
                 name+description are advertised to the agent; the body is read on demand. -->\n"
                    .to_string(),
            ),
        ],
    }
}

/// Look a surface up by name.
pub fn surface_by_name(name: &str) -> Option<SurfaceSpec> {
    match name.trim().to_ascii_lowercase().as_str() {
        "phoenix" => Some(phoenix_surface()),
        "opencode" | "oc" => Some(opencode_surface()),
        "codex" | "cx" => Some(codex_surface()),
        _ => None,
    }
}

/// The names of every known surface.
pub fn surface_names() -> Vec<&'static str> {
    vec!["phoenix", "opencode", "codex"]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{always_on_text, is_allowed};

    #[test]
    fn the_phoenix_surface_is_coherent() {
        let surface = phoenix_surface();
        assert_eq!(surface.name, "phoenix");
        assert!(is_allowed(&surface, "phoenix-hooks.json"));
        assert!(!is_allowed(&surface, ".codex/hooks.json"));
        assert!(surface.hook_events.contains(&"pre_tool_use".to_string()));
    }

    #[test]
    fn the_always_on_text_is_the_concatenation() {
        let surface = phoenix_surface();
        let tree = crate::tree::HarnessTree::from([
            ("systemprompt.md".to_string(), "one".to_string()),
            ("guardrails.md".to_string(), "two".to_string()),
        ]);
        assert_eq!(always_on_text(&surface, &tree), "one\n\ntwo");
    }

    #[test]
    fn surfaces_are_addressable_by_name() {
        assert!(surface_by_name("phoenix").is_some());
        assert!(surface_by_name("oc").is_some());
        assert!(surface_by_name("nope").is_none());
        assert_eq!(surface_names().len(), 3);
    }
}
