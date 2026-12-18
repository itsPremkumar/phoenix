/// One bot's memory scope, parsed from its `metadata.memory_scope` declaration.
///
/// The declaration vocabulary is:
/// - `bot` / `private` / `own` - private to the bot; the key is `bot:<bot id>`
/// - `project:<id>` - shared by everything working in that project
/// - `shared:<name>` - shared by everything that names the same shared scope
/// - `workspace` / `global` - the operator's workspace scope, explicitly chosen
///
/// Anything else (absent, blank, an empty `project:`/`shared:` name, or an
/// unrecognized word) resolves to the default: private to the bot. The default
/// is deliberately *not* the workspace scope - two bots that declare nothing
/// must never silently share one memory.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum BotMemoryScope {
    #[default]
    Bot,
    Workspace,
    Project(String),
    Shared(String),
}

impl BotMemoryScope {
    /// The declaration a bot without an explicit `memory_scope` gets. It is
    /// persisted into the bot's metadata at creation, and `scope_key` expands
    /// it to `bot:<bot id>` using the bot's immutable id.
    pub const DEFAULT_DECLARED: &str = "bot";

    pub fn parse(declared: &str) -> Self {
        Self::parse_declared(declared).unwrap_or_default()
    }

    /// Parse a declaration, distinguishing "declared" from "fell back to the
    /// default": `None` means absent, blank, or unrecognized.
    pub fn parse_declared(declared: &str) -> Option<Self> {
        let trimmed = declared.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(id) = trimmed.strip_prefix("project:") {
            let id = id.trim();
            if id.is_empty() {
                return None;
            }
            return Some(Self::Project(id.to_string()));
        }
        if let Some(name) = trimmed.strip_prefix("shared:") {
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            return Some(Self::Shared(name.to_string()));
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "bot" | "private" | "own" => Some(Self::Bot),
            "workspace" | "global" => Some(Self::Workspace),
            _ => None,
        }
    }

    pub fn scope_key(&self, bot_id: &str) -> String {
        match self {
            Self::Bot => format!("bot:{bot_id}"),
            Self::Workspace => "workspace".to_string(),
            Self::Project(id) => format!("project:{id}"),
            Self::Shared(name) => format!("shared:{name}"),
        }
    }

    pub fn as_declared(&self) -> String {
        match self {
            Self::Bot => Self::DEFAULT_DECLARED.to_string(),
            Self::Workspace => "workspace".to_string(),
            Self::Project(id) => format!("project:{id}"),
            Self::Shared(name) => format!("shared:{name}"),
        }
    }

    pub fn is_private(&self) -> bool {
        matches!(self, Self::Bot)
    }

    /// Whether this scope is the operator's workspace scope. A bot may name it
    /// explicitly, but nothing may clear or overwrite it on the bot's behalf.
    pub fn is_operator_scope(&self) -> bool {
        matches!(self, Self::Workspace)
    }
}

/// Persist the default declaration into a bot's metadata.
///
/// Returns the metadata to store and whether it changed. An existing
/// non-blank `memory_scope` is preserved; every other object key is preserved.
/// Non-object metadata is returned untouched (the profile read already treats
/// it as "no declaration", and replacing it would destroy data).
pub fn with_persisted_memory_scope(
    metadata: Option<serde_json::Value>,
) -> (Option<serde_json::Value>, bool) {
    match metadata {
        None => (
            Some(serde_json::json!({ "memory_scope": BotMemoryScope::DEFAULT_DECLARED })),
            true,
        ),
        Some(serde_json::Value::Object(mut object)) => {
            let declared = object
                .get("memory_scope")
                .and_then(|value| value.as_str())
                .map(str::trim)
                .is_some_and(|value| !value.is_empty());
            if declared {
                (Some(serde_json::Value::Object(object)), false)
            } else {
                object.insert(
                    "memory_scope".to_string(),
                    serde_json::Value::String(BotMemoryScope::DEFAULT_DECLARED.to_string()),
                );
                (Some(serde_json::Value::Object(object)), true)
            }
        }
        Some(other) => (Some(other), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_undeclared_scope_is_private_to_the_bot() {
        assert_eq!(BotMemoryScope::parse(""), BotMemoryScope::Bot);
        assert_eq!(BotMemoryScope::parse("   "), BotMemoryScope::Bot);
        assert_eq!(BotMemoryScope::parse("nonsense"), BotMemoryScope::Bot);
        assert_eq!(
            BotMemoryScope::parse("").scope_key("bot-7"),
            "bot:bot-7",
            "two bots that declare nothing must not share one scope"
        );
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
    fn the_workspace_scope_is_only_reached_by_naming_it() {
        assert_eq!(BotMemoryScope::parse("workspace"), BotMemoryScope::Workspace);
        assert!(BotMemoryScope::parse("workspace").is_operator_scope());
        assert!(!BotMemoryScope::parse("bot").is_operator_scope());
    }

    #[test]
    fn an_empty_shared_name_is_not_a_shared_scope() {
        assert_eq!(BotMemoryScope::parse("shared:"), BotMemoryScope::Bot);
        assert_eq!(BotMemoryScope::parse("project:"), BotMemoryScope::Bot);
    }

    #[test]
    fn a_bot_without_metadata_persists_the_private_default() {
        let (metadata, changed) = with_persisted_memory_scope(None);
        assert!(changed);
        assert_eq!(
            metadata,
            Some(serde_json::json!({"memory_scope": "bot"})),
            "the default must be persisted so every surface reports one scope"
        );
    }

    #[test]
    fn persisting_the_default_keeps_every_other_metadata_key() {
        let (metadata, changed) = with_persisted_memory_scope(Some(
            serde_json::json!({"subagent_preset": "deep-research"}),
        ));
        assert!(changed);
        assert_eq!(
            metadata,
            Some(serde_json::json!({
                "subagent_preset": "deep-research",
                "memory_scope": "bot",
            }))
        );
    }

    #[test]
    fn an_explicit_scope_is_never_overwritten() {
        let declared = serde_json::json!({"memory_scope": "project:alpha"});
        let (metadata, changed) = with_persisted_memory_scope(Some(declared.clone()));
        assert!(!changed);
        assert_eq!(metadata, Some(declared));
    }

    #[test]
    fn a_blank_declaration_is_replaced_by_the_default() {
        let (metadata, changed) =
            with_persisted_memory_scope(Some(serde_json::json!({"memory_scope": "  "})));
        assert!(changed);
        assert_eq!(
            metadata,
            Some(serde_json::json!({"memory_scope": "bot"}))
        );
    }

    #[test]
    fn non_object_metadata_is_preserved_untouched() {
        let raw = serde_json::json!(["not", "an", "object"]);
        let (metadata, changed) = with_persisted_memory_scope(Some(raw.clone()));
        assert!(!changed);
        assert_eq!(metadata, Some(raw));
    }
}
