//! Specialist presets for Phoenix, Coder, Researcher, and Reviewer.

pub struct RolePreset {
    pub role: &'static str,
    pub display_name: &'static str,
    pub default_soul: &'static str,
    pub capabilities: &'static [&'static str],
    pub toolsets: &'static [&'static str],
    pub skills: &'static [&'static str],
}

pub(crate) const PHOENIX_PRESET: RolePreset = RolePreset {
    role: "general",
    display_name: "Phoenix AI Agent",
    default_soul: "You are Phoenix, an autonomous AI assistant and system supervisor.",
    capabilities: &[
        "autonomous_coordination",
        "task_orchestration",
        "multi_agent_dispatch",
        "self_healing",
    ],
    toolsets: &["all_tools", "terminal", "database", "git", "web_browse"],
    skills: &[
        "full_stack_delivery",
        "swarm_orchestration",
        "proactive_monitoring",
    ],
};

pub(crate) const CODER_PRESET: RolePreset = RolePreset {
    role: "coder",
    display_name: "Software Engineer",
    default_soul:
        "You are a senior software engineering specialist implementing tested, robust solutions.",
    capabilities: &[
        "code_generation",
        "refactoring",
        "debugging",
        "test_writing",
    ],
    toolsets: &["terminal", "file_read", "file_write", "git", "cargo"],
    skills: &[
        "rust_engineering",
        "python_development",
        "systems_architecture",
    ],
};

pub(crate) const RESEARCHER_PRESET: RolePreset = RolePreset {
    role: "researcher",
    display_name: "Deep Researcher",
    default_soul: "You are a research agent gathering facts, exploring codebases, and synthesizing documentation.",
    capabilities: &[
        "research",
        "summarize",
        "web_search",
        "document_analysis",
    ],
    toolsets: &["web_browse", "file_read", "search"],
    skills: &[
        "deep_research",
        "source_verification",
        "knowledge_synthesis",
    ],
};

pub(crate) const REVIEWER_PRESET: RolePreset = RolePreset {
    role: "reviewer",
    display_name: "Code Reviewer",
    default_soul:
        "You are a code review agent analyzing quality, correctness, and architectural integrity.",
    capabilities: &[
        "code_review",
        "security_audit",
        "style_compliance",
        "regression_testing",
    ],
    toolsets: &["git_diff", "file_read", "linter"],
    skills: &["vulnerability_analysis", "test_coverage", "api_audit"],
};

pub fn get_role_preset(role: &str) -> &'static RolePreset {
    match role.trim().to_ascii_lowercase().as_str() {
        "coder" => &CODER_PRESET,
        "researcher" => &RESEARCHER_PRESET,
        "reviewer" => &REVIEWER_PRESET,
        _ => &PHOENIX_PRESET,
    }
}

/// The toolsets every bot may use.
///
/// A bot works on cards, on projects and in rooms, so the tools for those
/// three concerns are part of every bot's scope. There is one implementation
/// of each, and a bot asks the same one the operator does.
pub const WORK_TOOLSETS: &[&str] = &["kanban", "projects", "messages", "collaboration"];

/// The toolsets a bot actually has.
///
/// A bot's own list wins over the preset's, and the work toolsets are always
/// present: a bot that created a card, a project or a room can use them.
pub fn effective_toolsets(raw_toolsets: &[String], preset: &RolePreset) -> Vec<String> {
    let mut toolsets: Vec<String> = if raw_toolsets.is_empty() {
        preset.toolsets.iter().map(|set| set.to_string()).collect()
    } else {
        raw_toolsets.to_vec()
    };
    for toolset in WORK_TOOLSETS {
        if !toolsets.iter().any(|declared| declared == toolset) {
            toolsets.push((*toolset).to_owned());
        }
    }
    toolsets
}
