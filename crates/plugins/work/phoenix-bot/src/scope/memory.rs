//! The bot's own memory partition.
//!
//! A bot that shares the owner's memory remembers everything the owner
//! remembers — and so does every other bot on that owner. That is not a bot
//! with a memory; that is a window onto someone else's.
//!
//! So a bot declares a scope, and the scope says whose memories are its own.

/// Where a bot's memories live.
///
/// The default is the owner's memory: a bot that has not been given a
/// partition of its own sees what the operator sees, and writes there.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum BotMemoryScope {
    /// The owner's own memory. The default.
    #[default]
    Workspace,
    /// A project's memory — the memory a project crew shares.
    Project(String),
    /// The bot's own private partition. Nothing else writes to it, and the
    /// owner's memories are still readable.
    Bot,
    /// A named partition, shared by every bot given the same name.
    Shared(String),
}

impl BotMemoryScope {
    /// The scope as a profile declares it.
    ///
    /// A declaration is one of:
    ///
    /// * `workspace` — the owner's memory. The default.
    /// * `project:<id>` — a project's memory.
    /// * `bot` — the bot's own private partition.
    /// * `shared:<name>` — a partition shared with other bots.
    ///
    /// An empty or unrecognised declaration is the workspace: a bot that
    /// cannot say what it wants does not get a partition of its own.
    pub fn parse(declared: &str) -> Self {
        let trimmed = declared.trim();
        if trimmed.is_empty() {
            return Self::Workspace;
        }
        if let Some(id) = trimmed.strip_prefix("project:") {
            let id = id.trim();
            if !id.is_empty() {
                return Self::Project(id.to_string());
            }
            return Self::Workspace;
        }
        if let Some(name) = trimmed.strip_prefix("shared:") {
            let name = name.trim();
            if !name.is_empty() {
                return Self::Shared(name.to_string());
            }
            return Self::Workspace;
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "bot" | "private" | "own" => Self::Bot,
            _ => Self::Workspace,
        }
    }

    /// The scope key the memory service is given.
    ///
    /// The key is what the memory service partitions by, so it has to name the
    /// owner of the memories: `bot:<id>` for a private partition, and the
    /// shared names otherwise.
    pub fn scope_key(&self, bot_id: &str) -> String {
        match self {
            Self::Workspace => "workspace".to_string(),
            Self::Project(id) => format!("project:{id}"),
            Self::Bot => format!("bot:{bot_id}"),
            Self::Shared(name) => format!("shared:{name}"),
        }
    }

    /// The scope as it is written in a profile's metadata.
    pub fn as_declared(&self) -> String {
        match self {
            Self::Workspace => "workspace".to_string(),
            Self::Project(id) => format!("project:{id}"),
            Self::Bot => "bot".to_string(),
            Self::Shared(name) => format!("shared:{name}"),
        }
    }

    /// Whether the bot writes its memories to a partition of its own.
    ///
    /// A bot with its own partition still *reads* the owner's memories: it
    /// knows what the operator knows, and remembers what it did on its own.
    pub fn is_private(&self) -> bool {
        matches!(self, Self::Bot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_undeclared_scope_is_the_owners_memory() {
        assert_eq!(BotMemoryScope::parse(""), BotMemoryScope::Workspace);
        assert_eq!(BotMemoryScope::parse("   "), BotMemoryScope::Workspace);
        assert_eq!(BotMemoryScope::parse("nonsense"), BotMemoryScope::Workspace);
    }

    #[test]
    fn a_bot_scope_names_the_bot() {
        let scope = BotMemoryScope::parse("bot");
        assert!(scope.is_private());
        assert_eq!(scope.scope_key("bot-7"), "bot:bot-7");
    }

    #[test]
    fn the_shared_scopes_name_what_they_share() {
        assert_eq!(
            BotMemoryScope::parse("project:alpha").scope_key("bot-7"),
            "project:alpha"
        );
        assert_eq!(
            BotMemoryScope::parse("shared:research").scope_key("bot-7"),
            "shared:research"
        );
    }

    #[test]
    fn an_empty_shared_name_is_not_a_shared_scope() {
        assert_eq!(BotMemoryScope::parse("shared:"), BotMemoryScope::Workspace);
        assert_eq!(BotMemoryScope::parse("project:"), BotMemoryScope::Workspace);
    }
}
