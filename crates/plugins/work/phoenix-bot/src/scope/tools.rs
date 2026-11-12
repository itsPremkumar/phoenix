//! The tools a bot may reach.
//!
//! The tool registry belongs to the host: a plugin cannot grant itself a
//! tool. What the bot owns is the *request* — which toolsets it asks for — and
//! the report of what it was actually given.

/// The toolsets a bot asks for, and the ones it was given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotToolBinding {
    /// The toolsets the bot asked for.
    pub requested: Vec<String>,
    /// The toolsets the host granted.
    pub granted: Vec<String>,
    /// The toolsets the host refused.
    pub denied: Vec<String>,
}

impl BotToolBinding {
    /// Bind a bot's request against what the host granted.
    ///
    /// A requested toolset the host did not grant is *denied*, and is reported
    /// as such — not quietly dropped, which is how a bot ends up asking for a
    /// toolset it does not have and nobody can tell why.
    pub fn bind(requested: &[String], granted: &[String]) -> Self {
        let normalize = |value: &String| value.trim().to_ascii_lowercase();
        let requested: Vec<String> = requested
            .iter()
            .map(normalize)
            .filter(|value| !value.is_empty())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let granted: Vec<String> = granted
            .iter()
            .map(normalize)
            .filter(|value| !value.is_empty())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let denied = requested
            .iter()
            .filter(|value| !granted.contains(value))
            .cloned()
            .collect();
        Self {
            requested,
            granted,
            denied,
        }
    }

    /// Whether the bot may use every toolset it asked for.
    pub fn is_complete(&self) -> bool {
        self.denied.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn a_toolset_the_host_refused_is_reported() {
        let binding = BotToolBinding::bind(&names(&["terminal", "git"]), &names(&["terminal"]));
        assert_eq!(binding.denied, names(&["git"]));
        assert!(!binding.is_complete());
    }

    #[test]
    fn a_fully_granted_bot_is_complete() {
        let binding = BotToolBinding::bind(&names(&["terminal"]), &names(&["terminal", "git"]));
        assert!(binding.denied.is_empty());
        assert!(binding.is_complete());
    }
}
