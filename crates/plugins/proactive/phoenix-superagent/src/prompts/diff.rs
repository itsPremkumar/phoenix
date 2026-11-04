//! Three-Way Prompt Diff Engine (Saved vs Old Default vs New Default).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffStatus {
    Unchanged,
    Customized,
    DefaultUpdated,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptDiffResult {
    pub section_key: String,
    pub status: DiffStatus,
    pub current_text: String,
    pub default_text: String,
    pub recorded_base_default: Option<String>,
}

pub struct PromptDiffEngine;

impl PromptDiffEngine {
    /// Compares a section's current customized text against the new default and base default.
    pub fn compute_diff(
        section_key: &str,
        current_text: &str,
        new_default_text: &str,
        base_default_text: Option<&str>,
    ) -> PromptDiffResult {
        if current_text == new_default_text {
            return PromptDiffResult {
                section_key: section_key.to_string(),
                status: DiffStatus::Unchanged,
                current_text: current_text.to_string(),
                default_text: new_default_text.to_string(),
                recorded_base_default: base_default_text.map(ToString::to_string),
            };
        }

        if let Some(base) = base_default_text {
            if base != new_default_text && current_text != base {
                // Both customized AND the underlying default has changed!
                return PromptDiffResult {
                    section_key: section_key.to_string(),
                    status: DiffStatus::DefaultUpdated,
                    current_text: current_text.to_string(),
                    default_text: new_default_text.to_string(),
                    recorded_base_default: Some(base.to_string()),
                };
            }
        }

        PromptDiffResult {
            section_key: section_key.to_string(),
            status: DiffStatus::Customized,
            current_text: current_text.to_string(),
            default_text: new_default_text.to_string(),
            recorded_base_default: base_default_text.map(ToString::to_string),
        }
    }
}
