#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotSkillBinding {
    pub allowed: Option<Vec<String>>,
    pub unknown: Vec<String>,
    pub unrestricted: bool,
}

impl BotSkillBinding {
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
        let binding =
            BotSkillBinding::bind(&names(&["rust", "brainfuck"]), false, &names(&["rust"]));
        assert_eq!(binding.unknown, names(&["brainfuck"]));
    }

    #[test]
    fn an_unrestricted_bot_is_unrestricted() {
        let binding = BotSkillBinding::bind(&names(&["rust"]), true, &names(&["rust"]));
        assert!(binding.unrestricted);
        assert_eq!(binding.allowed, None);
    }
}
