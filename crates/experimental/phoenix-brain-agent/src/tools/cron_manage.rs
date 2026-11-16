use super::error::Result;
use super::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolResult};
use crate::shim::channels::target_resolver::{
    extract_session_target, is_session_target, is_target_url, resolve_target,
};
use crate::shim::db::models::CronJob;
use crate::shim::db::{CronJobPatch, CronJobRepository};
use async_trait::async_trait;
use serde_json::Value;

pub struct CronManageTool {
    repo: CronJobRepository,
}

impl CronManageTool {
    pub fn new(repo: CronJobRepository) -> Self {
        Self { repo }
    }
}

#[async_trait]
impl Tool for CronManageTool {
    fn name(&self) -> &str {
        "cron_manage"
    }

    fn description(&self) -> &str {
        "Manage scheduled cron jobs. Jobs run in isolated sessions with configurable provider/model. \
         Use 'create' to schedule a new job, 'list' to see all jobs, 'update' to change fields of an \
         existing job in place (only the fields you pass are touched), 'delete' to remove one, \
         'enable'/'disable' to toggle a job without deleting it. \
         Trigger-gated jobs can substitute their trigger's output into the prompt via the \
         {output}/{stdout}/{stderr}/{exit_code} placeholders."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["create", "list", "delete", "update", "enable", "disable", "test"],
                    "description": "Action to perform. 'test' triggers a job immediately (runs on next scheduler tick within 60s)"
                },
                "name": {
                    "type": "string",
                    "description": "Job name (required for create, optional new name for update)"
                },
                "cron": {
                    "type": "string",
                    "description": "Cron expression, 5-field: 'min hour dom mon dow'. Required for create, optional for update. Day-of-week is 1-7 = Sun-Sat (1=Sunday, 7=Saturday; 0 is INVALID) — prefer day NAMES (Sun, Mon..Sat, ranges like Mon-Fri) to avoid off-by-one mistakes. Month also accepts names (Jan-Mar). No @daily/@hourly macros. Examples: '0 9 * * *' (daily 9am), '*/30 * * * *' (every 30min), '0 9 * * Mon-Fri' (weekdays 9am), '0 22 * * Sun' (Sundays 10pm). The create/update reply shows the next run times — verify them."
                },
                "tz": {
                    "type": "string",
                    "description": "IANA timezone (default: UTC) — the schedule runs in this zone's local wall clock, DST-aware. Examples: America/New_York, Europe/London, Asia/Tokyo. An unknown zone is rejected."
                },
                "prompt": {
                    "type": "string",
                    "description": "Instructions for the agent to execute (required for create, optional for update; omitted on update keeps the existing prompt). When 'trigger_cmd' is set and the trigger FIRES, the placeholders {output}, {stdout}, {stderr} and {exit_code} are substituted into the prompt with the trigger's result; a prompt carrying no placeholder is passed through unchanged. A job with no trigger, and every non-firing outcome, pass the prompt through verbatim."
                },
                "provider": {
                    "type": "string",
                    "description": "Override provider (e.g. 'anthropic', 'openai'). Omit for current default. On update, pass an empty string to clear the override back to the default."
                },
                "model": {
                    "type": "string",
                    "description": "Override model (e.g. 'claude-sonnet-4-20250514'). Omit for provider default. On update, pass an empty string to clear the override."
                },
                "thinking": {
                    "type": "string",
                    "enum": ["off", "on", "budget"],
                    "description": "Thinking mode (default: off)"
                },
                "auto_approve": {
                    "type": "boolean",
                    "description": "Auto-approve tool executions (default: true for cron)"
                },
                "deliver_to": {
                    "type": "string",
                    "description": "Where to deliver results. Channel deliveries ('oc://telegram/...', 'oc://discord/...', 'oc://slack/...', 'oc://whatsapp/...', or legacy 'telegram:<chat>[:<thread>]') are PASSIVE output messages only and do not start an agent turn. Session deliveries ('oc://session/<uuid-or-prefix>' or legacy 'session:<uuid>') inject into the target session's message queue and trigger an ACTIVE TURN. Formats: an oc:// target URL or 'here' (deliver to this conversation's channel; refused on headless surfaces) — URLs are resolved ONCE at create/update time and the concrete target is baked into the job; or an HTTP(S) URL for webhook delivery. On update, pass an empty string to clear delivery."
                },
                "deliver_api_key": {
                    "type": "string",
                    "description": "Optional Bearer token for HTTP webhook delivery. Added as Authorization: Bearer <key> header when delivering to an HTTP(S) URL. On update, pass an empty string to clear it."
                },
                "job_id": {
                    "type": "string",
                    "description": "Job ID or name (required for delete/update/enable/disable)"
                },
                "enabled": {
                    "type": "boolean",
                    "description": "Whether the job is enabled (for create, default: true; for update, sets the enabled state)"
                },
                "confirm": {
                    "type": "boolean",
                    "description": "Must be true to actually delete a job. Without it, delete only shows job details as a safety check."
                },
                "trigger_cmd": {
                    "type": "string",
                    "description": "Optional pre-flight shell command. If output is empty / non-zero based on trigger_on, job execution is short-circuited (0 tokens). When the trigger FIRES and the job's prompt names one of {output}, {stdout}, {stderr}, {exit_code}, the command's result is substituted into the prompt. Every fire logs the payload size (output_bytes)."
                },
                "trigger_on": {
                    "type": "string",
                    "description": "Trigger condition: 'non_empty' (default, fires if stdout/stderr non-empty), 'exit_non_zero', 'exit_zero', 'regex:<pattern>', 'always'."
                },
                "set_goal": {
                    "type": "boolean",
                    "description": "If true, sets the active goal in the destination session when trigger condition fires. REQUIRES deliver_to to point to a session target ('oc://session/<uuid>' or 'session:<uuid>'). Refused for passive channel deliveries."
                },
                "goal_template": {
                    "type": "string",
                    "description": "Template formatting trigger output into goal/notification text. Interpolates {output}, {stdout}, {stderr}, {exit_code}."
                },
                "run_once": {
                    "type": "boolean",
                    "description": "One-shot job (#544): when true the job retires itself (enabled = 0) the moment it fires — the same dispatch-time advance that moves next_run_at disables it, so a spent one-shot reads disabled in list instead of staying armed until the same date next year. Encode a one-off reminder as a date-pinned expression (e.g. '30 14 21 9 *') plus run_once."
                }
            },
            "required": ["action"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![ToolCapability::SystemModification]
    }

    fn requires_approval_for_input(&self, input: &Value) -> bool {
        matches!(
            input.get("action").and_then(|v| v.as_str()),
            Some("create") | Some("update") | Some("delete") | Some("disable") | Some("test")
        )
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult> {
        let action = input
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("list");

        match action {
            "create" => self.create_job(&input, context).await,
            "list" => self.list_jobs().await,
            "delete" => self.delete_job(&input).await,
            "update" => self.update_job(&input, context).await,
            "enable" => self.toggle_job(&input, true).await,
            "disable" => self.toggle_job(&input, false).await,
            "test" => self.test_job(&input).await,
            unknown => Ok(ToolResult::error(format!(
                "Unknown action '{unknown}'. Valid: create, list, delete, update, enable, disable, test"
            ))),
        }
    }
}

impl CronManageTool {
    async fn create_job(
        &self,
        input: &Value,
        context: &ToolExecutionContext,
    ) -> Result<ToolResult> {
        let name = match input.get("name").and_then(|v| v.as_str()) {
            Some(n) if !n.is_empty() => n,
            _ => {
                return Ok(ToolResult::error(
                    "'name' is required for create".to_string(),
                ));
            }
        };

        let cron_expr = match input.get("cron").and_then(|v| v.as_str()) {
            Some(c) if !c.is_empty() => c,
            _ => {
                return Ok(ToolResult::error(
                    "'cron' expression is required for create".to_string(),
                ));
            }
        };

        let cron_with_secs = format!("0 {cron_expr}");
        if let Err(e) = cron_with_secs.parse::<cron::Schedule>() {
            return Ok(ToolResult::error(format!(
                "Invalid cron expression '{cron_expr}': {e}. Use 5-field format: 'min hour dom mon dow'. \
                 Day-of-week is 1-7 = Sun-Sat (1=Sunday, 7=Saturday; 0 is invalid) — prefer names like \
                 Mon-Fri or Sun to avoid mistakes. Example: '0 9 * * *' = daily 9am, '0 9 * * Mon-Fri' = weekdays 9am."
            )));
        }

        let prompt_input = input
            .get("prompt")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let trigger_cmd_input = input
            .get("trigger_cmd")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();

        if prompt_input.is_empty() && trigger_cmd_input.is_empty() {
            return Ok(ToolResult::error(
                "Either 'prompt' or 'trigger_cmd' is required for create".to_string(),
            ));
        }
        let prompt = prompt_input;

        if let Ok(Some(_)) = self.repo.find_by_name(name).await {
            return Ok(ToolResult::error(format!(
                "A cron job named '{name}' already exists. Use a different name or delete the existing one first."
            )));
        }

        let tz = input
            .get("tz")
            .and_then(|v| v.as_str())
            .unwrap_or("UTC")
            .to_string();
        let parsed_tz = match crate::cron::parse_timezone(&tz) {
            Some(t) => t,
            None => {
                return Ok(ToolResult::error(format!(
                    "Unknown timezone '{tz}'. Use an IANA name like 'America/New_York', 'Europe/London', 'Asia/Tokyo', or 'UTC'."
                )));
            }
        };
        let provider = input
            .get("provider")
            .and_then(|v| v.as_str())
            .map(String::from);
        let model = input
            .get("model")
            .and_then(|v| v.as_str())
            .map(String::from);
        let thinking = input
            .get("thinking")
            .and_then(|v| v.as_str())
            .unwrap_or("off")
            .to_string();
        let auto_approve = input
            .get("auto_approve")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let deliver_to = input
            .get("deliver_to")
            .and_then(|v| v.as_str())
            .map(String::from);
        let deliver_api_key = input
            .get("deliver_api_key")
            .and_then(|v| v.as_str())
            .map(String::from);

        let deliver_to = match &deliver_to {
            Some(raw) => match bake_delivery_target(raw, context).await {
                Ok(baked) => Some(baked),
                Err(reason) => {
                    return Ok(ToolResult::error(format!("Cannot create job: {reason}")));
                }
            },
            None => None,
        };
        let trigger_cmd = input
            .get("trigger_cmd")
            .and_then(|v| v.as_str())
            .map(String::from);
        let trigger_on = input
            .get("trigger_on")
            .and_then(|v| v.as_str())
            .map(String::from);
        let set_goal = input
            .get("set_goal")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let goal_template = input
            .get("goal_template")
            .and_then(|v| v.as_str())
            .map(String::from);

        if set_goal {
            let target_is_session = deliver_to
                .as_deref()
                .map(crate::channels::target_resolver::is_session_target)
                .unwrap_or(false);
            if !target_is_session {
                return Ok(ToolResult::error(
                    "Cannot create job: set_goal requires oc://session/<uuid> delivery target. \
                     Channel deliveries (telegram, discord, etc.) are passive outputs and cannot set session goals."
                        .to_string(),
                ));
            }
        }

        let mut job = CronJob::new_with_trigger(
            name.to_string(),
            cron_expr.to_string(),
            tz,
            prompt.to_string(),
            provider,
            model,
            thinking,
            auto_approve,
            deliver_to.clone(),
            deliver_api_key,
            trigger_cmd,
            trigger_on,
            set_goal,
            goal_template,
        );
        job.next_run_at = crate::cron::next_run_utc(cron_expr, parsed_tz, chrono::Utc::now());
        job.run_once = input
            .get("run_once")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let job_id = job.id.to_string();

        self.repo
            .insert(&job)
            .await
            .map_err(|e| super::error::ToolError::Execution(e.to_string()))?;

        let delivery = deliver_to
            .as_deref()
            .unwrap_or("none (results logged only)");

        let next_runs = crate::cron::format_upcoming(cron_expr, parsed_tz, 3, chrono::Utc::now());

        Ok(ToolResult::success(format!(
            "Cron job created:\n  ID: {job_id}\n  Name: {name}\n  Schedule: {cron_expr}\n  Timezone: {}\n  Deliver to: {delivery}\n  Enabled: true\n  Next runs:\n{next_runs}\n\nVerify the Next runs match what you intended (day-of-week is Sun-Sat, DST handled) before confirming to the user.",
            job.timezone
        )))
    }

    async fn update_job(
        &self,
        input: &Value,
        context: &ToolExecutionContext,
    ) -> Result<ToolResult> {
        let job_id = match input.get("job_id").and_then(|v| v.as_str()) {
            Some(id) if !id.is_empty() => id,
            _ => {
                return Ok(ToolResult::error(
                    "'job_id' is required for update".to_string(),
                ));
            }
        };

        let job = match self.repo.find_by_id(job_id).await {
            Ok(Some(j)) => j,
            Ok(None) => match self.repo.find_by_name(job_id).await {
                Ok(Some(j)) => j,
                _ => {
                    return Ok(ToolResult::error(format!(
                        "No cron job found with ID or name '{job_id}'."
                    )));
                }
            },
            Err(e) => {
                return Ok(ToolResult::error(format!("Error looking up cron job: {e}")));
            }
        };

        let mut patch = CronJobPatch::default();
        let mut changed: Vec<String> = Vec::new();
        let mut provided = 0usize;

        if let Some(name) = input.get("name").and_then(|v| v.as_str()) {
            provided += 1;
            if name.is_empty() {
                return Ok(ToolResult::error("'name' cannot be empty".to_string()));
            }
            if name != job.name {
                let taken = matches!(
                    self.repo.find_by_name(name).await,
                    Ok(Some(other)) if other.id != job.id
                );
                if taken {
                    return Ok(ToolResult::error(format!(
                        "A cron job named '{name}' already exists. Use a different name."
                    )));
                }
                patch.name = Some(name.to_string());
                changed.push(format!("name -> {name}"));
            }
        }

        let mut schedule_changed = false;
        if let Some(cron_expr) = input.get("cron").and_then(|v| v.as_str()) {
            provided += 1;
            if cron_expr.is_empty() {
                return Ok(ToolResult::error("'cron' cannot be empty".to_string()));
            }
            let cron_with_secs = format!("0 {cron_expr}");
            if let Err(e) = cron_with_secs.parse::<cron::Schedule>() {
                return Ok(ToolResult::error(format!(
                    "Invalid cron expression '{cron_expr}': {e}. Use 5-field format: 'min hour dom mon dow'. \
                     Day-of-week is 1-7 = Sun-Sat (1=Sunday, 7=Saturday; 0 is invalid) — prefer names like \
                     Mon-Fri or Sun to avoid mistakes. Example: '0 9 * * *' = daily 9am, '0 9 * * Mon-Fri' = weekdays 9am."
                )));
            }
            if cron_expr != job.cron_expr {
                patch.cron_expr = Some(cron_expr.to_string());
                schedule_changed = true;
                changed.push(format!("schedule -> {cron_expr}"));
            }
        }

        let mut tz_changed = false;
        let effective_tz = if let Some(tz) = input.get("tz").and_then(|v| v.as_str()) {
            provided += 1;
            if tz.is_empty() {
                return Ok(ToolResult::error("'tz' cannot be empty".to_string()));
            }
            if crate::cron::parse_timezone(tz).is_none() {
                return Ok(ToolResult::error(format!(
                    "Unknown timezone '{tz}'. Use an IANA name like 'America/New_York', 'Europe/London', 'Asia/Tokyo', or 'UTC'."
                )));
            }
            if tz != job.timezone {
                patch.timezone = Some(tz.to_string());
                tz_changed = true;
                changed.push(format!("timezone -> {tz}"));
            }
            tz.to_string()
        } else {
            job.timezone.clone()
        };

        if let Some(prompt) = input.get("prompt").and_then(|v| v.as_str()) {
            provided += 1;
            if prompt.is_empty() {
                return Ok(ToolResult::error("'prompt' cannot be empty".to_string()));
            }
            if prompt != job.prompt {
                patch.prompt = Some(prompt.to_string());
                changed.push(format!("prompt -> {}", truncate(prompt, 60)));
            }
        }

        for (key, current) in [
            ("provider", job.provider.as_deref()),
            ("model", job.model.as_deref()),
            ("deliver_to", job.deliver_to.as_deref()),
            ("deliver_api_key", job.deliver_api_key.as_deref()),
        ] {
            let (was_provided, value, line) = override_change(input, key, current);
            if !was_provided {
                continue;
            }
            provided += 1;
            let value = value.expect("provided override_change always returns Some");
            if !line.is_empty() {
                changed.push(line);
            }
            match key {
                "provider" => patch.provider = Some(value),
                "model" => patch.model = Some(value),
                "deliver_to" => {
                    match value {
                        None => patch.deliver_to = Some(None),
                        Some(v) if v.is_empty() => patch.deliver_to = Some(None),
                        Some(v) => {
                            let v = match bake_delivery_target(&v, context).await {
                                Ok(baked) => baked,
                                Err(reason) => {
                                    return Ok(ToolResult::error(format!(
                                        "Cannot update job: {reason}"
                                    )));
                                }
                            };
                            patch.deliver_to = Some(Some(v));
                        }
                    }
                }
                _ => patch.deliver_api_key = Some(value),
            }
        }

        if let Some(thinking) = input.get("thinking").and_then(|v| v.as_str()) {
            provided += 1;
            if !matches!(thinking, "off" | "on" | "budget") {
                return Ok(ToolResult::error(format!(
                    "Invalid thinking mode '{thinking}'. Valid: off, on, budget."
                )));
            }
            if thinking != job.thinking {
                patch.thinking = Some(thinking.to_string());
                changed.push(format!("thinking -> {thinking}"));
            }
        }

        if let Some(auto) = input.get("auto_approve").and_then(|v| v.as_bool()) {
            provided += 1;
            if auto != job.auto_approve {
                patch.auto_approve = Some(auto);
                changed.push(format!("auto_approve -> {auto}"));
            }
        }

        if let Some(enabled) = input.get("enabled").and_then(|v| v.as_bool()) {
            provided += 1;
            if enabled != job.enabled {
                patch.enabled = Some(enabled);
                changed.push(format!("enabled -> {enabled}"));
            }
        }

        if let Some(val) = input.get("trigger_cmd") {
            provided += 1;
            let val_opt = val.as_str().filter(|s| !s.is_empty()).map(String::from);
            if val_opt != job.trigger_cmd {
                let desc = val_opt.as_deref().unwrap_or("none");
                changed.push(format!("trigger_cmd -> {desc}"));
                patch.trigger_cmd = Some(val_opt);
            }
        }

        if let Some(val) = input.get("trigger_on") {
            provided += 1;
            let val_opt = val.as_str().filter(|s| !s.is_empty()).map(String::from);
            if val_opt != job.trigger_on {
                let desc = val_opt.as_deref().unwrap_or("non_empty");
                changed.push(format!("trigger_on -> {desc}"));
                patch.trigger_on = Some(val_opt);
            }
        }

        if let Some(goal) = input.get("set_goal").and_then(|v| v.as_bool()) {
            provided += 1;
            if goal != job.set_goal {
                patch.set_goal = Some(goal);
                changed.push(format!("set_goal -> {goal}"));
            }
        }

        if let Some(once) = input.get("run_once").and_then(|v| v.as_bool()) {
            provided += 1;
            if once != job.run_once {
                patch.run_once = Some(once);
                changed.push(format!("run_once -> {once}"));
            }
        }

        let effective_set_goal = patch.set_goal.unwrap_or(job.set_goal);
        if effective_set_goal {
            let effective_deliver_to = match &patch.deliver_to {
                Some(Some(target)) => Some(target.as_str()),
                Some(None) => None,
                None => job.deliver_to.as_deref(),
            };
            let target_is_session = effective_deliver_to
                .map(crate::channels::target_resolver::is_session_target)
                .unwrap_or(false);
            if !target_is_session {
                return Ok(ToolResult::error(
                    "Cannot update job: set_goal requires oc://session/<uuid> delivery target. \
                     Channel deliveries (telegram, discord, etc.) are passive outputs and cannot set session goals."
                        .to_string(),
                ));
            }
        }

        if let Some(val) = input.get("goal_template") {
            provided += 1;
            let val_opt = val.as_str().filter(|s| !s.is_empty()).map(String::from);
            if val_opt != job.goal_template {
                let desc = val_opt.as_deref().unwrap_or("none");
                changed.push(format!("goal_template -> {desc}"));
                patch.goal_template = Some(val_opt);
            }
        }

        if provided == 0 {
            return Ok(ToolResult::error(
                "Nothing to update: provide at least one field to change (name, cron, tz, prompt, \
                 provider, model, thinking, auto_approve, deliver_to, deliver_api_key, enabled, \
                 trigger_cmd, trigger_on, set_goal, goal_template)."
                    .to_string(),
            ));
        }

        if changed.is_empty() {
            return Ok(ToolResult::success(format!(
                "Cron job '{}' (id={}) unchanged: every provided value already matches.",
                job.name, job.id
            )));
        }

        if schedule_changed || tz_changed {
            let effective_cron = input
                .get("cron")
                .and_then(|v| v.as_str())
                .unwrap_or(&job.cron_expr);
            if let Some(tz) = crate::cron::parse_timezone(&effective_tz) {
                let next = crate::cron::next_run_utc(effective_cron, tz, chrono::Utc::now());
                patch.next_run_at = Some(next);
            }
        } else if patch.enabled == Some(true)
            && !job.enabled
            && job.next_run_at.is_none_or(|t| t <= chrono::Utc::now())
        {
            let tz_opt = crate::cron::parse_timezone(&effective_tz);
            if let Some(tz) = tz_opt {
                let next = crate::cron::next_run_utc(&job.cron_expr, tz, chrono::Utc::now());
                patch.next_run_at = Some(next);
            }
        }

        let updated = self
            .repo
            .update_fields(&job.id.to_string(), patch)
            .await
            .map_err(|e| super::error::ToolError::Execution(e.to_string()))?;

        if !updated {
            return Ok(ToolResult::error(format!(
                "Failed to update cron job '{}' (id={}).",
                job.name, job.id
            )));
        }

        let mut out = format!("Cron job '{}' (id={}) updated:\n", job.name, job.id);
        for line in &changed {
            out.push_str(&format!("  {line}\n"));
        }

        if schedule_changed || tz_changed {
            let effective_cron = input
                .get("cron")
                .and_then(|v| v.as_str())
                .unwrap_or(&job.cron_expr);
            if let Some(tz) = crate::cron::parse_timezone(&effective_tz) {
                let next_runs =
                    crate::cron::format_upcoming(effective_cron, tz, 3, chrono::Utc::now());
                out.push_str(&format!(
                    "  Next runs (recomputed):\n{next_runs}\n\nVerify the Next runs match what you intended (day-of-week is Sun-Sat, DST handled) before confirming to the user."
                ));
            }
        }

        Ok(ToolResult::success(out))
    }

    async fn list_jobs(&self) -> Result<ToolResult> {
        let jobs = self
            .repo
            .list_all()
            .await
            .map_err(|e| super::error::ToolError::Execution(e.to_string()))?;

        if jobs.is_empty() {
            return Ok(ToolResult::success("No cron jobs configured.".to_string()));
        }

        let lines: Vec<String> = jobs
            .iter()
            .map(|j| {
                let status = match (j.enabled, j.run_once) {
                    (false, true) => "disabled (spent one-shot)",
                    (false, false) => "disabled",
                    (true, true) => "enabled (one-shot)",
                    (true, false) => "enabled",
                };
                let deliver = j.deliver_to.as_deref().unwrap_or("none");
                let last = j
                    .last_run_at
                    .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
                    .unwrap_or_else(|| "never".to_string());
                let next = j
                    .next_run_at
                    .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
                    .unwrap_or_else(|| "none scheduled".to_string());
                format!(
                    "- [{}] {} (id={})\n    Schedule: {} ({})\n    Deliver: {}\n    Last run: {}\n    Next run: {}\n    Prompt: {}",
                    status,
                    j.name,
                    j.id,
                    j.cron_expr,
                    j.timezone,
                    deliver,
                    last,
                    next,
                    truncate(&j.prompt, 80),
                )
            })
            .collect();

        Ok(ToolResult::success(format!(
            "Cron jobs ({}):\n{}",
            jobs.len(),
            lines.join("\n")
        )))
    }

    async fn delete_job(&self, input: &Value) -> Result<ToolResult> {
        let job_id = match input.get("job_id").and_then(|v| v.as_str()) {
            Some(id) if !id.is_empty() => id,
            _ => {
                return Ok(ToolResult::error(
                    "'job_id' is required for delete".to_string(),
                ));
            }
        };

        let job = match self.repo.find_by_id(job_id).await {
            Ok(Some(j)) => j,
            Ok(None) => {
                match self.repo.find_by_name(job_id).await {
                    Ok(Some(j)) => j,
                    _ => {
                        return Ok(ToolResult::error(format!(
                            "No cron job found with ID or name '{job_id}'."
                        )));
                    }
                }
            }
            Err(e) => {
                return Ok(ToolResult::error(format!("Error looking up cron job: {e}")));
            }
        };

        let confirm = input
            .get("confirm")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if !confirm {
            let deliver = job.deliver_to.as_deref().unwrap_or("none");
            return Ok(ToolResult::success(format!(
                "⚠️  DELETE REQUEST (not yet executed)\n\n\
                 Job: {} (id={})\n\
                 Schedule: {} ({})\n\
                 Deliver: {}\n\
                 Prompt: {}\n\n\
                 To confirm deletion, call again with confirm=true.\n\
                 Use 'disable' to temporarily pause without losing the job.",
                job.name,
                job.id,
                job.cron_expr,
                job.timezone,
                deliver,
                truncate(&job.prompt, 120)
            )));
        }

        if let Ok(all_jobs) = self.repo.list_all().await {
            self.backup_jobs(&all_jobs).await;
        }

        let deleted = self
            .repo
            .delete(&job.id.to_string())
            .await
            .map_err(|e| super::error::ToolError::Execution(e.to_string()))?;

        if deleted {
            Ok(ToolResult::success(format!(
                "Cron job '{}' (id={}) deleted. Backup saved to ~/.opencrabs/backups/cron/",
                job.name, job.id
            )))
        } else {
            Ok(ToolResult::error(format!(
                "Failed to delete cron job '{}' (id={}).",
                job.name, job.id
            )))
        }
    }

    async fn backup_jobs(&self, jobs: &[CronJob]) {
        use std::fs;
        use std::path::PathBuf;

        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let backup_dir = home.join(".opencrabs/backups/cron");
        if fs::create_dir_all(&backup_dir).is_err() {
            return;
        }

        let timestamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let backup_path = backup_dir.join(format!("cron-jobs-{timestamp}.json"));

        if let Ok(json) = serde_json::to_string_pretty(jobs) {
            let _ = fs::write(&backup_path, json);
        }

        if let Ok(entries) = fs::read_dir(&backup_dir) {
            let mut files: Vec<_> = entries
                .filter_map(|e| e.ok())
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .map(|n| n.starts_with("cron-jobs-") && n.ends_with(".json"))
                        .unwrap_or(false)
                })
                .collect();
            files.sort_by_key(|e| e.file_name());
            if files.len() > 10 {
                for old in &files[..files.len() - 10] {
                    let _ = fs::remove_file(old.path());
                }
            }
        }
    }

    async fn toggle_job(&self, input: &Value, enabled: bool) -> Result<ToolResult> {
        let job_id = match input.get("job_id").and_then(|v| v.as_str()) {
            Some(id) if !id.is_empty() => id,
            _ => {
                return Ok(ToolResult::error(
                    "'job_id' is required for enable/disable".to_string(),
                ));
            }
        };

        let updated = self
            .repo
            .set_enabled(job_id, enabled)
            .await
            .map_err(|e| super::error::ToolError::Execution(e.to_string()))?;

        if updated {
            let state = if enabled { "enabled" } else { "disabled" };
            Ok(ToolResult::success(format!("Cron job {job_id} {state}.")))
        } else {
            Ok(ToolResult::error(format!(
                "No cron job found with ID '{job_id}'."
            )))
        }
    }

    async fn test_job(&self, input: &Value) -> Result<ToolResult> {
        let job_id = match input.get("job_id").and_then(|v| v.as_str()) {
            Some(id) if !id.is_empty() => id,
            _ => {
                match input.get("name").and_then(|v| v.as_str()) {
                    Some(name) if !name.is_empty() => {
                        if let Ok(Some(job)) = self.repo.find_by_name(name).await {
                            return self.trigger_by_id(&job.id.to_string(), &job.name).await;
                        }
                        return Ok(ToolResult::error(format!(
                            "No cron job found with name '{name}'."
                        )));
                    }
                    _ => {
                        return Ok(ToolResult::error(
                            "'job_id' or 'name' is required for test".to_string(),
                        ));
                    }
                }
            }
        };

        if let Ok(Some(job)) = self.repo.find_by_id(job_id).await {
            return self.trigger_by_id(&job.id.to_string(), &job.name).await;
        }
        if let Ok(Some(job)) = self.repo.find_by_name(job_id).await {
            return self.trigger_by_id(&job.id.to_string(), &job.name).await;
        }

        Ok(ToolResult::error(format!(
            "No cron job found with ID or name '{job_id}'."
        )))
    }

    async fn trigger_by_id(&self, id: &str, name: &str) -> Result<ToolResult> {
        let triggered = self
            .repo
            .trigger_now(id)
            .await
            .map_err(|e| super::error::ToolError::Execution(e.to_string()))?;

        if triggered {
            Ok(ToolResult::success(format!(
                "Cron job '{name}' (id={id}) triggered. It will execute on the next scheduler tick (within 60 seconds). Check logs for execution status."
            )))
        } else {
            Ok(ToolResult::error(format!(
                "Failed to trigger cron job '{id}'."
            )))
        }
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(max).collect::<String>())
    }
}

fn override_change(
    input: &Value,
    key: &str,
    current: Option<&str>,
) -> (bool, Option<Option<String>>, String) {
    let Some(raw) = input.get(key).and_then(|v| v.as_str()) else {
        return (false, None, String::new());
    };
    let new_val: Option<String> = if raw.is_empty() {
        None
    } else {
        Some(raw.to_string())
    };
    let differs = match (&new_val, current) {
        (Some(n), Some(c)) => n != c,
        (None, None) => false,
        _ => true,
    };
    let line = if differs {
        match &new_val {
            Some(n) => format!("{key} -> {n}"),
            None => format!("{key} -> (cleared)"),
        }
    } else {
        String::new()
    };
    (true, Some(new_val), line)
}
pub(crate) async fn bake_delivery_target(
    raw: &str,
    context: &ToolExecutionContext,
) -> std::result::Result<String, String> {
    if is_session_target(raw) {
        let Some(id_str) = extract_session_target(raw) else {
            return Ok(raw.to_string());
        };
        if let Ok(u) = uuid::Uuid::parse_str(id_str) {
            return Ok(format!("session:{u}"));
        }
        if let Some(sc) = &context.service_context {
            let service = crate::services::SessionService::new(sc.clone());
            let list_res = service
                .list_sessions(crate::db::repository::SessionListOptions {
                    include_archived: false,
                    limit: None,
                    offset: 0,
                    query: None,
                    include_subagents: false,
                })
                .await;
            if let Ok(sessions) = list_res {
                let resolved =
                    crate::cli::session_resolve::resolve_one_by_prefix(&sessions, id_str);
                if let Ok(session) = resolved {
                    return Ok(format!("session:{session}"));
                }
            }
        }
        return Ok(format!("session:{id_str}"));
    }

    if !is_target_url(raw) {
        return Ok(raw.to_string());
    }

    let world = context.world.clone().ok_or_else(|| {
        format!(
            "'{raw}' needs a live channel surface to resolve (no channel manager on this \
                 surface) — pass a concrete target like 'telegram:<chat>[:<thread>]'"
        )
    })?;

    let sessions = match &context.service_context {
        Some(sc) => crate::services::SessionService::new(sc.clone())
            .list_sessions(crate::db::repository::SessionListOptions {
                include_archived: false,
                limit: None,
                offset: 0,
                query: None,
                include_subagents: false,
            })
            .await
            .map_err(|e| format!("cannot list sessions to resolve '{raw}': {e}"))?,
        None => Vec::new(),
    };

    let origin = context
        .origin_target
        .as_deref()
        .map(std::borrow::ToOwned::to_owned);

    let resolved = resolve_target(raw, origin.as_ref(), world.as_ref(), &sessions)
        .await
        .map_err(|e| format!("cannot resolve delivery target '{raw}': {e}"))?;

    let baked = resolved.deliver_to();
    if baked.is_empty() {
        return Err(format!(
            "'{raw}' resolved to a bare session with no channel binding — \
             nothing concrete to bake into deliver_to"
        ));
    }
    Ok(baked)
}
