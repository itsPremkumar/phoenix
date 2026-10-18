//! Safe specialist focus profiles shared by agent execution and orchestration.

use serde::{Deserialize, Serialize};

/// Narrow specialist focus profiles. A role never changes a task's tool permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialistRole {
    General,
    Researcher,
    Planner,
    Architect,
    Coder,
    Reviewer,
    Tester,
}

impl SpecialistRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Researcher => "researcher",
            Self::Planner => "planner",
            Self::Architect => "architect",
            Self::Coder => "coder",
            Self::Reviewer => "reviewer",
            Self::Tester => "tester",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "general" => Self::General,
            "researcher" => Self::Researcher,
            "planner" => Self::Planner,
            "architect" => Self::Architect,
            "coder" => Self::Coder,
            "reviewer" => Self::Reviewer,
            "tester" => Self::Tester,
            _ => return None,
        })
    }

    pub fn instruction(self) -> &'static str {
        match self {
            Self::General => "Handle the assigned task directly and report limitations.",
            Self::Researcher => "Focus on gathering and comparing relevant information; distinguish observed facts from assumptions.",
            Self::Planner => "Focus on decomposing the requested outcome into ordered, independently checkable steps.",
            Self::Architect => "Focus on system boundaries, interfaces, failure modes, and compatibility.",
            Self::Coder => "Focus on implementation details; only use mutation tools if they are actually available and authorized.",
            Self::Reviewer => "Focus on finding concrete defects, security issues, and missing verification; do not edit unless authorized tools exist.",
            Self::Tester => "Focus on reproducible checks and observed results; do not claim a check ran unless it actually did.",
        }
    }
}
