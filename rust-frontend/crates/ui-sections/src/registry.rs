//! Registration of the shipped section renderers.

use ui_core::section::{SectionId, SectionRegistry};

use crate::shell::placeholder_section;

/// Navigation ids shipped in `config/ui.toml`, in rail order.
const SHIPPED_SECTIONS: [&str; 7] = [
    "chat",
    "bots",
    "projects",
    "kanban",
    "workflows",
    "memory",
    "settings",
];

/// Builds the registry of shipped sections.
///
/// Every id here must appear in `config/ui.toml`; `UiConfig::validate_navigation`
/// enforces the correspondence at startup. An id that is not valid kebab-case
/// is skipped, which the shell surfaces as a missing section and the
/// navigation test catches.
#[must_use]
pub fn registry() -> SectionRegistry {
    let mut registry = SectionRegistry::new();
    for id in SHIPPED_SECTIONS {
        if let Ok(id) = SectionId::new(id) {
            registry.register(id, placeholder_section);
        }
    }
    registry
}
