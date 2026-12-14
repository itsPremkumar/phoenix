use serde::{Deserialize, Serialize};

pub const SPEC_VERSION: u32 = 1;

pub const MAX_GOAL_BYTES: usize = 4 * 1024;
pub const MAX_SUCCESS_CRITERIA: usize = 32;
pub const MAX_SUCCESS_CRITERIA_BYTES: usize = 8 * 1024;
pub const MAX_OUTPUT_INSTRUCTIONS_BYTES: usize = 4 * 1024;
pub const MAX_NO_RESULT_TEXT_BYTES: usize = 2 * 1024;
pub const MAX_ALLOWED_CAPABILITIES: usize = 64;
pub const MAX_REQUIRED_SKILLS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum TurnExecutionPolicy {
    #[default]
    Restricted,
    MayRequestApproval,
    Unattended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionSpec {
    #[serde(default = "default_version")]
    pub version: u32,
    pub goal: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    #[serde(default)]
    pub output_instructions: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_result_text: Option<String>,
    #[serde(default)]
    pub policy: TurnExecutionPolicy,
    #[serde(default)]
    pub allowed_capabilities: Vec<String>,
    #[serde(default)]
    pub required_skills: Vec<String>,
}

fn default_version() -> u32 {
    SPEC_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecError {
    UnsupportedVersion {
        found: u32,
        expected: u32,
    },
    Empty {
        field: &'static str,
    },
    TooLarge {
        field: &'static str,
        size: usize,
        limit: usize,
    },
    TooMany {
        field: &'static str,
        count: usize,
        limit: usize,
    },
    CapabilityNotAllowed {
        capability: String,
    },
    SkillNotRequired {
        skill: String,
    },
}

impl std::fmt::Display for SpecError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpecError::UnsupportedVersion { found, expected } => write!(
                formatter,
                "the execution contract is version {found}, and this build understands {expected}"
            ),
            SpecError::Empty { field } => write!(formatter, "the `{field}` may not be empty"),
            SpecError::TooLarge { field, size, limit } => write!(
                formatter,
                "the `{field}` is {size} bytes, and the limit is {limit}"
            ),
            SpecError::TooMany {
                field,
                count,
                limit,
            } => write!(
                formatter,
                "the `{field}` has {count} entries, and the limit is {limit}"
            ),
            SpecError::CapabilityNotAllowed { capability } => write!(
                formatter,
                "the contract permits `{capability}`, which the job is not allowed to use"
            ),
            SpecError::SkillNotRequired { skill } => write!(
                formatter,
                "the contract requires the skill `{skill}`, which the job does not declare"
            ),
        }
    }
}

impl std::error::Error for SpecError {}

impl ExecutionSpec {
    pub fn new(goal: impl Into<String>) -> Self {
        Self {
            version: SPEC_VERSION,
            goal: goal.into(),
            success_criteria: Vec::new(),
            output_instructions: String::new(),
            no_result_text: None,
            policy: TurnExecutionPolicy::default(),
            allowed_capabilities: Vec::new(),
            required_skills: Vec::new(),
        }
    }

    pub fn preflight(
        &self,
        job_capabilities: &[String],
        job_required_skills: &[String],
    ) -> Result<(), SpecError> {
        if self.version != SPEC_VERSION {
            return Err(SpecError::UnsupportedVersion {
                found: self.version,
                expected: SPEC_VERSION,
            });
        }
        if self.goal.trim().is_empty() {
            return Err(SpecError::Empty { field: "goal" });
        }
        if self.goal.len() > MAX_GOAL_BYTES {
            return Err(SpecError::TooLarge {
                field: "goal",
                size: self.goal.len(),
                limit: MAX_GOAL_BYTES,
            });
        }
        if self.success_criteria.len() > MAX_SUCCESS_CRITERIA {
            return Err(SpecError::TooMany {
                field: "success_criteria",
                count: self.success_criteria.len(),
                limit: MAX_SUCCESS_CRITERIA,
            });
        }
        let criteria_bytes: usize = self.success_criteria.iter().map(|c| c.len()).sum();
        if criteria_bytes > MAX_SUCCESS_CRITERIA_BYTES {
            return Err(SpecError::TooLarge {
                field: "success_criteria",
                size: criteria_bytes,
                limit: MAX_SUCCESS_CRITERIA_BYTES,
            });
        }
        for criterion in &self.success_criteria {
            if criterion.trim().is_empty() {
                return Err(SpecError::Empty {
                    field: "success_criteria",
                });
            }
        }
        if self.output_instructions.len() > MAX_OUTPUT_INSTRUCTIONS_BYTES {
            return Err(SpecError::TooLarge {
                field: "output_instructions",
                size: self.output_instructions.len(),
                limit: MAX_OUTPUT_INSTRUCTIONS_BYTES,
            });
        }
        if let Some(text) = &self.no_result_text {
            if text.len() > MAX_NO_RESULT_TEXT_BYTES {
                return Err(SpecError::TooLarge {
                    field: "no_result_text",
                    size: text.len(),
                    limit: MAX_NO_RESULT_TEXT_BYTES,
                });
            }
        }
        if self.allowed_capabilities.len() > MAX_ALLOWED_CAPABILITIES {
            return Err(SpecError::TooMany {
                field: "allowed_capabilities",
                count: self.allowed_capabilities.len(),
                limit: MAX_ALLOWED_CAPABILITIES,
            });
        }
        if self.required_skills.len() > MAX_REQUIRED_SKILLS {
            return Err(SpecError::TooMany {
                field: "required_skills",
                count: self.required_skills.len(),
                limit: MAX_REQUIRED_SKILLS,
            });
        }
        for capability in &self.allowed_capabilities {
            if !job_capabilities.iter().any(|allowed| allowed == capability) {
                return Err(SpecError::CapabilityNotAllowed {
                    capability: capability.clone(),
                });
            }
        }
        for skill in &self.required_skills {
            if !job_required_skills.iter().any(|required| required == skill) {
                return Err(SpecError::SkillNotRequired {
                    skill: skill.clone(),
                });
            }
        }
        Ok(())
    }

    pub fn render_prompt(&self) -> String {
        let mut prompt = String::new();
        prompt.push_str("Goal:\n");
        prompt.push_str(self.goal.trim());
        prompt.push('\n');
        if !self.success_criteria.is_empty() {
            prompt.push_str("\nThis run is successful when every one of these holds:\n");
            for criterion in &self.success_criteria {
                prompt.push_str("- ");
                prompt.push_str(criterion.trim());
                prompt.push('\n');
            }
        }
        if !self.output_instructions.trim().is_empty() {
            prompt.push_str("\nOutput:\n");
            prompt.push_str(self.output_instructions.trim());
            prompt.push('\n');
        }
        if let Some(text) = &self.no_result_text {
            prompt.push_str(
                "\nIf there is nothing to report, reply with exactly this and nothing else:\n",
            );
            prompt.push_str(text.trim());
            prompt.push('\n');
        }
        prompt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> ExecutionSpec {
        let mut spec = ExecutionSpec::new("Report the open commitments");
        spec.success_criteria = vec!["Every open commitment is listed".to_string()];
        spec.output_instructions = "A short table.".to_string();
        spec.no_result_text = Some("No open commitments.".to_string());
        spec
    }

    #[test]
    fn a_well_formed_contract_passes_the_preflight() {
        assert!(spec().preflight(&[], &[]).is_ok());
    }

    #[test]
    fn an_empty_goal_is_refused() {
        let spec = ExecutionSpec::new("   ");
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::Empty { field: "goal" })
        ));
    }

    #[test]
    fn an_unknown_contract_version_is_refused() {
        let mut spec = spec();
        spec.version = 99;
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::UnsupportedVersion { found: 99, .. })
        ));
    }

    #[test]
    fn an_oversized_goal_is_refused() {
        let mut spec = spec();
        spec.goal = "x".repeat(MAX_GOAL_BYTES + 1);
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::TooLarge { field: "goal", .. })
        ));
    }

    #[test]
    fn too_many_success_criteria_are_refused() {
        let mut spec = spec();
        spec.success_criteria = (0..MAX_SUCCESS_CRITERIA + 1)
            .map(|index| format!("criterion {index}"))
            .collect();
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::TooMany {
                field: "success_criteria",
                ..
            })
        ));
    }

    #[test]
    fn a_contract_may_not_widen_the_jobs_capabilities() {
        let mut spec = spec();
        spec.allowed_capabilities = vec!["shell_exec".to_string()];
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::CapabilityNotAllowed { .. })
        ));
        assert!(spec.preflight(&["shell_exec".to_string()], &[]).is_ok());
    }

    #[test]
    fn a_contract_may_not_require_a_skill_the_job_does_not_declare() {
        let mut spec = spec();
        spec.required_skills = vec!["commitment-digest".to_string()];
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::SkillNotRequired { .. })
        ));
        assert!(spec
            .preflight(&[], &["commitment-digest".to_string()])
            .is_ok());
    }

    #[test]
    fn the_prompt_is_assembled_from_the_contract() {
        let prompt = spec().render_prompt();
        assert!(prompt.contains("Report the open commitments"));
        assert!(prompt.contains("Every open commitment is listed"));
        assert!(prompt.contains("A short table."));
        assert!(prompt.contains("No open commitments."));
    }

    #[test]
    fn a_contract_without_a_nothing_to_report_text_does_not_ask_for_one() {
        let mut spec = spec();
        spec.no_result_text = None;
        let prompt = spec.render_prompt();
        assert!(!prompt.contains("nothing to report"));
    }
}
