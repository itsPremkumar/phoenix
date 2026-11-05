//! Eight-Layer System Prompt Assembly Engine.

use super::templates::*;
use crate::domain::policy::Policy;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptRole {
    Router,
    Worker,
}

#[derive(Debug, Clone)]
pub struct PromptAssembler {
    custom_sections: HashMap<String, String>,
}

impl Default for PromptAssembler {
    fn default() -> Self {
        Self::new()
    }
}

impl PromptAssembler {
    pub fn new() -> Self {
        Self {
            custom_sections: HashMap::new(),
        }
    }

    pub fn with_custom_section(
        mut self,
        key: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        self.custom_sections.insert(key.into(), content.into());
        self
    }

    /// Assembles the complete prompt according to the 8-layer precedence rules.
    pub fn assemble(
        &self,
        role: PromptRole,
        env_vars: &HashMap<String, String>,
        policy: Option<&Policy>,
    ) -> String {
        let mut layers = Vec::with_capacity(8);

        // Layer 1: Shared Instructions & Role
        layers.push(SHARED_INSTRUCTIONS.trim());
        match role {
            PromptRole::Router => layers.push(ROUTER_DISPATCH_PROMPT.trim()),
            PromptRole::Worker => layers.push(WORKER_PROMPT.trim()),
        }

        // Layer 2: Team Sections (Communication, Scope, Delivery)
        let comm = self
            .custom_sections
            .get("team/communication")
            .map(|s| s.as_str())
            .unwrap_or(TEAM_COMMUNICATION_DEFAULT);
        layers.push(comm.trim());

        let scope = self
            .custom_sections
            .get("team/scope")
            .map(|s| s.as_str())
            .unwrap_or(TEAM_SCOPE_DEFAULT);
        layers.push(scope.trim());

        let delivery = self
            .custom_sections
            .get("team/delivery")
            .map(|s| s.as_str())
            .unwrap_or(TEAM_DELIVERY_DEFAULT);
        layers.push(delivery.trim());

        // Layer 3: Subscriptions & Short Replies
        layers.push("## Replies Protocol\nKeep messages strictly concise. Answer in the same thread where the request was received.");

        // Layer 4 & 5: Admission Guidelines (Router only)
        if role == PromptRole::Router {
            layers.push("## Admission & Gate Guidelines\nEvaluate every trigger against the active team policy rules. In observe mode, never dispatch unsolicited work.");
        }

        // Layer 6: Handoff Protocol
        layers.push("## Handoff & Attention\nIf a task exceeds your mandate scope or requires human choice, stop immediately and call the attention tool.");

        // Layer 7: Environment Variables
        let mut env_section = String::from("## Execution Environment\n");
        for (k, v) in env_vars {
            env_section.push_str(&format!("- `{k}`: {v}\n"));
        }
        layers.push(&env_section);

        // Layer 8: Versioned Policy & Rules (Router only)
        let mut policy_section = String::new();
        if let Some(p) = policy {
            policy_section.push_str(&format!(
                "## Team Policy (v{})\nAccept Mode: {:?}\nActive Rules:\n",
                p.version, p.accept_mode
            ));
            for rule in &p.rules {
                if rule.enabled {
                    policy_section.push_str(&format!(
                        "- **{}** ({}): {}\n",
                        rule.name, rule.id, rule.prompt_instruction
                    ));
                }
            }
            layers.push(&policy_section);
        }

        layers.join("\n\n---\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_prompt_assembly() {
        let assembler = PromptAssembler::new();
        let mut env = HashMap::new();
        env.insert("DSH_SUPERAGENT_DIR".into(), "/tmp/work/test-slug".into());

        let prompt = assembler.assemble(PromptRole::Worker, &env, None);
        assert!(prompt.contains("Attention Conservation"));
        assert!(prompt.contains("/tmp/work/test-slug"));
        assert!(prompt.contains("Delivery & Auto-Merge Rules"));
    }
}
