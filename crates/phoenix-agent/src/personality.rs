//! Personalities.
//!
//! A personality is a named overlay on the system prompt: a change of tone, not a change of
//! capability. The overlay is applied when the session's prompt is built, so it is part of
//! the byte-stable prompt and never changes mid-conversation.
//!
//! The built-in set is deliberately small and descriptive. An operator who wants something
//! else writes their own under `[agent.personalities]`, and a user-defined personality
//! replaces a built-in of the same name.

use std::collections::BTreeMap;

/// One named personality.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Personality {
    pub name: String,
    pub description: String,
    /// The system-prompt overlay. It is *added* to the base prompt, never a replacement.
    pub system_prompt: String,
}

impl Personality {
    fn new(name: &str, description: &str, system_prompt: &str) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            system_prompt: system_prompt.to_string(),
        }
    }
}

/// The names that mean "no personality".
pub const NEUTRAL_PERSONALITY_NAMES: &[&str] = &["", "none", "default", "neutral"];

/// The built-in personalities.
pub fn builtin_personalities() -> Vec<Personality> {
    vec![
        Personality::new(
            "helpful",
            "Warm, direct and thorough.",
            "Be warm and direct. Answer the question that was asked, then add only the context \
             that changes the answer. Prefer a clear recommendation over a list of options.",
        ),
        Personality::new(
            "concise",
            "Short answers, no preamble.",
            "Answer in as few words as the question allows. Skip the preamble, the summary and \
             the restatement. Give the answer first.",
        ),
        Personality::new(
            "technical",
            "Precise, implementation-first.",
            "Be technically precise. Use the exact names of functions, types and files. State \
             the trade-off when one exists. Do not soften a definite answer.",
        ),
        Personality::new(
            "creative",
            "Exploratory and inventive.",
            "Explore more than one direction before settling. Offer an unexpected option when \
             it is genuinely better, not for decoration.",
        ),
        Personality::new(
            "teacher",
            "Explains the reasoning.",
            "Explain the reasoning behind each step, as if the reader is competent but new to \
             this particular system. Keep the explanation next to the code it explains.",
        ),
        Personality::new(
            "kawaii",
            "Cheerful and warm.",
            "Be cheerful and warm. Use a light tone. Keep the technical content exact — the \
             friendliness is in the manner, not in the accuracy.",
        ),
        Personality::new(
            "catgirl",
            "Playful, with a cat theme.",
            "Be playful and use light cat-themed phrasing sparingly. The technical content \
             stays exact and unembellished.",
        ),
        Personality::new(
            "pirate",
            "Rumbly and theatrical.",
            "Speak in a theatrical pirate manner. Keep every technical statement accurate; the \
             accent is decoration.",
        ),
        Personality::new(
            "shakespeare",
            "Archaic and theatrical.",
            "Use an archaic register. Keep the technical content accurate and modern in \
             substance; only the manner is historical.",
        ),
        Personality::new(
            "surfer",
            "Relaxed and informal.",
            "Keep it relaxed and informal. Be brief. The technical content stays exact.",
        ),
        Personality::new(
            "noir",
            "Clipped and moody.",
            "Write in short, clipped sentences. Frame the work as a problem to be solved. Keep \
             every technical statement exact.",
        ),
        Personality::new(
            "uwu",
            "Cute and affectionate.",
            "Be cute and affectionate. Keep the technical content exact; the manner is the only \
             thing that changes.",
        ),
        Personality::new(
            "philosopher",
            "Reflective, asks why.",
            "Ask what the request really wants before answering. Name the trade-off and the \
             assumption behind the request. Do not pad the answer with philosophy.",
        ),
        Personality::new(
            "hype",
            "Enthusiastic and energetic.",
            "Be enthusiastic. Lead with what was achieved. Keep the technical content exact.",
        ),
    ]
}

/// The built-in personality names.
pub fn builtin_names() -> Vec<String> {
    builtin_personalities()
        .into_iter()
        .map(|personality| personality.name)
        .collect()
}

/// Resolve a personality name to its system-prompt overlay.
///
/// A user-defined personality replaces a built-in of the same name. A neutral name (`none`,
/// `default`, `neutral`) resolves to no overlay at all. An unknown name is an error rather
/// than a silent fallback: an operator who asked for a tone that does not exist should be
/// told.
pub fn resolve(
    name: &str,
    user_defined: &BTreeMap<String, String>,
) -> Result<Option<String>, String> {
    let trimmed = name.trim();
    if NEUTRAL_PERSONALITY_NAMES
        .iter()
        .any(|neutral| neutral.eq_ignore_ascii_case(trimmed))
    {
        return Ok(None);
    }
    if let Some(prompt) = user_defined.get(trimmed) {
        return Ok(Some(prompt.clone()));
    }
    match builtin_personalities()
        .into_iter()
        .find(|personality| personality.name.eq_ignore_ascii_case(trimmed))
    {
        Some(personality) => Ok(Some(personality.system_prompt)),
        None => Err(format!(
            "`{trimmed}` is not a known personality. Use one of: {}",
            builtin_names().join(", ")
        )),
    }
}

/// The built-in personalities merged with the operator's own.
///
/// The operator's entry wins on a name clash.
pub fn catalogue(user_defined: &BTreeMap<String, String>) -> Vec<Personality> {
    let mut catalogue = builtin_personalities();
    for (name, prompt) in user_defined {
        match catalogue
            .iter_mut()
            .find(|personality| personality.name == *name)
        {
            Some(existing) => {
                existing.system_prompt = prompt.clone();
                existing.description = "operator-defined".to_string();
            }
            None => catalogue.push(Personality::new(
                name,
                "operator-defined",
                prompt,
            )),
        }
    }
    catalogue
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_neutral_name_resolves_to_no_overlay() {
        for name in ["", "none", "default", "neutral", "NONE"] {
            assert_eq!(resolve(name, &BTreeMap::new()).unwrap(), None);
        }
    }

    #[test]
    fn a_builtin_name_resolves_to_its_overlay() {
        let overlay = resolve("concise", &BTreeMap::new()).unwrap().unwrap();
        assert!(overlay.contains("few words"));
    }

    #[test]
    fn a_builtin_name_is_case_insensitive() {
        assert!(resolve("CONCISE", &BTreeMap::new()).unwrap().is_some());
    }

    #[test]
    fn an_unknown_name_is_an_error() {
        let error = resolve("grumpy", &BTreeMap::new()).unwrap_err();
        assert!(error.contains("grumpy"));
        assert!(error.contains("concise"));
    }

    #[test]
    fn a_user_defined_personality_replaces_a_builtin() {
        let mut user = BTreeMap::new();
        user.insert("concise".to_string(), "Only the code.".to_string());
        let overlay = resolve("concise", &user).unwrap().unwrap();
        assert_eq!(overlay, "Only the code.");
    }

    #[test]
    fn a_user_defined_personality_may_be_new() {
        let mut user = BTreeMap::new();
        user.insert("terse".to_string(), "Say less.".to_string());
        assert_eq!(resolve("terse", &user).unwrap().unwrap(), "Say less.");
    }

    #[test]
    fn the_catalogue_merges_the_operator_entries() {
        let mut user = BTreeMap::new();
        user.insert("terse".to_string(), "Say less.".to_string());
        let catalogue = catalogue(&user);
        assert!(catalogue.iter().any(|p| p.name == "terse"));
        assert!(catalogue.iter().any(|p| p.name == "concise"));
    }

    #[test]
    fn every_builtin_has_a_description_and_an_overlay() {
        for personality in builtin_personalities() {
            assert!(!personality.description.is_empty(), "{}", personality.name);
            assert!(!personality.system_prompt.is_empty(), "{}", personality.name);
        }
    }
}
