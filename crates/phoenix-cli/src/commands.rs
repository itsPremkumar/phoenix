//! The slash command family.
//!
//! Alpha exposes 454 slash commands over 15 categories. Phoenix does not copy the count:
//! it exposes the commands that answer a question about *this* installation, and every
//! command names the subsystem it reads. A command that cannot answer from the terminal
//! says so instead of pretending.
//!
//! The registry is the single source of truth: the TUI's `/help`, the `/commands`
//! listing and the completion suggestions all read it.

use std::collections::BTreeMap;

/// One slash command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    /// The command's name, without the slash.
    pub name: &'static str,
    /// The category the command belongs to.
    pub category: &'static str,
    /// What the command answers.
    pub summary: &'static str,
}

/// Every command Phoenix answers in the terminal.
pub const COMMANDS: &[Command] = &[
    // Core.
    Command {
        name: "help",
        category: "core",
        summary: "list the commands",
    },
    Command {
        name: "commands",
        category: "core",
        summary: "list the commands by category",
    },
    Command {
        name: "model",
        category: "core",
        summary: "the model the turn uses",
    },
    Command {
        name: "approvals",
        category: "core",
        summary: "the pending approval",
    },
    Command {
        name: "diff",
        category: "core",
        summary: "the last turn's diff",
    },
    Command {
        name: "clear",
        category: "core",
        summary: "clear the transcript",
    },
    Command {
        name: "quit",
        category: "core",
        summary: "leave the terminal",
    },
    // Runtime.
    Command {
        name: "runtime",
        category: "runtime",
        summary: "the runtime's state",
    },
    Command {
        name: "doctor",
        category: "runtime",
        summary: "the local diagnostics",
    },
    Command {
        name: "features",
        category: "runtime",
        summary: "the configured capabilities",
    },
    Command {
        name: "failures",
        category: "runtime",
        summary: "the failure taxonomy",
    },
    // Work.
    Command {
        name: "goal",
        category: "goal",
        summary: "the goals and their plans",
    },
    Command {
        name: "plan",
        category: "goal",
        summary: "the plan of a goal",
    },
    Command {
        name: "projection",
        category: "goal",
        summary: "the measured shape of a plan",
    },
    Command {
        name: "contract",
        category: "goal",
        summary: "a goal's contract and its integrity",
    },
    Command {
        name: "jobs",
        category: "goal",
        summary: "the tracked jobs",
    },
    Command {
        name: "verify",
        category: "goal",
        summary: "what a goal's evidence supports",
    },
    // Memory.
    Command {
        name: "memory",
        category: "memory",
        summary: "the stored memories",
    },
    Command {
        name: "reminders",
        category: "memory",
        summary: "the reminders that are waiting",
    },
    Command {
        name: "procedures",
        category: "memory",
        summary: "the procedures and their verdicts",
    },
    Command {
        name: "utility",
        category: "memory",
        summary: "how useful the memories have been",
    },
    // Skills.
    Command {
        name: "skills",
        category: "skills",
        summary: "the installed skills",
    },
    // Workforce.
    Command {
        name: "bots",
        category: "workforce",
        summary: "the bot roster",
    },
    Command {
        name: "swarm",
        category: "workforce",
        summary: "the swarms",
    },
    Command {
        name: "board",
        category: "workforce",
        summary: "the inter-agent board",
    },
    // Provenance.
    Command {
        name: "artifacts",
        category: "provenance",
        summary: "the lineage of a file",
    },
    Command {
        name: "effects",
        category: "provenance",
        summary: "the side-effect journal",
    },
    Command {
        name: "checkpoints",
        category: "provenance",
        summary: "the git shadow checkpoints",
    },
    // Extensions.
    Command {
        name: "mcp",
        category: "extensions",
        summary: "the configured MCP servers",
    },
    Command {
        name: "tools",
        category: "extensions",
        summary: "the tools the model may call",
    },
    // Session.
    Command {
        name: "threads",
        category: "session",
        summary: "the persisted threads",
    },
    Command {
        name: "sessions",
        category: "session",
        summary: "the reachable sessions and the notes between them",
    },
    Command {
        name: "runs",
        category: "session",
        summary: "the runs of this thread",
    },
    Command {
        name: "context",
        category: "session",
        summary: "what this turn may read",
    },
];

/// The commands of one category.
pub fn of_category(category: &str) -> Vec<&'static Command> {
    COMMANDS
        .iter()
        .filter(|command| command.category == category)
        .collect()
}

/// The categories, in the order they are listed.
pub fn categories() -> Vec<&'static str> {
    let mut seen: Vec<&'static str> = Vec::new();
    for command in COMMANDS {
        if !seen.contains(&command.category) {
            seen.push(command.category);
        }
    }
    seen
}

/// The commands by category, in the order they are listed.
pub fn by_category() -> BTreeMap<&'static str, Vec<&'static Command>> {
    let mut grouped: BTreeMap<&'static str, Vec<&'static Command>> = BTreeMap::new();
    for command in COMMANDS {
        grouped.entry(command.category).or_default().push(command);
    }
    grouped
}

/// The command with the given name.
pub fn find(name: &str) -> Option<&'static Command> {
    let name = name.trim().trim_start_matches('/');
    COMMANDS.iter().find(|command| command.name == name)
}

/// The listing the `/commands` command prints.
pub fn listing() -> String {
    let mut out = String::new();
    for (category, commands) in by_category() {
        out.push_str(&format!("{category}:\n"));
        for command in commands {
            out.push_str(&format!("  /{} — {}\n", command.name, command.summary));
        }
        out.push('\n');
    }
    out
}

/// The one-line help.
pub fn help() -> String {
    let names = COMMANDS
        .iter()
        .map(|command| format!("/{}", command.name))
        .collect::<Vec<_>>()
        .join(", ");
    format!("commands: {names}. Ctrl-C interrupts the active turn; y/n answers a pending approval.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_in_exactly_one_category() {
        let mut seen = std::collections::BTreeSet::new();
        for command in COMMANDS {
            assert!(
                seen.insert(command.name),
                "{} is listed twice",
                command.name
            );
        }
        assert_eq!(seen.len(), COMMANDS.len());
    }

    #[test]
    fn a_command_is_found_with_or_without_the_slash() {
        assert_eq!(find("/help").map(|command| command.name), Some("help"));
        assert_eq!(find("help").map(|command| command.name), Some("help"));
        assert!(find("nope").is_none());
    }

    #[test]
    fn the_listing_names_every_command() {
        let listing = listing();
        for command in COMMANDS {
            assert!(
                listing.contains(&format!("/{}", command.name)),
                "{} is missing from the listing",
                command.name
            );
        }
    }
}
