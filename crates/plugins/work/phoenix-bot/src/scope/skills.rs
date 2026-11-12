//! The skills a bot may use.
//!
//! The skill *library* lives in `phoenix-skills` and owns every skill on the
//! machine. The bot owns one thing about skills: which of them it may use.
//!
//! A bot that declares a skill the library does not have is a broken bot, and
//! the fleet should say so rather than quietly running with one fewer skill
//! than it asked for.

/// Which skills a bot may use, and what the library can actually give it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotSkillBinding {
    /// The skills the bot may use. `None` means unrestricted — the bot may use
    /// every skill the library has.
    pub allowed: Option<Vec<String>>,
    /// The declared skills the library does not have.
    pub unknown: Vec<String>,
    /// Whether the bot asked for no restriction at all.
    pub unrestricted: bool,
}

impl BotSkillBinding {
    /// Bind a bot's declared skills against the library.
    ///
    /// The names are matched case-insensitively, the way the skill library
    /// names them, and the list is sorted so two bots with the same skills
    /// have the same binding.
    pub fn bind(declared: &[String], unrestricted: bool, available: &[String]) -> Self {
        if unrestricted {
            return Self {
                allowed: None,
                unknown: Vec::new(),
                unrestricted: true,
            };
        }
        let mut allowed = Vec::with_capacity(declared.len());
        let mut unknown = Vec::new();
        for name in declared {
            let name = name.trim().to_ascii_lowercase();
            if name.is_empty() {
                continue;
            }
            if available
                .iter()
                .any(|candidate| candidate.trim().to_ascii_lowercase() == name)
            {
                if !allowed.contains(&name) {
                    allowed.push(name);
                }
            } else if !unknown.contains(&name) {
                unknown.push(name);
            }
        }
        allowed.sort();
        unknown.sort();
        Self {
            allowed: Some(allowed),
            unknown,
            unrestricted: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn a_declared_skill_the_library_has_is_allowed() {
        let binding = BotSkillBinding::bind(&names(&["Rust"]), false, &names(&["rust", "sql"]));
        assert_eq!(binding.allowed, Some(names(&["rust"])));
        assert!(binding.unknown.is_empty());
    }

    #[test]
    fn a_declared_skill_the_library_does_not_have_is_reported() {
        let binding = BotSkillBinding::bind(&names(&["rust", "brainfuck"]), false, &names(&["rust"]));
        assert_eq!(binding.unknown, names(&["brainfuck"]));
    }

    #[test]
    fn an_unrestricted_bot_is_unrestricted() {
        let binding = BotSkillBinding::bind(&names(&["rust"]), true, &names(&["rust"]));
        assert!(binding.unrestricted);
        assert_eq!(binding.allowed, None);
    }
}
