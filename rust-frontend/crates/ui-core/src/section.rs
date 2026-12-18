//! Section identifiers and the renderer registry used by the app shell.

use std::error::Error;
use std::fmt;

use crate::state::ScreenContext;

/// Renders one section into the shell body.
pub type SectionRenderer = fn(&mut ScreenContext<'_>);

/// A validated section identifier in kebab-case.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SectionId(String);

/// Errors produced when a section id is not valid kebab-case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionIdError {
    /// The id was empty.
    Empty,
    /// The id contained characters or separators kebab-case forbids.
    NotKebabCase {
        /// The rejected id.
        id: String,
    },
}

impl SectionId {
    /// Validates `value` as a non-empty kebab-case identifier.
    ///
    /// An id is one or more lowercase ASCII letters or digits, with segments
    /// joined by single hyphens and no leading or trailing hyphen.
    ///
    /// # Errors
    ///
    /// Returns [`SectionIdError::Empty`] for an empty value and
    /// [`SectionIdError::NotKebabCase`] for any other malformed id.
    pub fn new(value: &str) -> Result<Self, SectionIdError> {
        if value.is_empty() {
            return Err(SectionIdError::Empty);
        }
        if is_kebab_case(value) {
            Ok(Self(value.to_owned()))
        } else {
            Err(SectionIdError::NotKebabCase {
                id: value.to_owned(),
            })
        }
    }

    /// The identifier text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SectionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Display for SectionIdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("section id must not be empty"),
            Self::NotKebabCase { id } => {
                write!(formatter, "section id `{id}` must be kebab-case")
            }
        }
    }
}

impl Error for SectionIdError {}

/// Maps section ids to the renderer that draws them, in registration order.
#[derive(Debug, Clone, Default)]
pub struct SectionRegistry {
    entries: Vec<(SectionId, SectionRenderer)>,
}

impl SectionRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `renderer` for `id`, replacing any earlier renderer.
    ///
    /// New ids keep their registration position, which is the rail order.
    pub fn register(&mut self, id: SectionId, renderer: SectionRenderer) {
        if let Some((_, existing)) = self
            .entries
            .iter_mut()
            .find(|(existing, _)| *existing == id)
        {
            *existing = renderer;
            return;
        }
        self.entries.push((id, renderer));
    }

    /// Returns the renderer registered for `id`.
    #[must_use]
    pub fn resolve(&self, id: &SectionId) -> Option<SectionRenderer> {
        self.entries
            .iter()
            .find_map(|(existing, renderer)| (existing == id).then_some(*renderer))
    }

    /// Iterates over every registered id, in registration order.
    pub fn ids(&self) -> impl Iterator<Item = &SectionId> {
        self.entries.iter().map(|(id, _)| id)
    }
}

/// Whether `value` is non-empty kebab-case.
fn is_kebab_case(value: &str) -> bool {
    !value.starts_with('-')
        && !value.ends_with('-')
        && !value.contains("--")
        && value.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

#[cfg(test)]
mod tests {
    use super::{SectionId, SectionRegistry};
    use crate::state::ScreenContext;

    fn render(_ctx: &mut ScreenContext<'_>) {}

    #[test]
    fn accepts_kebab_case_ids() {
        for id in ["chat", "design-system", "run-2"] {
            assert!(SectionId::new(id).is_ok(), "`{id}` should be accepted");
        }
    }

    #[test]
    fn rejects_malformed_ids() {
        for id in [
            "",
            "Chat",
            "chat_bots",
            "-chat",
            "chat-",
            "chat--bots",
            "chat bots",
        ] {
            assert!(SectionId::new(id).is_err(), "`{id}` should be rejected");
        }
    }

    #[test]
    fn registry_keeps_registration_order_and_replaces_in_place() -> Result<(), super::SectionIdError>
    {
        let mut registry = SectionRegistry::new();
        registry.register(SectionId::new("chat")?, render);
        registry.register(SectionId::new("bots")?, render);
        registry.register(SectionId::new("chat")?, render);
        let ids: Vec<&str> = registry.ids().map(SectionId::as_str).collect();
        assert_eq!(ids, ["chat", "bots"]);
        Ok(())
    }
}
