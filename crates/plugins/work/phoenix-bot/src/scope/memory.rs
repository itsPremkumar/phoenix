#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum BotMemoryScope {
    #[default]
    Workspace,
    Project(String),
    Bot,
    Shared(String),
}

impl BotMemoryScope {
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

    pub fn scope_key(&self, bot_id: &str) -> String {
        match self {
            Self::Workspace => "workspace".to_string(),
            Self::Project(id) => format!("project:{id}"),
            Self::Bot => format!("bot:{bot_id}"),
            Self::Shared(name) => format!("shared:{name}"),
        }
    }

    pub fn as_declared(&self) -> String {
        match self {
            Self::Workspace => "workspace".to_string(),
            Self::Project(id) => format!("project:{id}"),
            Self::Bot => "bot".to_string(),
            Self::Shared(name) => format!("shared:{name}"),
        }
    }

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
