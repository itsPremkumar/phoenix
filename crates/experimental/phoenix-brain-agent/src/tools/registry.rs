use super::error::{Result, ToolError};
use super::r#trait::{Tool, ToolExecutionContext, ToolResult};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

const PARAM_ALIASES: &[(&str, &str, &str)] = &[
    ("grep", "query", "pattern"),
    ("glob", "query", "pattern"),
    ("read_file", "file", "path"),
    ("read_file", "file_path", "path"),
    ("read_file", "filepath", "path"),
    ("write_file", "file", "path"),
    ("write_file", "file_path", "path"),
    ("write_file", "filepath", "path"),
    ("edit_file", "file", "path"),
    ("edit_file", "file_path", "path"),
    ("edit_file", "filepath", "path"),
    ("edit_file", "old_string", "old_text"),
    ("edit_file", "new_string", "new_text"),
    ("doc_parser", "file", "path"),
    ("doc_parser", "file_path", "path"),
    ("write_file", "text", "content"),
    ("write_file", "body", "content"),
    ("bash", "cmd", "command"),
    ("web_search", "pattern", "query"),
    ("exa_search", "pattern", "query"),
    ("brave_search", "pattern", "query"),
    ("memory_search", "pattern", "query"),
];

fn normalize_tool_input(tool_name: &str, mut input: Value) -> Value {
    if let Some(obj) = input.as_object_mut() {
        for &(tool, wrong, correct) in PARAM_ALIASES {
            if tool == tool_name
                && !obj.contains_key(correct)
                && let Some(val) = obj.remove(wrong)
            {
                tracing::debug!(
                    "Normalized tool param: {}.{} → {}.{}",
                    tool_name,
                    wrong,
                    tool_name,
                    correct
                );
                obj.insert(correct.to_string(), val);
            }
        }
    }
    input
}

pub(crate) const MAX_ACTIVE_EXTENDED: usize = 24;

pub struct ToolRegistry {
    tools: RwLock<HashMap<String, Arc<dyn Tool>>>,
    session_active: RwLock<HashMap<uuid::Uuid, HashMap<String, u64>>>,
    activation_seq: std::sync::atomic::AtomicU64,
    skill_gate_enabled: bool,
    plan_gate_after_tool_calls: usize,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            tools: RwLock::new(HashMap::new()),
            session_active: RwLock::new(HashMap::new()),
            activation_seq: std::sync::atomic::AtomicU64::new(0),
            skill_gate_enabled: true,
            plan_gate_after_tool_calls: 12,
        }
    }

    pub fn set_plan_gate_after_tool_calls(&mut self, calls: usize) {
        self.plan_gate_after_tool_calls = calls;
    }

    pub fn set_skill_gate_enabled(&mut self, enabled: bool) {
        self.skill_gate_enabled = enabled;
    }

    pub fn activate_tools(&self, session_id: uuid::Uuid, names: impl IntoIterator<Item = String>) {
        use std::sync::atomic::Ordering;
        let mut map = self.session_active.write().unwrap();
        let set = map.entry(session_id).or_default();
        for name in names {
            let seq = self.activation_seq.fetch_add(1, Ordering::Relaxed);
            set.insert(name, seq);
        }
        if set.len() > MAX_ACTIVE_EXTENDED {
            let mut by_recency: Vec<(u64, String)> =
                set.iter().map(|(n, &s)| (s, n.clone())).collect();
            by_recency.sort_unstable_by_key(|&(s, _)| std::cmp::Reverse(s));
            for (_, name) in by_recency.into_iter().skip(MAX_ACTIVE_EXTENDED) {
                set.remove(&name);
            }
        }
    }

    pub fn active_tools(&self, session_id: uuid::Uuid) -> std::collections::HashSet<String> {
        self.session_active
            .read()
            .unwrap()
            .get(&session_id)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn register(&self, tool: Arc<dyn Tool>) {
        let name = tool.name().to_string();
        tracing::trace!("Registered tool: {}", name);
        self.tools.write().unwrap().insert(name, tool);
    }

    pub fn unregister(&self, name: &str) -> bool {
        self.tools.write().unwrap().remove(name).is_some()
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.read().unwrap().get(name).cloned()
    }

    pub fn halts_turn(&self, name: &str) -> bool {
        self.get(name).is_some_and(|tool| tool.halts_turn())
    }

    pub fn has_tool(&self, name: &str) -> bool {
        self.tools.read().unwrap().contains_key(name)
    }

    pub fn list_tools(&self) -> Vec<String> {
        self.tools.read().unwrap().keys().cloned().collect()
    }

    pub fn get_tool_definitions(&self) -> Vec<crate::provider::Tool> {
        self.collect_definitions(false, None)
    }

    pub fn get_tool_definitions_for_guest(&self) -> Vec<crate::provider::Tool> {
        self.collect_definitions(true, None)
    }

    pub fn get_tool_definitions_filtered(
        &self,
        active_extended: &std::collections::HashSet<String>,
    ) -> Vec<crate::provider::Tool> {
        self.collect_definitions(false, Some(active_extended))
    }

    pub fn get_tool_definitions_scoped(
        &self,
        active_extended: &std::collections::HashSet<String>,
        guest_scope: bool,
    ) -> Vec<crate::provider::Tool> {
        self.collect_definitions(guest_scope, Some(active_extended))
    }

    fn collect_definitions(
        &self,
        guest_scope: bool,
        lazy: Option<&std::collections::HashSet<String>>,
    ) -> Vec<crate::provider::Tool> {
        use crate::tools::catalog;
        self.tools
            .read()
            .unwrap()
            .values()
            .filter(|tool| {
                let name = tool.name();
                if guest_scope && !super::scope::guest_allows(name) {
                    return false;
                }
                match lazy {
                    Some(active) => catalog::is_core(name) || active.contains(name),
                    None => true,
                }
            })
            .map(|tool| crate::provider::Tool {
                name: tool.name().to_string(),
                description: tool.description().to_string(),
                input_schema: tool.input_schema(),
            })
            .collect()
    }

    pub fn search_tools(&self, query: &str, limit: usize) -> Vec<(String, String, String)> {
        use crate::tools::catalog;
        let q = query.to_ascii_lowercase();
        let terms: Vec<&str> = q.split_whitespace().filter(|t| t.len() > 1).collect();
        let mut scored: Vec<(i32, String, String, String)> = self
            .tools
            .read()
            .unwrap()
            .values()
            .filter(|tool| !catalog::is_core(tool.name()))
            .map(|tool| {
                let name = tool.name().to_string();
                let desc = tool.description().to_string();
                let category = catalog::tool_category(&name).to_string();
                let hay = format!("{name} {category} {desc}").to_ascii_lowercase();
                let mut score = 0i32;
                for term in &terms {
                    if name.to_ascii_lowercase().contains(term) {
                        score += 5;
                    } else if category.contains(term) {
                        score += 3;
                    } else if hay.contains(term) {
                        score += 1;
                    }
                }
                (score, name, category, desc)
            })
            .filter(|(score, ..)| *score > 0)
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, name, category, desc)| (name, category, desc))
            .collect()
    }

    pub fn definitions_for(
        &self,
        names: &std::collections::HashSet<String>,
    ) -> Vec<crate::provider::Tool> {
        self.tools
            .read()
            .unwrap()
            .values()
            .filter(|tool| names.contains(tool.name()))
            .map(|tool| crate::provider::Tool {
                name: tool.name().to_string(),
                description: tool.description().to_string(),
                input_schema: tool.input_schema(),
            })
            .collect()
    }

    pub async fn execute(
        &self,
        name: &str,
        input: Value,
        context: &ToolExecutionContext,
    ) -> Result<ToolResult> {
        let (tool, resolved_name) = match self.get(name) {
            Some(t) => (t, name.to_string()),
            None => {
                let registered = self.list_tools();
                match super::tool_name_heal::resolve_tool_name(name, &registered) {
                    Some(real) => {
                        tracing::warn!(
                            "Self-healed tool name: '{}' → '{}' (model called a near-miss name)",
                            name,
                            real
                        );
                        let t = self
                            .get(&real)
                            .ok_or_else(|| ToolError::NotFound(name.to_string()))?;
                        (t, real)
                    }
                    None => return Err(ToolError::NotFound(name.to_string())),
                }
            }
        };
        let name = resolved_name.as_str();

        if context.is_guest() && !super::scope::guest_allows(name) {
            tracing::info!(
                "Guest scope refused tool '{}' for session {}",
                name,
                context.session_id
            );
            return Ok(ToolResult::error(super::scope::guest_refusal(name)));
        }

        if !crate::tools::catalog::is_core(name) {
            self.activate_tools(context.session_id, [name.to_string()]);
        }

        let input = normalize_tool_input(name, input);

        tool.validate_input(&input)?;

        let plan_sid = context.plan_session_override.unwrap_or(context.session_id);
        match super::plan_gate::check_plan_gate(plan_sid, name, &tool.hints(), &input).await {
            super::plan_gate::GateDecision::Allow => {  }
            super::plan_gate::GateDecision::Deny(reason) => {
                tracing::info!("Plan gate denied tool '{}': session is plan-gated", name);
                return Ok(ToolResult::error(reason));
            }
            super::plan_gate::GateDecision::RequireApproval(reason) => {
                if context.auto_approve {
                    tracing::info!(
                        "Plan gate: allowing '{}' (already approved) — {}",
                        name,
                        reason
                    );
                } else {
                    tracing::info!(
                        "Plan gate requires approval for tool '{}': {}",
                        name,
                        reason
                    );
                    return Err(ToolError::ApprovalRequired(reason));
                }
            }
        }

        match super::plan_gate::check_plan_requirement(
            plan_sid,
            name,
            context.turn_tool_calls,
            self.plan_gate_after_tool_calls,
            context.plan_gate_exempt,
        )
        .await
        {
            super::plan_gate::GateDecision::Allow => {  }
            super::plan_gate::GateDecision::Deny(reason) => {
                tracing::info!(
                    "Plan requirement denied tool '{}' at {} calls this turn",
                    name,
                    context.turn_tool_calls
                );
                return Ok(ToolResult::error(reason));
            }
            super::plan_gate::GateDecision::RequireApproval(_) => {
            }
        }

        let verdict = super::skill_gate::check(
            context.session_id,
            name,
            &input,
            &context.working_directory,
            self.skill_gate_enabled,
        );
        if let super::skill_gate::GateVerdict::Block {
            skill,
            matched_path,
            body,
            globs,
        } = verdict
        {
            tracing::info!(
                "skill_gate: blocked '{}' — path '{}' matches skill '{}' (not loaded in context)",
                name,
                matched_path,
                skill
            );
            super::seen_skills::mark_seen(context.session_id, &skill);
            let content = format!(
                "[SKILL GATE] This call touches '{}' which matches skill '{}' (globs: {}), \
                 not loaded in the current session context. The full skill body follows. \
                 Read it, then re-issue the identical call.\n\n---\n\n{}",
                matched_path,
                skill,
                globs.join(", "),
                body
            );
            return Ok(ToolResult::error(content));
        }

        if tool.requires_approval() && !context.auto_approve {
            return Err(ToolError::ApprovalRequired(format!(
                "Tool '{}' requires approval before execution",
                name
            )));
        }

        tracing::debug!("Executing tool: {}", name);
        let is_md_write = tool
            .capabilities()
            .contains(&crate::tools::r#trait::ToolCapability::WriteFiles)
            && super::plan_gate::write_targets_session_md(plan_sid, &input).await;
        let result = tool.execute(input, context).await?;

        if result.success
            && is_md_write
            && let Err(error) = crate::utils::plan_files::sync_md_to_json(plan_sid).await
        {
            tracing::info!("Plan .md write refused by template guard");
            return Ok(ToolResult::error(error));
        }

        if result.success {
            tracing::debug!("Tool '{}' executed successfully", name);
        } else {
            tracing::warn!(
                "Tool '{}' failed: {:?}",
                name,
                result.error.as_deref().unwrap_or("unknown error")
            );
        }

        if result.success
            && name != "bash"
            && (tool
                .capabilities()
                .contains(&crate::tools::r#trait::ToolCapability::WriteFiles)
                || tool
                    .capabilities()
                    .contains(&crate::tools::r#trait::ToolCapability::SystemModification))
        {
            super::bash::note_environment_changed(context.session_id);
        }

        Ok(result)
    }

    pub fn count(&self) -> usize {
        self.tools.read().unwrap().len()
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}
