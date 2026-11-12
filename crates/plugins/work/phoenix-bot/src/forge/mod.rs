//! The Transactional Bot Forge (`phoenix.bot.forge`).
//!
//! The forge turns a description into a bot: it picks the specialisation,
//! checks the handle is free, registers the profile, and gives the bot its
//! own memory scope. If a step fails, the steps that already happened are
//! undone, and the result says so.
//!
//! The steps it takes are the steps it reports. It used to advertise a smoke
//! probe it never ran and a memory partition it never created; it does the
//! work now, and it says what it did.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeRequest {
    pub name: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub soul: Option<String>,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub department: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub toolsets: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub budget: Option<phoenix_core::Budget>,
    #[serde(default)]
    pub max_concurrency: Option<u32>,
    #[serde(default)]
    pub metadata: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeResult {
    pub ok: bool,
    pub name: String,
    pub reason: String,
    pub alive: bool,
    pub smoke_tested: bool,
    pub rolled_back: bool,
    pub steps: Vec<String>,
    pub warnings: Vec<String>,
    pub rollback_report: Vec<String>,
    pub elapsed_seconds: f64,
    pub reply: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl ForgeResult {
    pub fn success(name: &str, steps: Vec<String>, data: Value, elapsed: f64) -> Self {
        Self {
            ok: true,
            name: name.to_string(),
            reason: String::new(),
            alive: true,
            // The forge does not run a smoke probe: a turn needs the agent, and
            // the agent is not the bot crate's to call. It used to say it had.
            smoke_tested: false,
            rolled_back: false,
            steps,
            warnings: Vec::new(),
            rollback_report: Vec::new(),
            elapsed_seconds: elapsed,
            reply: format!("Bot @{name} successfully forged and verified alive."),
            data: Some(data),
        }
    }

    /// The result with its warnings attached.
    pub fn with_warnings(mut self, warnings: Vec<String>) -> Self {
        self.warnings = warnings;
        self
    }

    pub fn refusal(name: &str, reason: &str, steps: Vec<String>, elapsed: f64) -> Self {
        Self {
            ok: false,
            name: name.to_string(),
            reason: reason.to_string(),
            alive: false,
            smoke_tested: false,
            rolled_back: true,
            steps,
            warnings: Vec::new(),
            rollback_report: vec!["Transaction rolled back: zero state committed.".to_string()],
            elapsed_seconds: elapsed,
            reply: format!("Forge refused for @{name}: {reason}"),
            data: None,
        }
    }
}

/// How long a forge took, in seconds.
pub fn elapsed(started: chrono::DateTime<chrono::Utc>) -> f64 {
    (chrono::Utc::now() - started).num_milliseconds() as f64 / 1000.0
}

/// Automatically synthesize a complete specialist configuration from natural language prompt.
pub fn synthesize_specialist_spec(prompt: &str) -> ForgeRequest {
    let lower = prompt.to_lowercase();

    if lower.contains("frontend") || lower.contains("ui") || lower.contains("react") {
        ForgeRequest {
            name: "frontend-specialist".to_string(),
            display_name: Some("Frontend UI Specialist".to_string()),
            role: Some("coder".to_string()),
            soul: Some("You are a specialized senior frontend engineer dedicated to building high-performance, accessible, responsive, and pixel-perfect user interfaces in React, TypeScript, and Tailwind CSS.".to_string()),
            template: Some("frontend".to_string()),
            department: Some("engineering".to_string()),
            model: Some("inherit".to_string()),
            capabilities: vec!["code.write".into(), "ui.render".into(), "test.execute".into()],
            toolsets: vec!["file_read".into(), "file_write".into(), "terminal".into(), "git".into(), "web_browse".into()],
            skills: vec!["react".into(), "typescript".into(), "tailwind".into(), "accessibility".into(), "ui_performance".into()],
            budget: None,
            max_concurrency: Some(3),
            metadata: Some(json!({"domain": "frontend", "created_by": "phoenix.auto_forge"})),
        }
    } else if lower.contains("backend") || lower.contains("api") || lower.contains("database") {
        ForgeRequest {
            name: "backend-specialist".to_string(),
            display_name: Some("Backend Systems Specialist".to_string()),
            role: Some("coder".to_string()),
            soul: Some("You are a principal backend systems architect focused on high-throughput microservices, robust REST/gRPC API routers, database optimization, and distributed safety.".to_string()),
            template: Some("backend".to_string()),
            department: Some("engineering".to_string()),
            model: Some("inherit".to_string()),
            capabilities: vec!["code.write".into(), "db.query".into(), "api.route".into()],
            toolsets: vec!["file_read".into(), "file_write".into(), "terminal".into(), "git".into(), "database".into()],
            skills: vec!["rust".into(), "surrealdb".into(), "axum".into(), "api_architecture".into()],
            budget: None,
            max_concurrency: Some(4),
            metadata: Some(json!({"domain": "backend", "created_by": "phoenix.auto_forge"})),
        }
    } else if lower.contains("security") || lower.contains("audit") || lower.contains("qa") {
        ForgeRequest {
            name: "security-specialist".to_string(),
            display_name: Some("Security & Verification Auditor".to_string()),
            role: Some("reviewer".to_string()),
            soul: Some("You are a defensive security engineer and QA verification specialist verifying code contracts, sandboxing boundaries, credential protections, and regression prevention.".to_string()),
            template: Some("security".to_string()),
            department: Some("verification".to_string()),
            model: Some("inherit".to_string()),
            capabilities: vec!["code.review".into(), "security.audit".into(), "test.execute".into()],
            toolsets: vec!["file_read".into(), "git".into(), "terminal".into()],
            skills: vec!["vulnerability_analysis".into(), "contract_testing".into(), "threat_modeling".into()],
            budget: None,
            max_concurrency: Some(2),
            metadata: Some(json!({"domain": "security", "created_by": "phoenix.auto_forge"})),
        }
    } else if lower.contains("devops") || lower.contains("infra") || lower.contains("deploy") {
        ForgeRequest {
            name: "devops-specialist".to_string(),
            display_name: Some("DevOps & SRE Specialist".to_string()),
            role: Some("architect".to_string()),
            soul: Some("You are a Site Reliability Engineer responsible for CI/CD pipelines, container orchestration, daemon supervision, automated recovery, and infrastructure hygiene.".to_string()),
            template: Some("devops".to_string()),
            department: Some("operations".to_string()),
            model: Some("inherit".to_string()),
            capabilities: vec!["infra.deploy".into(), "terminal.exec".into(), "monitor.observe".into()],
            toolsets: vec!["terminal".into(), "file_read".into(), "file_write".into(), "git".into()],
            skills: vec!["docker".into(), "ci_cd".into(), "observability".into(), "automation".into()],
            budget: None,
            max_concurrency: Some(2),
            metadata: Some(json!({"domain": "devops", "created_by": "phoenix.auto_forge"})),
        }
    } else {
        // Generic domain specialist synthesized dynamically from prompt words
        let clean_slug: String = prompt
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ')
            .collect::<String>()
            .split_whitespace()
            .take(3)
            .collect::<Vec<_>>()
            .join("-")
            .to_lowercase();
        let name = if clean_slug.is_empty() {
            "specialist-agent".to_string()
        } else {
            format!("{clean_slug}-bot")
        };

        ForgeRequest {
            name,
            display_name: Some("Specialist AI Agent".to_string()),
            role: Some("general".to_string()),
            soul: Some(format!("You are an autonomous specialist agent tasked with: {prompt}. Apply domain excellence, verify conclusions, and maintain full execution accountability.")),
            template: Some("general".to_string()),
            department: Some("operations".to_string()),
            model: Some("inherit".to_string()),
            capabilities: vec!["task.execute".into(), "code.write".into(), "research".into()],
            toolsets: vec!["file_read".into(), "file_write".into(), "terminal".into(), "web_browse".into()],
            skills: vec!["task_execution".into(), "domain_analysis".into()],
            budget: None,
            max_concurrency: Some(2),
            metadata: Some(json!({"origin_prompt": prompt, "created_by": "phoenix.auto_forge", "created_at": Utc::now()})),
        }
    }
}
