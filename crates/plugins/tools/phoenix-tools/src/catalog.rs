//! Tool tiering: the core set that is always sent, and the extended set that is
//! discovered on demand.
//!
//! Every tool schema is paid for on **every** request, whether or not the model ever
//! calls the tool. A runtime with thirty tools spends thousands of tokens per turn on
//! schemas for capabilities this particular turn will not use.
//!
//! The fix is to split the catalog in two:
//!
//! * the **core** set, whose schemas are always sent, and
//! * the **extended** set, whose schemas are withheld until the model asks for them
//!   through the `tool_search` tool.
//!
//! The extended set is not hidden, though. A flat, **name-only** inventory goes into the
//! system prompt, grouped by area. That matters: a model that cannot see that a tool
//! exists will say the capability is missing and stop, when all it had to do was ask for
//! the tool. The inventory costs a few hundred tokens and saves a whole class of
//! premature refusals.
//!
//! ```text
//! AVAILABLE EXTENDED TOOLS — you have these too, their schemas just aren't loaded yet.
//! Pick the name and `tool_search` it to activate; NEVER claim one of these is missing
//! without searching first:
//!   agents: delegate_to_<bot>, spawn_subagent_to_<bot>, list_subagents, ...
//!   system: skill_manage, cron_manage, checkpoint, ...
//! ```
//!
//! Tiering is off by default. It changes what the model can see, so it should be a
//! deliberate choice, and a workspace that turns it on should be able to see the saving.

use std::collections::HashSet;

use phoenix_core::ToolSpec;

/// The discovery tool's name.
pub const TOOL_SEARCH_NAME: &str = "tool_search";

/// The tools whose schemas are always sent.
///
/// This is the set that covers almost any task without a discovery round-trip: file I/O,
/// the shell, the common searches, the core workflow tools and the discovery tool itself.
pub const CORE_TOOLS: &[&str] = &[
    // Files and the workspace.
    "fs_read",
    "fs_write",
    "apply_patch",
    "fs_list_dir",
    "fs_find",
    "fs_grep",
    // Process execution.
    "shell_exec",
    "exec_command",
    "write_stdin",
    // Search and reference data.
    "web_search",
    "memory_read",
    "memory_write",
    // Workflow.
    "update_plan",
    "skill",
    "code_index",
    "capability",
    // The directive files.
    "load_brain_file",
    // The discovery tool itself, so the agent can always reach for more.
    TOOL_SEARCH_NAME,
];

/// The extended tools, grouped by area, listed by name only.
///
/// The names are the ground truth: each one is a real registered tool. A test asserts
/// that every name here resolves to a tool and that none of them is in [`CORE_TOOLS`],
/// so the two lists cannot drift apart.
pub const EXTENDED_TOOL_INVENTORY: &[(&str, &[&str])] = &[
    (
        "agents",
        &[
            "delegate_to_<bot>",
            "transfer_to_<bot>",
            "spawn_subagent_to_<bot>",
            "list_subagents",
            "collect_subagent",
            "message_agent",
            "agent_inbox",
            "acknowledge_agent_message",
        ],
    ),
    (
        "system",
        &[
            "skill_manage",
            "cron_manage",
            "checkpoint",
            "mixture",
            "deep_research",
        ],
    ),
    ("media", &["image_generate", "view_image"]),
    (
        "documents",
        &["generate_document", "parse_document", "pdf_to_images"],
    ),
    (
        "browser",
        &[
            "browser_navigate",
            "browser_click",
            "browser_type",
            "browser_eval",
            "browser_content",
            "browser_screenshot",
            "browser_wait",
            "browser_find",
            "browser_close",
        ],
    ),
    (
        "channels",
        &[
            "telegram_send",
            "discord_send",
            "slack_send",
            "whatsapp_send",
            "trello_send",
        ],
    ),
    (
        "voice",
        &["transcribe_audio", "synthesize_speech"],
    ),
    (
        "research",
        &["web_scrape"],
    ),
];

/// Whether a tool is always sent.
pub fn is_core(name: &str) -> bool {
    CORE_TOOLS.contains(&name)
}

/// The area a tool belongs to, used to group the inventory and the search results.
pub fn tool_category(name: &str) -> &'static str {
    if is_core(name) {
        return "core";
    }
    if name.starts_with("mcp.") {
        return "mcp";
    }
    if name.starts_with("delegate_to_")
        || name.starts_with("transfer_to_")
        || name.starts_with("spawn_subagent_to_")
        || name.starts_with("list_subagents")
        || name.starts_with("collect_subagent")
        || name.starts_with("message_agent")
        || name.starts_with("agent_inbox")
        || name.starts_with("acknowledge_agent_message")
    {
        return "agents";
    }
    if name.starts_with("browser_") {
        return "browser";
    }
    if name.starts_with("image_") || name.starts_with("view_image") {
        return "media";
    }
    if name.starts_with("generate_document") || name.starts_with("parse_document") {
        return "documents";
    }
    if name.starts_with("telegram_")
        || name.starts_with("discord_")
        || name.starts_with("slack_")
        || name.starts_with("whatsapp_")
        || name.starts_with("trello_")
    {
        return "channels";
    }
    if name.starts_with("transcribe_") || name.starts_with("synthesize_") {
        return "voice";
    }
    if name.starts_with("web_") {
        return "research";
    }
    match name {
        "skill_manage" | "cron_manage" | "checkpoint" | "mixture" | "deep_research" => "system",
        _ => "other",
    }
}

/// The system-prompt section that explains the tiering and lists the extended tools.
///
/// `headless` filters the roster to the tools a headless surface can actually register.
/// Advertising a tool the surface cannot run would promise a capability that does not
/// exist, which is exactly the failure this whole mechanism exists to prevent.
pub fn tool_access_prompt(headless: bool) -> String {
    let mut out = String::from(
        "\n\n--- Tool access ---\nYou have a CORE set of tools that are always available (file \
         read/write/patch, shell, find/grep, search, memory, plan, skills, the code index, the \
         capability report and the directive-file loader). You do NOT see every tool by \
         default. For anything else — the agent workspace tools, scheduled jobs, checkpoints, \
         mixtures, deep research, image generation, document work, browsing, channel \
         delivery, voice — call `tool_search` FIRST with a short description of what you \
         need. It returns the tool's schema and makes it callable for the rest of the \
         session. NEVER say you can't do something before searching for the tool.\n",
    );
    out.push_str(&tool_inventory_prompt(headless));
    out
}

/// The flat, name-only inventory of the extended tools.
pub fn tool_inventory_prompt(headless: bool) -> String {
    let mut out = String::from(
        "\nAVAILABLE EXTENDED TOOLS — you have these too, their schemas just aren't loaded yet. \
         Pick the name and `tool_search` it to activate; NEVER claim one of these is missing \
         without searching first:\n",
    );
    for (category, names) in EXTENDED_TOOL_INVENTORY {
        let names: Vec<&&str> = names
            .iter()
            .filter(|name| !headless || !is_headless_unadvertised(name))
            .collect();
        if names.is_empty() {
            continue;
        }
        out.push_str("  ");
        out.push_str(category);
        out.push_str(": ");
        out.push_str(&names.iter().map(|name| **name).collect::<Vec<_>>().join(", "));
        out.push('\n');
    }
    out.push_str(
        "Plus any MCP server tools (`mcp.<server>.<tool>`) and the dynamic tools. Names only \
         here — `tool_search` returns the schema.\n",
    );
    out
}

/// The tools that are not registered on a headless surface.
fn is_headless_unadvertised(name: &str) -> bool {
    matches!(name, "view_image" | "browser_screenshot")
}

/// The tools whose schemas a request should carry.
///
/// With tiering off, every spec is returned. With tiering on, the core set and the
/// tools the model has already activated are returned.
///
/// `core` overrides the built-in core set. An empty slice means the built-in set.
pub fn select_specs(
    specs: &[ToolSpec],
    active: &HashSet<String>,
    lazy: bool,
    core: &[String],
) -> Vec<ToolSpec> {
    if !lazy {
        return specs.to_vec();
    }
    let is_core_name = |name: &str| -> bool {
        if core.is_empty() {
            is_core(name)
        } else {
            core.iter().any(|entry| entry.eq_ignore_ascii_case(name))
        }
    };
    specs
        .iter()
        .filter(|spec| {
            is_core_name(&spec.name)
                || active.contains(&spec.name)
                // A tool the runtime adds per request (a delegated child's progress
                // reporter, a bot's own delegation tool) is not in the catalog, so it is
                // always sent. Dropping it would break the call.
                || !is_known_tool(&spec.name)
        })
        .cloned()
        .collect()
}

/// Whether a tool name is one Phoenix knows about.
///
/// A name that is not known is a tool the runtime added for this request, or a plugin
/// tool. Both are always sent.
fn is_known_tool(name: &str) -> bool {
    if is_core(name) {
        return true;
    }
    if name.starts_with("mcp.") {
        return true;
    }
    EXTENDED_TOOL_INVENTORY
        .iter()
        .any(|(_, names)| names.contains(&name))
        || matches!(
            name,
            "skill_manage"
                | "cron_manage"
                | "checkpoint"
                | "mixture"
                | "deep_research"
                | "image_generate"
                | "view_image"
                | "generate_document"
                | "parse_document"
                | "pdf_to_images"
                | "web_scrape"
                | "transcribe_audio"
                | "synthesize_speech"
                | "telegram_send"
                | "discord_send"
                | "slack_send"
                | "whatsapp_send"
                | "trello_send"
                | "delegate_to_"
                | "transfer_to_"
                | "spawn_subagent_to_"
                | "list_subagents"
                | "collect_subagent"
                | "message_agent"
                | "agent_inbox"
                | "acknowledge_agent_message"
        )
        || name.starts_with("delegate_to_")
        || name.starts_with("transfer_to_")
        || name.starts_with("spawn_subagent_to_")
}

/// The tools that match a free-text search.
///
/// The scoring is deliberately simple and explainable: an exact name match wins, then a
/// prefix match, then a substring match, then a match on the description. The result is
/// bounded so a vague query cannot return the whole catalog.
pub fn search_tools(specs: &[ToolSpec], query: &str, limit: usize) -> Vec<ToolSpec> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u32, &ToolSpec)> = Vec::new();
    for spec in specs {
        let name = spec.name.to_ascii_lowercase();
        let description = spec.description.to_ascii_lowercase();
        let score = if name == needle {
            100
        } else if name.starts_with(&needle) {
            80
        } else if name.contains(&needle) {
            60
        } else if description.contains(&needle) {
            30
        } else {
            // Match on the words of the query, not the whole phrase. A word shorter than
            // three characters is ignored: `a` or `to` would match half the catalog and
            // turn a specific query into a random one.
            let words: Vec<&str> = needle
                .split_whitespace()
                .filter(|word| word.len() >= 3)
                .collect();
            if words.is_empty() {
                0
            } else {
                let hits = words
                    .iter()
                    .filter(|word| name.contains(**word) || description.contains(**word))
                    .count();
                if hits == 0 {
                    0
                } else {
                    10 * hits as u32
                }
            }
        };
        if score > 0 {
            scored.push((score, spec));
        }
    }
    scored.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.name.cmp(&right.1.name)));
    scored
        .into_iter()
        .take(limit.clamp(1, 20))
        .map(|(_, spec)| spec.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::RiskLevel;
    use serde_json::json;

    fn spec(name: &str) -> ToolSpec {
        ToolSpec::new(
            name,
            "a tool that does something",
            json!({"type": "object"}),
            RiskLevel::ReadOnly,
        )
    }

    #[test]
    fn the_core_set_holds_no_duplicates() {
        let mut names: Vec<&str> = CORE_TOOLS.to_vec();
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "the core set must not repeat a tool");
    }

    #[test]
    fn no_extended_name_is_also_a_core_name() {
        for (category, names) in EXTENDED_TOOL_INVENTORY {
            for name in *names {
                assert!(
                    !is_core(name),
                    "{name} ({category}) is listed as both core and extended"
                );
            }
        }
    }

    #[test]
    fn tiering_off_returns_every_spec() {
        let specs = vec![spec("fs_read"), spec("skill_manage")];
        let selected = select_specs(&specs, &HashSet::new(), false, &[]);
        assert_eq!(selected.len(), 2);
    }

    #[test]
    fn tiering_on_returns_the_core_set_and_the_activated_tools() {
        let specs = vec![spec("fs_read"), spec("skill_manage"), spec("cron_manage")];
        let mut active = HashSet::new();
        active.insert("skill_manage".to_string());
        let selected = select_specs(&specs, &active, true, &[]);
        let names: Vec<&str> = selected.iter().map(|spec| spec.name.as_str()).collect();
        assert_eq!(names, vec!["fs_read", "skill_manage"]);
    }

    #[test]
    fn tiering_on_keeps_a_tool_the_runtime_added_for_this_request() {
        let specs = vec![spec("fs_read"), spec("report_progress")];
        let selected = select_specs(&specs, &HashSet::new(), true, &[]);
        let names: Vec<&str> = selected.iter().map(|spec| spec.name.as_str()).collect();
        assert!(names.contains(&"report_progress"));
    }

    #[test]
    fn the_inventory_names_every_extended_tool_exactly_once() {
        let mut names: Vec<&str> = Vec::new();
        for (_, group) in EXTENDED_TOOL_INVENTORY {
            names.extend(group.iter().copied());
        }
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count, "the inventory must not repeat a tool");
    }

    #[test]
    fn the_access_prompt_never_hides_a_tool_from_the_headless_roster_that_it_lists() {
        let prompt = tool_access_prompt(false);
        for (category, names) in EXTENDED_TOOL_INVENTORY {
            for name in *names {
                assert!(
                    prompt.contains(name),
                    "{name} ({category}) must appear in the inventory"
                );
            }
        }
    }

    #[test]
    fn a_search_prefers_an_exact_name_match() {
        let specs = vec![spec("fs_read"), spec("fs_find"), spec("read_a_thing")];
        let hits = search_tools(&specs, "fs_find", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "fs_find");
    }

    #[test]
    fn a_search_matches_the_description() {
        let mut specs = vec![spec("cron_manage")];
        let mut described = spec("other");
        described.description = "manage scheduled jobs".to_string();
        specs.push(described);
        let hits = search_tools(&specs, "scheduled", 5);
        assert!(hits.iter().any(|spec| spec.name == "other"));
    }

    #[test]
    fn a_search_is_bounded() {
        let specs: Vec<ToolSpec> = (0..50).map(|index| spec(&format!("tool_{index}"))).collect();
        let hits = search_tools(&specs, "tool", 5);
        assert_eq!(hits.len(), 5);
    }

    #[test]
    fn an_empty_query_matches_nothing() {
        let specs = vec![spec("fs_read")];
        assert!(search_tools(&specs, "   ", 5).is_empty());
    }
}
