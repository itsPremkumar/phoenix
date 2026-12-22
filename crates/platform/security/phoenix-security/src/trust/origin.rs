use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    LoopRun,
    Product,
    Automation,
}

impl Origin {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::LoopRun => "loop_run",
            Origin::Product => "product",
            Origin::Automation => "automation",
        }
    }
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "loop_run" => Origin::LoopRun,
            "product" => Origin::Product,
            "automation" => Origin::Automation,
            _ => return None,
        })
    }

    #[must_use]
    pub fn all() -> [Origin; 3] {
        [Origin::LoopRun, Origin::Product, Origin::Automation]
    }
}

impl std::fmt::Display for Origin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateRequirement {
    Ungated,
    GatedUnlessGranted,
    Forbidden,
    Ask,
    Allow,
}

impl GateRequirement {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            GateRequirement::Ungated => "ungated",
            GateRequirement::GatedUnlessGranted => "gated_unless_granted",
            GateRequirement::Forbidden => "forbidden",
            GateRequirement::Ask => "ask",
            GateRequirement::Allow => "allow",
        }
    }

    #[must_use]
    pub fn is_forbidden(self) -> bool {
        matches!(self, GateRequirement::Forbidden)
    }

    #[must_use]
    pub fn needs_approval(self) -> bool {
        matches!(self, GateRequirement::Ask)
    }

    #[must_use]
    pub fn accepts_grant(self) -> bool {
        matches!(
            self,
            GateRequirement::GatedUnlessGranted | GateRequirement::Allow | GateRequirement::Ungated
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OriginGateMatrix {
    entries: BTreeMap<String, BTreeMap<String, GateRequirement>>,
}

impl OriginGateMatrix {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, capability: &str, origin: Origin, requirement: GateRequirement) {
        self.entries
            .entry(capability.to_string())
            .or_default()
            .insert(origin.as_str().to_string(), requirement);
    }

    pub fn set_all(&mut self, capability: &str, requirement: GateRequirement) {
        for origin in Origin::all() {
            self.set(capability, origin, requirement);
        }
    }

    #[must_use]
    pub fn requirement(&self, capability: &str, origin: Origin) -> GateRequirement {
        self.entries
            .get(capability)
            .and_then(|by_origin| by_origin.get(origin.as_str()))
            .copied()
            .unwrap_or(GateRequirement::Forbidden)
    }

    #[must_use]
    pub fn is_permitted(&self, capability: &str, origin: Origin) -> bool {
        !self.requirement(capability, origin).is_forbidden()
    }

    pub fn capabilities(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unclassified_capability_is_forbidden_at_every_origin() {
        let matrix = OriginGateMatrix::new();
        for origin in Origin::all() {
            assert!(
                matrix.requirement("shell_exec", origin).is_forbidden(),
                "{origin:?} should forbid an unclassified capability"
            );
            assert!(!matrix.is_permitted("shell_exec", origin));
        }
    }

    #[test]
    fn a_capability_classified_at_one_origin_is_still_forbidden_at_another() {
        let mut matrix = OriginGateMatrix::new();
        matrix.set("shell_exec", Origin::LoopRun, GateRequirement::Ask);
        assert_eq!(
            matrix.requirement("shell_exec", Origin::LoopRun),
            GateRequirement::Ask
        );
        assert!(
            matrix
                .requirement("shell_exec", Origin::Automation)
                .is_forbidden(),
            "an automation must not inherit the loop run's permission"
        );
    }

    #[test]
    fn setting_every_origin_classifies_the_capability_everywhere() {
        let mut matrix = OriginGateMatrix::new();
        matrix.set_all("memory_read", GateRequirement::Ungated);
        for origin in Origin::all() {
            assert_eq!(
                matrix.requirement("memory_read", origin),
                GateRequirement::Ungated
            );
        }
    }

    #[test]
    fn the_gate_requirements_report_what_they_mean() {
        assert!(GateRequirement::Forbidden.is_forbidden());
        assert!(!GateRequirement::Forbidden.needs_approval());
        assert!(GateRequirement::Ask.needs_approval());
        assert!(GateRequirement::GatedUnlessGranted.accepts_grant());
        assert!(!GateRequirement::Ask.accepts_grant());
    }

    #[test]
    fn the_matrix_round_trips_through_json() {
        let mut matrix = OriginGateMatrix::new();
        matrix.set("memory_write", Origin::Product, GateRequirement::Ask);
        let rendered = serde_json::to_string(&matrix).unwrap();
        let parsed: OriginGateMatrix = serde_json::from_str(&rendered).unwrap();
        assert_eq!(
            parsed.requirement("memory_write", Origin::Product),
            GateRequirement::Ask
        );
        assert!(parsed
            .requirement("memory_write", Origin::LoopRun)
            .is_forbidden());
    }
}
