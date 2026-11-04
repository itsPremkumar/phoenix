//! The skill contract: the shape the operator's skill list shows.
//!
//! A skill is a directory holding a `SKILL.md`. The runtime knows where each
//! one came from, whether it is installed, which tier the curator placed it
//! in and how often it was used; the contract publishes the subset the list
//! renders, plus the `enabled` flag the operator toggles.

use serde::{Deserialize, Serialize};

/// One skill, as the operator's list shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Whether the skill is installed and can be used.
    #[serde(default)]
    pub enabled: bool,
    /// The skill's version, when it declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Where the skill came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// The catalogue, as the operator's list reads it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkillCatalogue {
    pub skills: Vec<Skill>,
}

impl Skill {
    /// One skill, as the catalogue reads it.
    pub fn from_row(
        name: &str,
        description: &str,
        installed: bool,
        version: Option<&str>,
        source: Option<&str>,
    ) -> Skill {
        Skill {
            name: name.to_string(),
            description: description.to_string(),
            enabled: installed,
            version: version.map(|value| value.to_string()),
            source: source.map(|value| value.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_skill_is_enabled_and_a_missing_one_is_not() {
        let installed = Skill::from_row("release", "cut a release", true, None, Some("Project"));
        assert!(installed.enabled);
        assert_eq!(installed.name, "release");
        assert_eq!(installed.description, "cut a release");
        assert_eq!(installed.source.as_deref(), Some("Project"));
        assert_eq!(installed.version, None);

        let missing = Skill::from_row("notes", "", false, None, None);
        assert!(!missing.enabled);
    }

    #[test]
    fn the_catalogue_publishes_the_skills() {
        let catalogue = SkillCatalogue {
            skills: vec![Skill::from_row("a", "", true, None, None)],
        };
        let value = serde_json::to_value(&catalogue).unwrap();
        assert_eq!(value["skills"][0]["name"], "a");
        assert_eq!(value["skills"][0]["enabled"], true);
    }
}
