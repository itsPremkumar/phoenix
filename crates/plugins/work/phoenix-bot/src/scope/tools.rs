#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotToolBinding {
    pub requested: Vec<String>,
    pub granted: Vec<String>,
    pub denied: Vec<String>,
}

impl BotToolBinding {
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
