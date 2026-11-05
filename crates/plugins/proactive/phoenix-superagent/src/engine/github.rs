//! GitHub Event Ingestion, Issue/PR Polling, Webhook Parsing, and GraphQL Operations.

use chrono::Utc;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tracing::info;

use crate::engine::coordinator::SuperagentCoordinator;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitHubConfig {
    pub repository: String, // owner/repo
    pub token: String,
    pub bot_login: String,
    pub webhook_secret: Option<String>,
    pub poll_interval_seconds: u64,
    pub receive_all_issues: bool,
    pub receive_all_prs: bool,
    pub receive_all_comments: bool,
    pub receive_all_ci: bool,
}

impl Default for GitHubConfig {
    fn default() -> Self {
        Self {
            repository: String::new(),
            token: String::new(),
            bot_login: String::new(),
            webhook_secret: None,
            poll_interval_seconds: 30,
            receive_all_issues: true,
            receive_all_prs: true,
            receive_all_comments: true,
            receive_all_ci: true,
        }
    }
}

pub struct GitHubSource {
    config: GitHubConfig,
    client: reqwest::Client,
    coordinator: Arc<SuperagentCoordinator>,
}

impl GitHubSource {
    pub fn new(config: GitHubConfig, coordinator: Arc<SuperagentCoordinator>) -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static("Phoenix-Superagent"));
        if !config.token.is_empty() {
            if let Ok(val) = HeaderValue::from_str(&format!("Bearer {}", config.token)) {
                headers.insert(AUTHORIZATION, val);
            }
        }
        let client = reqwest::Client::builder()
            .default_headers(headers)
            .build()
            .unwrap_or_default();

        Self {
            config,
            client,
            coordinator,
        }
    }

    /// Handles incoming GitHub webhook payload (Issues, PullRequests, IssueComment, CheckRun, PullRequestReview).
    pub async fn handle_webhook(
        &self,
        event_type: &str,
        payload: &Value,
    ) -> Result<Option<String>, String> {
        info!(event = %event_type, "ingesting GitHub webhook payload");

        match event_type {
            "issues" => self.handle_issue_event(payload).await,
            "pull_request" => self.handle_pull_request_event(payload).await,
            "issue_comment" => self.handle_issue_comment_event(payload).await,
            "pull_request_review" => self.handle_review_event(payload).await,
            "pull_request_review_comment" => self.handle_review_comment_event(payload).await,
            "check_run" => self.handle_check_run_event(payload).await,
            _ => {
                info!(event = %event_type, "ignoring unhandled GitHub webhook event");
                Ok(None)
            }
        }
    }

    async fn handle_issue_event(&self, payload: &Value) -> Result<Option<String>, String> {
        let action = payload["action"].as_str().unwrap_or_default();
        let issue = &payload["issue"];
        let number = issue["number"].as_u64().unwrap_or_default();
        let sender = payload["sender"]["login"].as_str().unwrap_or("unknown");
        let title = issue["title"].as_str().unwrap_or_default();
        let body = issue["body"].as_str().unwrap_or_default();

        if sender == self.config.bot_login {
            return Ok(None); // Drop self-actions
        }

        let thread_id = format!("issue:{number}");
        let event_id = format!("issue:{number}:{action}:{}", Utc::now().timestamp());
        let addresses = body.contains(&format!("@{}", self.config.bot_login));

        self.coordinator
            .process_event(
                "github",
                &thread_id,
                &event_id,
                sender,
                sender,
                sender.ends_with("[bot]"),
                addresses,
                payload.clone(),
                Some(format!("Issue #{number}: {title}")),
            )
            .await
    }

    async fn handle_pull_request_event(&self, payload: &Value) -> Result<Option<String>, String> {
        let action = payload["action"].as_str().unwrap_or_default();
        let pr = &payload["pull_request"];
        let number = pr["number"].as_u64().unwrap_or_default();
        let sender = payload["sender"]["login"].as_str().unwrap_or("unknown");
        let title = pr["title"].as_str().unwrap_or_default();
        let body = pr["body"].as_str().unwrap_or_default();

        if sender == self.config.bot_login {
            return Ok(None);
        }

        let thread_id = format!("pr:{number}");
        let event_id = format!("pr:{number}:{action}:{}", Utc::now().timestamp());
        let addresses = body.contains(&format!("@{}", self.config.bot_login));

        self.coordinator
            .process_event(
                "github",
                &thread_id,
                &event_id,
                sender,
                sender,
                sender.ends_with("[bot]"),
                addresses,
                payload.clone(),
                Some(format!("PR #{number}: {title}")),
            )
            .await
    }

    async fn handle_issue_comment_event(&self, payload: &Value) -> Result<Option<String>, String> {
        let comment = &payload["comment"];
        let comment_id = comment["id"].as_u64().unwrap_or_default();
        let sender = comment["user"]["login"].as_str().unwrap_or("unknown");
        let body = comment["body"].as_str().unwrap_or_default();
        let issue = &payload["issue"];
        let number = issue["number"].as_u64().unwrap_or_default();

        if sender == self.config.bot_login {
            return Ok(None);
        }

        let is_pr = issue.get("pull_request").is_some();
        let thread_id = if is_pr {
            format!("pr:{number}")
        } else {
            format!("issue:{number}")
        };
        let event_id = format!("comment:{comment_id}");
        let addresses = body.contains(&format!("@{}", self.config.bot_login));

        self.coordinator
            .process_event(
                "github",
                &thread_id,
                &event_id,
                sender,
                sender,
                sender.ends_with("[bot]"),
                addresses,
                payload.clone(),
                None,
            )
            .await
    }

    async fn handle_review_event(&self, payload: &Value) -> Result<Option<String>, String> {
        let review = &payload["review"];
        let review_id = review["id"].as_u64().unwrap_or_default();
        let sender = review["user"]["login"].as_str().unwrap_or("unknown");
        let state = review["state"].as_str().unwrap_or_default(); // "APPROVED", "CHANGES_REQUESTED", "COMMENTED"
        let pr = &payload["pull_request"];
        let number = pr["number"].as_u64().unwrap_or_default();

        if sender == self.config.bot_login {
            return Ok(None);
        }

        let thread_id = format!("pr:{number}");
        let event_id = format!("review:{review_id}:{state}");

        self.coordinator
            .process_event(
                "github",
                &thread_id,
                &event_id,
                sender,
                sender,
                false,
                true, // Reviews on ticket PR always address the agent
                payload.clone(),
                None,
            )
            .await
    }

    async fn handle_review_comment_event(&self, payload: &Value) -> Result<Option<String>, String> {
        let comment = &payload["comment"];
        let comment_id = comment["id"].as_u64().unwrap_or_default();
        let sender = comment["user"]["login"].as_str().unwrap_or("unknown");
        let pr = &payload["pull_request"];
        let number = pr["number"].as_u64().unwrap_or_default();

        if sender == self.config.bot_login {
            return Ok(None);
        }

        let thread_id = format!("pr:{number}");
        let event_id = format!("review_comment:{comment_id}");

        self.coordinator
            .process_event(
                "github",
                &thread_id,
                &event_id,
                sender,
                sender,
                false,
                true,
                payload.clone(),
                None,
            )
            .await
    }

    async fn handle_check_run_event(&self, payload: &Value) -> Result<Option<String>, String> {
        let check_run = &payload["check_run"];
        let check_id = check_run["id"].as_u64().unwrap_or_default();
        let conclusion = check_run["conclusion"].as_str().unwrap_or_default();
        let status = check_run["status"].as_str().unwrap_or_default();

        let branch = check_run["check_suite"]["head_branch"]
            .as_str()
            .unwrap_or("main");
        let thread_id = format!("ci:{branch}");
        let event_id = format!("check_run:{check_id}:{status}:{conclusion}");

        self.coordinator
            .process_event(
                "github",
                &thread_id,
                &event_id,
                "github-actions[bot]",
                "GitHub Actions",
                true,
                false,
                payload.clone(),
                Some(format!("CI on {branch}: {conclusion}")),
            )
            .await
    }

    /// Resolves a review thread via GitHub GraphQL API (`resolveReviewThread`).
    pub async fn resolve_review_thread(&self, thread_node_id: &str) -> Result<(), String> {
        let mutation = json!({
            "query": "mutation($id: ID!) { resolveReviewThread(input: { threadId: $id }) { thread { isResolved } } }",
            "variables": { "id": thread_node_id }
        });

        let resp = self
            .client
            .post("https://api.github.com/graphql")
            .json(&mutation)
            .send()
            .await
            .map_err(|e| format!("GraphQL resolve thread request failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("GraphQL resolve failed: HTTP {}", resp.status()));
        }

        info!(thread_node_id = %thread_node_id, "resolved review thread via GraphQL");
        Ok(())
    }
}
