//! The GitHub [`WorkSource`] adapter (plan §5.D D1+D2, B7) — the poll-driven,
//! transport-seamed half of the GitHub integration.
//!
//! [`crate::engine::github::GitHubSource`] already covers the *push* path:
//! webhook payloads are parsed and relayed into the
//! [`SuperagentCoordinator`](crate::engine::coordinator::SuperagentCoordinator).
//! This module is its complement, not its duplicate: the same repo observed
//! by *polling* (plan D2 "notifications polling with cursors"), shaped as a
//! first-class [`WorkSource`] for the D1 SPI instead of the coordinator call
//! path. Nothing here touches HTTP, webhooks, or the coordinator — all I/O
//! goes through the injectable [`GitHubTransport`] seam, and all output is
//! plain [`Trigger`]s flowing through the source SPI like every other
//! source. Reused from the pure decision layers:
//!
//! * [`crate::integrations::pull`] — the PR snapshot ([`PullRef`],
//!   [`PullState`]) and the B1 close-outcome mapping ([`close_outcome`]).
//! * [`crate::integrations::ci`] — the CI fingerprint machinery
//!   ([`CiSnapshot`], [`CiBaseline`], [`next_baseline`]) for the B7
//!   "CI triggers fire on fingerprint change only" rule.
//! * [`crate::ids::key`] — deterministic trigger ids (plan C3).
//! * [`crate::gate::Addressing`] — the one canonical addressing enum.
//!
//! # What one poll round does
//!
//! 1. **Notifications** ([`GitHubTransport::notifications`], filtered to the
//!    configured repo): every `Issue`/`PullRequest` subject is expanded by
//!    fetching the underlying object and its new comments, producing
//!    `issue_comment`, `issue`, `pull`, and `pull_review` triggers. Trigger
//!    ids are deterministic ([`crate::ids::key`] over `["github",
//!    native_id]`), so the same native event seen twice — a duplicate
//!    notification, a retried round, live-vs-poll overlap — is one id; the
//!    caller dedupes too, and this round additionally skips ids it has
//!    already emitted itself.
//! 2. **PR state facts**: each fetched pull request is mapped onto
//!    [`PullRef`] and the trigger meta carries the polled state
//!    (open/closed/merged, head sha/branch/repo, the B1
//!    [`close_outcome`]). **Claim decisions happen at the ticket layer**:
//!    [`crate::integrations::pull::claim_decision`] needs the ticket's
//!    `TicketBranchRef` and origin PR number, which only the ticket record
//!    has — this adapter ships the snapshot and decides nothing.
//! 3. **CI** (B7): for every PR observed in this round, the check-runs of
//!    its head sha become a [`CiSnapshot`], which is stepped against the
//!    stored [`CiBaseline`] with [`next_baseline`]. A trigger is emitted
//!    **only** on [`BaselineStep::Changed`] — the first observation
//!    establishes the baseline silently, an unchanged fingerprint emits
//!    nothing, and a recovery that passes everything is flagged in the
//!    trigger meta. CI therefore rides on PR activity (it needs the head
//!    sha from the fetched pull); the transport seam deliberately has no
//!    PR-list endpoint, so a CI-only change on an otherwise quiet PR is
//!    picked up on the PR's next activity.
//!
//! # Poll-error semantics
//!
//! Each step fails soft: a failed fetch records the first error and the
//! remaining steps still run. If any step failed, the result carries
//! `poll_error` (the first error) and `next_cursor: None` — per the SPI
//! contract the caller then ignores the triggers and retries with the
//! previous cursor. That retry is safe by construction: trigger ids are
//! deterministic and the CI baseline only advances with the cursor, so the
//! retry re-derives exactly the same diff and ids.
//!
//! # Cursor encoding contract
//!
//! `PollCtx::cursor` / `PollResult::next_cursor` is one opaque string
//! carrying the source's whole round state as JSON:
//!
//! ```json
//! {
//!   "since": "2026-01-02T03:04:05Z",
//!   "ci": { "9": { "fingerprint": "a1..", "revision": 2, "failing": ["build"] } }
//! }
//! ```
//!
//! * `since` — the notifications watermark (RFC 3339). The next round passes
//!   it to [`GitHubTransport::notifications`] and `issue_comments`; it is
//!   advanced to the max `updated_at` seen among notifications.
//! * `ci` — per-PR-number [`CiBaseline`] (decimal PR number as the key) from
//!   the last fingerprint step.
//!
//! Parsing is defensive: a cursor that is not JSON, not an object, or whose
//! baseline entries do not deserialize degrades to the fresh-state first
//! poll (missing baselines re-establish silently via
//! [`BaselineStep::Initial`]), never to a poll error. Deterministic trigger
//! ids keep the resulting restart idempotent on everything else.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::gate::Addressing;
use crate::ids;
use crate::integrations::ci::{
    next_baseline, recovery_only_when_all_pass, BaselineStep, CheckState, CheckStatus, CiBaseline,
    CiSnapshot,
};
use crate::integrations::pull::{close_outcome, PullRef, PullState};
use crate::sources::{
    EnvVar, PollCtx, PollResult, ScopeRule, SourceCfg, SourcePolicyPart, ThreadKey, Trigger,
    WorkSource,
};

/// The trigger-text budget (plan D4: ≤ 4,000 chars per trigger).
const MAX_TRIGGER_TEXT: usize = 4_000;

/// The injectable I/O seam of the GitHub source.
///
/// Every method takes and returns plain [`Value`]s shaped like the GitHub
/// REST payloads named below — the transport owns auth, paging, rate-limit
/// retry, and envelope unwrapping, and the source stays pure logic. This is
/// what makes the poll round testable (the `FakeTransport` in this file's
/// tests) and the adapter hostable behind any client.
///
/// Payload shapes (only the fields this adapter reads are listed; extra
/// fields are ignored):
///
/// * `notifications` — array of `GET /notifications` items:
///   `{ "id", "updated_at": RFC3339, "reason", "repository": { "full_name" },
///   "subject": { "title", "url": ".../issues/42", "latest_comment_url",
///   "type": "Issue" | "PullRequest" | ... } }`.
/// * `issue` — one `GET /repos/{repo}/issues/{number}` object:
///   `{ "id", "number", "title", "body", "state", "user": { "login", "type" },
///   "created_at", "updated_at" }`.
/// * `issue_comments` — array of `GET .../issues/{number}/comments` items:
///   `{ "id", "body", "user": { "login", "type" }, "created_at",
///   "updated_at" }`.
/// * `pull` — one `GET /repos/{repo}/pulls/{number}` object:
///   `{ "number", "title", "body", "state": "open"|"closed", "merged": bool,
///   "user": { "login", "type" }, "head": { "ref", "sha",
///   "repo": { "full_name" } }, "created_at", "updated_at" }`.
/// * `pull_reviews` — array of `GET .../pulls/{number}/reviews` items:
///   `{ "id", "state": "APPROVED"|"CHANGES_REQUESTED"|"COMMENTED", "body",
///   "user": { "login", "type" }, "submitted_at" }`.
/// * `check_runs` — the flat array of check-run items for the sha (each
///   transport unwraps the `GET .../commits/{sha}/check-runs` envelope):
///   `{ "id", "name", "status": "queued"|"in_progress"|"completed",
///   "conclusion": "success"|"failure"|"neutral"|"skipped"|...,
///   "completed_at", "started_at" }`.
#[async_trait::async_trait]
pub trait GitHubTransport: Send + Sync {
    /// Notifications for the authenticated account, optionally only those
    /// updated at/after `since` (an RFC 3339 timestamp from the cursor).
    async fn notifications(&self, since: Option<&str>) -> Result<Vec<Value>, String>;

    /// One issue (a PR is also an issue in GitHub's data model).
    async fn issue(&self, number: u64) -> Result<Value, String>;

    /// The issue's (or PR's) comments, optionally only those updated at/after
    /// `since`.
    async fn issue_comments(&self, number: u64, since: Option<&str>) -> Result<Vec<Value>, String>;

    /// One pull request.
    async fn pull(&self, number: u64) -> Result<Value, String>;

    /// The pull request's reviews, optionally only those newer than `since`.
    async fn pull_reviews(&self, number: u64, since: Option<&str>) -> Result<Vec<Value>, String>;

    /// The check-runs on one head commit sha.
    async fn check_runs(&self, head_sha: &str) -> Result<Vec<Value>, String>;

    /// The transport's suggested seconds between polls, or `None` to let the
    /// scheduler fall back to [`GitHubSourceCfg::poll_seconds`].
    fn poll_interval_hint(&self) -> Option<u64>;
}

/// The GitHub source's own config schema (validated per source, plan D1).
///
/// Every field carries a serde default so stored configs stay readable as
/// the schema grows (repo rule in `AGENTS.md`). The observation switches
/// default to `true` — an instance with no explicit config observes the full
/// stream, mirroring [`crate::engine::github::GitHubConfig`]'s
/// `receive_all_*` defaults.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct GitHubSourceCfg {
    /// Seconds between poll rounds when the transport gives no hint.
    #[serde(default = "default_poll_seconds")]
    pub poll_seconds: u64,
    /// Observe issue objects (kind `issue`, scope row `issues`).
    #[serde(default = "default_on")]
    pub observe_issues: bool,
    /// Observe pull requests and their reviews (kinds `pull`/`pull_review`,
    /// scope row `pulls`). CI fingerprinting rides on observed PR activity
    /// (it needs the head sha), so this also gates CI indirectly.
    #[serde(default = "default_on")]
    pub observe_pulls: bool,
    /// Observe issue/PR comments (kind `issue_comment`, scope row
    /// `comments`).
    #[serde(default = "default_on")]
    pub observe_comments: bool,
    /// Fingerprint CI check-runs of observed PRs (kind `ci`, scope row `ci`).
    #[serde(default = "default_on")]
    pub observe_ci: bool,
}

fn default_poll_seconds() -> u64 {
    60
}

fn default_on() -> bool {
    true
}

impl Default for GitHubSourceCfg {
    fn default() -> Self {
        Self {
            poll_seconds: default_poll_seconds(),
            observe_issues: true,
            observe_pulls: true,
            observe_comments: true,
            observe_ci: true,
        }
    }
}

/// The poll-driven GitHub [`WorkSource`] (plan D1/D2) over one repository.
///
/// See the module docs for the round semantics, the cursor contract, and the
/// relationship to the webhook-path [`crate::engine::github::GitHubSource`].
pub struct GitHubSource {
    /// The observed repository as `owner/name`.
    repo: String,
    /// The GitHub login the agent works as; drives mention addressing, bot
    /// attestation ([`PullRef::is_agent_authored`]), and the default bot list.
    agent_login: String,
    /// The injected I/O seam.
    transport: Arc<dyn GitHubTransport>,
    /// This source's declared policy part (allowed logins, bots, cells).
    policy: SourcePolicyPart,
    /// The validated per-instance config.
    cfg: GitHubSourceCfg,
    /// The canonical instance id (`Trigger::source_id`); derived from the
    /// repo so one deployment can observe several repos as distinct sources.
    source_id: String,
}

impl GitHubSource {
    /// Build a source over `repo` (`owner/name`) acting as `agent_login`.
    ///
    /// The policy part starts from the defaults with the agent's own login
    /// seeded into [`SourcePolicyPart::bots`] (its own events are bot events
    /// by rule 1 of the gate); [`GitHubSource::with_policy`] replaces it.
    pub fn new(
        repo: impl Into<String>,
        agent_login: impl Into<String>,
        transport: Arc<dyn GitHubTransport>,
        cfg: GitHubSourceCfg,
    ) -> Self {
        let repo = repo.into();
        let agent_login = agent_login.into();
        let mut policy = SourcePolicyPart::default();
        if !agent_login.is_empty() {
            policy.bots.push(agent_login.clone());
        }
        let source_id = format!("github-{}", repo.replace('/', "-"));
        Self {
            repo,
            agent_login,
            transport,
            policy,
            cfg,
            source_id,
        }
    }

    /// Replace the declared policy part (allowed logins, bots, cells).
    pub fn with_policy(mut self, policy: SourcePolicyPart) -> Self {
        self.policy = policy;
        self
    }

    /// Seconds the scheduler should wait between rounds: the transport's
    /// hint when it has one, else [`GitHubSourceCfg::poll_seconds`].
    pub fn poll_interval_hint(&self) -> Option<u64> {
        Some(
            self.transport
                .poll_interval_hint()
                .unwrap_or(self.cfg.poll_seconds),
        )
    }

    /// The scope rule for one stream row (`"issues" | "pulls" | "comments" |
    /// "ci"`): the row label is the stream name, and `observes_all`/`listened`
    /// are the corresponding observe switch. Unknown rows are unlistened.
    ///
    /// The registry maps these stream rows onto the gate's admission table
    /// when wiring, keyed by the trigger's meta `row` field.
    pub fn scope_for(&self, row: &str) -> ScopeRule {
        scope_of(&self.cfg, row)
    }

    /// Turn a comment payload into a trigger (`None` when the payload lacks
    /// a usable id/number).
    fn comment_trigger(&self, comment: &Value, number: u64, is_pull: bool) -> Option<Trigger> {
        let id = comment.get("id")?.as_u64()?;
        let login = str_at(comment, &["user", "login"]).unwrap_or("unknown");
        let user_type = str_at(comment, &["user", "type"]);
        let body = str_at(comment, &["body"]).unwrap_or_default();
        let updated = str_at(comment, &["updated_at"]).unwrap_or_default();
        let native_id = format!("comment:{id}@{updated}");
        let meta = json!({
            "row": "comments",
            "number": number,
            "is_pull": is_pull,
            "comment_id": id,
        });
        Some(self.trigger(
            "issue_comment",
            native_id,
            login,
            login_is_bot(login, user_type),
            address_detection(body, &self.agent_login),
            body,
            updated,
            number,
            meta,
        ))
    }

    /// Turn an issue payload into a trigger.
    fn issue_trigger(&self, issue: &Value) -> Option<Trigger> {
        let number = issue.get("number")?.as_u64()?;
        let login = str_at(issue, &["user", "login"]).unwrap_or("unknown");
        let user_type = str_at(issue, &["user", "type"]);
        let body = str_at(issue, &["body"]).unwrap_or_default();
        let title = str_at(issue, &["title"]).unwrap_or_default();
        let updated = str_at(issue, &["updated_at"]).unwrap_or_default();
        let native_id = format!("issue:{number}@{updated}");
        let meta = json!({
            "row": "issues",
            "number": number,
            "title": title,
            "state": str_at(issue, &["state"]),
        });
        Some(self.trigger(
            "issue",
            native_id,
            login,
            login_is_bot(login, user_type),
            address_detection(body, &self.agent_login),
            body,
            updated,
            number,
            meta,
        ))
    }

    /// Turn a pull-request payload into a trigger, embedding the
    /// [`PullRef`] state facts (plan B7) into the meta.
    ///
    /// No claim decision is made here: that needs the ticket record
    /// (see the module docs).
    fn pull_trigger(&self, pull: &Value) -> Option<Trigger> {
        let number = pull.get("number")?.as_u64()?;
        let login = str_at(pull, &["user", "login"]).unwrap_or("unknown");
        let user_type = str_at(pull, &["user", "type"]);
        let body = str_at(pull, &["body"]).unwrap_or_default();
        let title = str_at(pull, &["title"]).unwrap_or_default();
        let updated = str_at(pull, &["updated_at"]).unwrap_or_default();
        let state = pull_state(pull);
        let pull_ref = PullRef {
            number,
            head_branch: str_at(pull, &["head", "ref"])
                .unwrap_or_default()
                .to_string(),
            head_repo: str_at(pull, &["head", "repo", "full_name"])
                .unwrap_or_default()
                .to_string(),
            author: login.to_string(),
            is_agent_authored: self.is_agent_login(login),
            state,
        };
        let native_id = format!("pull:{number}@{updated}");
        let meta = json!({
            "row": "pulls",
            "number": number,
            "title": title,
            "head_branch": pull_ref.head_branch,
            "head_sha": str_at(pull, &["head", "sha"]),
            "head_repo": pull_ref.head_repo,
            "state": serde_json::to_value(state).unwrap_or(Value::Null),
            "merged": pull.get("merged").and_then(Value::as_bool),
            "close_outcome": close_outcome(state).map(|outcome| outcome.as_str()),
            "pull_ref": serde_json::to_value(&pull_ref).unwrap_or(Value::Null),
        });
        Some(self.trigger(
            "pull",
            native_id,
            login,
            login_is_bot(login, user_type),
            address_detection(body, &self.agent_login),
            body,
            updated,
            number,
            meta,
        ))
    }

    /// Turn a review payload into a trigger.
    fn review_trigger(&self, review: &Value, number: u64) -> Option<Trigger> {
        let id = review.get("id")?.as_u64()?;
        let login = str_at(review, &["user", "login"]).unwrap_or("unknown");
        let user_type = str_at(review, &["user", "type"]);
        let body = str_at(review, &["body"]).unwrap_or_default();
        let submitted = str_at(review, &["submitted_at"]).unwrap_or_default();
        let state = str_at(review, &["state"]).unwrap_or_default();
        let native_id = format!("review:{id}@{submitted}");
        let meta = json!({
            "row": "pulls",
            "number": number,
            "review_id": id,
            "review_state": state,
        });
        Some(self.trigger(
            "pull_review",
            native_id,
            login,
            login_is_bot(login, user_type),
            address_detection(body, &self.agent_login),
            body,
            submitted,
            number,
            meta,
        ))
    }

    /// Build the B7 CI trigger for one [`BaselineStep::Changed`].
    #[allow(clippy::too_many_arguments)]
    fn ci_trigger(
        &self,
        number: u64,
        head_sha: &str,
        revision: u64,
        fingerprint: &str,
        newly_failing: &[String],
        recovered: &[String],
        recovery: bool,
        at: i64,
    ) -> Trigger {
        let native_id = format!("ci:{number}:{fingerprint}:{revision}");
        let text = if recovery {
            format!("CI recovered on PR #{number}: all checks pass.")
        } else {
            format!(
                "CI failing set changed on PR #{number}: newly failing [{}], recovered [{}].",
                newly_failing.join(", "),
                recovered.join(", ")
            )
        };
        let meta = json!({
            "row": "ci",
            "number": number,
            "head_sha": head_sha,
            "fingerprint": fingerprint,
            "revision": revision,
            "newly_failing": newly_failing,
            "recovered": recovered,
            "recovery": recovery,
        });
        self.trigger(
            "ci",
            native_id,
            "github-actions[bot]",
            true,
            Addressing::None,
            &text,
            "",
            number,
            meta,
        )
        .with_at(at)
    }

    /// The common trigger constructor: deterministic id, thread key, trust,
    /// text budget (plan D4), and the `row`-tagged meta.
    #[allow(clippy::too_many_arguments)]
    fn trigger(
        &self,
        kind: &str,
        native_id: String,
        actor: &str,
        actor_is_bot: bool,
        addressed: Addressing,
        text: &str,
        updated_at: &str,
        number: u64,
        meta: Value,
    ) -> Trigger {
        Trigger {
            id: ids::key(&["github", &native_id]),
            source_id: self.source_id.clone(),
            kind: kind.to_string(),
            actor: actor.to_string(),
            actor_is_bot,
            addressed,
            text: budget_text(text),
            at: epoch_ms(updated_at),
            thread_key: thread_key(number),
            native_id,
            trust: if actor_is_bot {
                crate::sources::Trust::Machine
            } else {
                crate::sources::Trust::External
            },
            meta,
        }
    }

    /// Whether `login` is the agent identity this source works as.
    fn is_agent_login(&self, login: &str) -> bool {
        !self.agent_login.is_empty() && login == self.agent_login
    }

    /// Expand one `PullRequest`-subject notification: fetch the pull, emit
    /// the `pull` trigger plus its new comments and reviews, and register
    /// the head sha for the CI step.
    async fn observe_pull(
        &self,
        number: u64,
        since: Option<&str>,
        triggers: &mut Vec<Trigger>,
        seen: &mut HashSet<String>,
        error: &mut Option<String>,
        pulls_seen: &mut Vec<(u64, String)>,
    ) {
        let pull = match self.transport.pull(number).await {
            Ok(pull) => pull,
            Err(e) => {
                error.get_or_insert_with(|| format!("pull {number}: {e}"));
                return;
            }
        };
        if let Some(sha) = str_at(&pull, &["head", "sha"]) {
            pulls_seen.push((number, sha.to_string()));
        }
        if self.cfg.observe_pulls {
            if let Some(trigger) = self.pull_trigger(&pull) {
                push_new(triggers, seen, trigger);
            }
            match self.transport.pull_reviews(number, since).await {
                Ok(reviews) => {
                    for review in &reviews {
                        if let Some(trigger) = self.review_trigger(review, number) {
                            push_new(triggers, seen, trigger);
                        }
                    }
                }
                Err(e) => {
                    error.get_or_insert_with(|| format!("pull_reviews {number}: {e}"));
                }
            }
        }
        self.observe_comments(number, true, since, triggers, seen, error)
            .await;
    }

    /// Expand one `Issue`-subject notification: fetch the issue, emit its
    /// new comments, and emit the `issue` trigger only when the issue's own
    /// state changed — GitHub stamps `issue.updated_at` with the comment
    /// time when a comment causes the update, so an issue update not
    /// explained by any fetched comment is an issue-body/state change.
    async fn observe_issue(
        &self,
        number: u64,
        since: Option<&str>,
        triggers: &mut Vec<Trigger>,
        seen: &mut HashSet<String>,
        error: &mut Option<String>,
    ) {
        let issue = if self.cfg.observe_issues {
            match self.transport.issue(number).await {
                Ok(issue) => Some(issue),
                Err(e) => {
                    error.get_or_insert_with(|| format!("issue {number}: {e}"));
                    None
                }
            }
        } else {
            None
        };
        let max_comment_updated = self
            .observe_comments(number, false, since, triggers, seen, error)
            .await;
        let Some(issue) = issue else {
            return;
        };
        let issue_updated = str_at(&issue, &["updated_at"]);
        let comment_explains = match (issue_updated, &max_comment_updated) {
            (Some(issue_at), Some(comment_at)) => issue_at <= comment_at.as_str(),
            // A missing timestamp cannot be explained — emit; the id stays
            // deterministic and the callers dedupe.
            _ => false,
        };
        if !comment_explains {
            if let Some(trigger) = self.issue_trigger(&issue) {
                push_new(triggers, seen, trigger);
            }
        }
    }

    /// Fetch and emit the new comments of one issue/PR number; returns the
    /// max `updated_at` among them (for the issue-trigger heuristic).
    async fn observe_comments(
        &self,
        number: u64,
        is_pull: bool,
        since: Option<&str>,
        triggers: &mut Vec<Trigger>,
        seen: &mut HashSet<String>,
        error: &mut Option<String>,
    ) -> Option<String> {
        if !self.cfg.observe_comments {
            return None;
        }
        let comments = match self.transport.issue_comments(number, since).await {
            Ok(comments) => comments,
            Err(e) => {
                error.get_or_insert_with(|| format!("issue_comments {number}: {e}"));
                return None;
            }
        };
        let mut max_updated: Option<String> = None;
        for comment in &comments {
            if let Some(updated) = str_at(comment, &["updated_at"]) {
                max_updated = Some(match max_updated {
                    Some(current) if current.as_str() >= updated => current,
                    _ => updated.to_string(),
                });
            }
            if let Some(trigger) = self.comment_trigger(comment, number, is_pull) {
                push_new(triggers, seen, trigger);
            }
        }
        max_updated
    }

    /// Step one PR's CI baseline against the fresh check-runs of its head
    /// sha (plan B7); emits a trigger only on [`BaselineStep::Changed`] and
    /// stores the stepped baseline back into the cursor state.
    async fn ci_step(
        &self,
        number: u64,
        head_sha: &str,
        baselines: &mut BTreeMap<String, CiBaseline>,
        triggers: &mut Vec<Trigger>,
        seen: &mut HashSet<String>,
        error: &mut Option<String>,
    ) {
        let runs = match self.transport.check_runs(head_sha).await {
            Ok(runs) => runs,
            Err(e) => {
                error.get_or_insert_with(|| format!("check_runs {number}: {e}"));
                return;
            }
        };
        let checks: Vec<CheckStatus> = runs.iter().filter_map(check_from_json).collect();
        let at = runs
            .iter()
            .filter_map(|run| {
                str_at(run, &["completed_at"])
                    .or_else(|| str_at(run, &["started_at"]))
                    .map(epoch_ms)
            })
            .max()
            .unwrap_or(0);
        let snapshot = CiSnapshot { checks };
        let key = number.to_string();
        let prev = baselines.get(&key).cloned();
        let empty = BTreeSet::new();
        let recovery = recovery_only_when_all_pass(
            prev.as_ref().map_or(&empty, CiBaseline::failing),
            &snapshot,
        );
        match next_baseline(prev.as_ref(), &snapshot) {
            BaselineStep::Initial { baseline } => {
                baselines.insert(key, baseline);
            }
            BaselineStep::Unchanged => {}
            BaselineStep::Changed {
                baseline,
                newly_failing,
                recovered,
            } => {
                let revision = baseline.revision();
                let fingerprint = baseline.fingerprint().to_string();
                baselines.insert(key, baseline);
                push_new(
                    triggers,
                    seen,
                    self.ci_trigger(
                        number,
                        head_sha,
                        revision,
                        &fingerprint,
                        &newly_failing,
                        &recovered,
                        recovery,
                        at,
                    ),
                );
            }
        }
    }
}

/// The thread key of one GitHub issue/PR number: `github:<number>`. Issues
/// and PRs share one number space in GitHub's data model, so the key is
/// unambiguous within the configured repo — and stable across restarts.
fn thread_key(number: u64) -> ThreadKey {
    ThreadKey(format!("github:{number}"))
}

/// Boundary-safe `@mention` detection (case-insensitive) used for
/// [`Addressing::Mention`].
///
/// `@{agent_login}` matches only when:
///
/// * the character before the `@` is not an email-ish word character
///   (ASCII alphanumeric, `_`, `-`, or `.`) — so `x@agent` and
///   `first.last@agent` are email addresses, not mentions; and
/// * the character after the login is not a GitHub login character
///   (ASCII alphanumeric, `_`, `-`) — so `@agentbot` is *not* a mention of
///   `agent`.
///
/// A mention at the very start of the body, after whitespace, or inside
/// brackets (`(@agent)`) matches. An empty body or login never matches.
pub fn address_detection(body: &str, agent_login: &str) -> Addressing {
    if body.is_empty() || agent_login.is_empty() {
        return Addressing::None;
    }
    let hay = body.to_lowercase();
    let needle = format!("@{}", agent_login.to_lowercase());
    let bytes = hay.as_bytes();
    let mut start = 0;
    while let Some(offset) = hay[start..].find(&needle) {
        let at = start + offset;
        let end = at + needle.len();
        let before_free = at == 0 || !is_emailish_char(bytes[at - 1]);
        let after_free = end >= bytes.len() || !is_login_char(bytes[end]);
        if before_free && after_free {
            return Addressing::Mention;
        }
        // Advance past the `@` (ASCII, so `at + 1` is a char boundary).
        start = at + 1;
    }
    Addressing::None
}

/// A character that, immediately before the `@`, makes it an email address
/// rather than a mention.
fn is_emailish_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
}

/// A character GitHub logins are made of; a login char right after the
/// matched name means the mention names a longer login.
fn is_login_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

/// Whether a GitHub actor is a bot: the login carries the `[bot]` suffix
/// (App and Bot accounts) or the payload's `user.type` is `Bot`.
pub fn login_is_bot(login: &str, user_type: Option<&str>) -> bool {
    login.ends_with("[bot]") || user_type.is_some_and(|t| t.eq_ignore_ascii_case("Bot"))
}

/// Trim a body to the plan D4 trigger-text budget on a char boundary.
fn budget_text(body: &str) -> String {
    if body.chars().count() <= MAX_TRIGGER_TEXT {
        body.to_string()
    } else {
        body.chars().take(MAX_TRIGGER_TEXT).collect()
    }
}

/// Parse an RFC 3339 timestamp into epoch milliseconds (`0` when absent or
/// malformed — the serde-default sentinel of [`Trigger::at`]).
fn epoch_ms(timestamp: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(timestamp)
        .map(|t| t.timestamp_millis())
        .unwrap_or(0)
}

/// Read a nested string field (`["user"]["login"]` style) from a payload.
fn str_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str()
}

/// Read the PR number out of a notification subject URL
/// (`https://api.github.com/repos/o/r/issues/42` → `42`).
fn number_from_url(url: &str) -> Option<u64> {
    url.rsplit('/')
        .find(|segment| !segment.is_empty())?
        .parse()
        .ok()
}

/// Map a pull payload onto [`PullState`] (plan B7: merged beats closed).
fn pull_state(pull: &Value) -> PullState {
    if pull.get("merged").and_then(Value::as_bool).unwrap_or(false) {
        PullState::Merged
    } else {
        match str_at(pull, &["state"]) {
            Some("closed") => PullState::Closed,
            _ => PullState::Open,
        }
    }
}

/// Map one check-run payload onto a [`CheckStatus`].
///
/// Only `status == "completed"` consults the conclusion, and only the
/// explicit `"failure"` conclusion enters the failing set: cancelled,
/// timed-out, and unknown terminal conclusions degrade to
/// [`CheckState::Pending`], which by the fingerprint algebra can never fire
/// a trigger (conservative: no CI trigger without an explicit failure).
fn check_from_json(run: &Value) -> Option<CheckStatus> {
    let name = str_at(run, &["name"])?.to_string();
    let state = if str_at(run, &["status"]) != Some("completed") {
        CheckState::Pending
    } else {
        match str_at(run, &["conclusion"]) {
            Some("success") => CheckState::Success,
            Some("failure") => CheckState::Failure,
            Some("neutral") => CheckState::Neutral,
            Some("skipped") => CheckState::Skipped,
            Some("stale") => CheckState::Stale,
            _ => CheckState::Pending,
        }
    };
    Some(CheckStatus { name, state })
}

/// Push a trigger unless this round already emitted its deterministic id.
fn push_new(triggers: &mut Vec<Trigger>, seen: &mut HashSet<String>, trigger: Trigger) {
    if seen.insert(trigger.id.clone()) {
        triggers.push(trigger);
    }
}

/// The scope rule of one stream row under a config: `observes_all` and
/// `listened` are the corresponding observe switch.
fn scope_of(cfg: &GitHubSourceCfg, row: &str) -> ScopeRule {
    let observed = match row {
        "issues" => cfg.observe_issues,
        "pulls" => cfg.observe_pulls,
        "comments" => cfg.observe_comments,
        "ci" => cfg.observe_ci,
        _ => false,
    };
    ScopeRule {
        row: row.to_string(),
        observes_all: observed,
        listened: observed,
    }
}

/// The aggregate scope of a whole instance: the rule of the first observed
/// stream in the fixed `issues → pulls → comments → ci` order (each stream's
/// own rule is available via [`GitHubSource::scope_for`]). A source that
/// observes nothing is configured but unlistened.
fn aggregate_scope(cfg: &GitHubSourceCfg) -> ScopeRule {
    for row in ["issues", "pulls", "comments", "ci"] {
        if scope_of(cfg, row).listened {
            return scope_of(cfg, row);
        }
    }
    ScopeRule {
        row: "issues".to_string(),
        observes_all: false,
        listened: false,
    }
}

/// The cursor's round state: the notifications watermark plus the per-PR CI
/// baselines (see the module docs for the encoding contract).
#[derive(Debug, Clone, Default)]
struct CursorState {
    /// The notifications watermark (`null` on the first poll).
    since: Option<String>,
    /// The CI baseline per PR number (decimal key).
    ci: BTreeMap<String, CiBaseline>,
}

impl CursorState {
    /// Parse the stored cursor defensively: anything that does not decode
    /// into the documented shape degrades to the fresh first-poll state.
    fn parse(cursor: Option<&str>) -> Self {
        let Some(raw) = cursor else {
            return Self::default();
        };
        let Ok(value) = serde_json::from_str::<Value>(raw.trim()) else {
            return Self::default();
        };
        if !value.is_object() {
            return Self::default();
        }
        let since = value
            .get("since")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let mut ci = BTreeMap::new();
        if let Some(entries) = value.get("ci").and_then(Value::as_object) {
            for (key, entry) in entries {
                if let Ok(baseline) = serde_json::from_value::<CiBaseline>(entry.clone()) {
                    ci.insert(key.clone(), baseline);
                }
            }
        }
        Self { since, ci }
    }

    /// Encode into the documented cursor JSON (the serialization of a
    /// [`Value`]-shaped document cannot fail; the fallback keeps `{}`).
    fn encode(&self) -> String {
        let ci: BTreeMap<&String, Value> = self
            .ci
            .iter()
            .map(|(key, baseline)| (key, serde_json::to_value(baseline).unwrap_or(Value::Null)))
            .collect();
        serde_json::to_string(&json!({ "since": self.since, "ci": ci }))
            .unwrap_or_else(|_| "{}".to_string())
    }
}

#[async_trait::async_trait]
impl WorkSource for GitHubSource {
    fn id(&self) -> &str {
        &self.source_id
    }

    fn scope(&self, cfg: &SourceCfg) -> ScopeRule {
        // The registry owns the validated config; a config that does not
        // parse falls back to the defaults (never a panic, plan D1).
        let parsed: GitHubSourceCfg = serde_json::from_value(cfg.clone()).unwrap_or_default();
        aggregate_scope(&parsed)
    }

    async fn poll(&self, cx: &PollCtx) -> PollResult {
        let mut state = CursorState::parse(cx.cursor.as_deref());
        let since = state.since.clone();
        let mut triggers: Vec<Trigger> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut error: Option<String> = None;
        // (number, head sha) of every PR fetched this round, for the CI step.
        let mut pulls_seen: Vec<(u64, String)> = Vec::new();
        let mut max_updated: Option<String> = None;

        // (a) Notifications → issue/PR/comment/review triggers.
        match self.transport.notifications(since.as_deref()).await {
            Ok(notifications) => {
                for notification in &notifications {
                    // The notifications stream is account-wide; keep only our
                    // repo's items (defensively: a missing repo field falls
                    // through for single-repo transports).
                    if let Some(repo) = str_at(notification, &["repository", "full_name"]) {
                        if repo != self.repo {
                            continue;
                        }
                    }
                    if let Some(updated) = str_at(notification, &["updated_at"]) {
                        max_updated = Some(match max_updated {
                            Some(current) if current.as_str() >= updated => current,
                            _ => updated.to_string(),
                        });
                    }
                    let subject_type =
                        str_at(notification, &["subject", "type"]).unwrap_or_default();
                    let Some(number) =
                        str_at(notification, &["subject", "url"]).and_then(number_from_url)
                    else {
                        continue;
                    };
                    match subject_type {
                        "PullRequest" => {
                            if self.cfg.observe_pulls || self.cfg.observe_comments {
                                self.observe_pull(
                                    number,
                                    since.as_deref(),
                                    &mut triggers,
                                    &mut seen,
                                    &mut error,
                                    &mut pulls_seen,
                                )
                                .await;
                            }
                        }
                        "Issue" => {
                            if self.cfg.observe_issues || self.cfg.observe_comments {
                                self.observe_issue(
                                    number,
                                    since.as_deref(),
                                    &mut triggers,
                                    &mut seen,
                                    &mut error,
                                )
                                .await;
                            }
                        }
                        // Releases, discussions, ... are not work triggers.
                        _ => {}
                    }
                }
            }
            Err(e) => {
                error.get_or_insert_with(|| format!("notifications: {e}"));
            }
        }

        // (b/c) CI fingerprint step for every PR observed this round (B7).
        if self.cfg.observe_ci {
            let mut baselines = std::mem::take(&mut state.ci);
            for (number, head_sha) in &pulls_seen {
                self.ci_step(
                    *number,
                    head_sha,
                    &mut baselines,
                    &mut triggers,
                    &mut seen,
                    &mut error,
                )
                .await;
            }
            state.ci = baselines;
        }

        // (d) Cursor advance: only on a fully clean round (see the SPI
        // contract on `PollResult::poll_error` — the caller retries the
        // previous cursor and deterministic ids make that idempotent).
        if let Some(e) = error {
            return PollResult {
                triggers,
                next_cursor: None,
                poll_error: Some(e),
            };
        }
        if let Some(updated) = max_updated {
            state.since = Some(updated);
        }
        PollResult {
            triggers,
            next_cursor: Some(state.encode()),
            poll_error: None,
        }
    }

    fn thread_of(&self, t: &Trigger) -> ThreadKey {
        // Prefer the canonical recomputation from the payload's number; the
        // embedded key is the fallback for triggers of other shapes.
        if let Some(number) = t.meta.get("number").and_then(Value::as_u64) {
            return thread_key(number);
        }
        if !t.thread_key.as_str().is_empty() {
            return t.thread_key.clone();
        }
        ThreadKey::default()
    }

    fn policy_part(&self) -> Option<SourcePolicyPart> {
        Some(self.policy.clone())
    }

    fn environment(&self) -> Vec<EnvVar> {
        // `PHOENIX_GITHUB_ACCOUNT` is the repository owner (the `owner`
        // half of `owner/name`); the whole repo is the fallback when the
        // name carries no slash.
        let account = match self.repo.split_once('/') {
            Some((owner, _)) if !owner.is_empty() => owner.to_string(),
            _ => self.repo.clone(),
        };
        vec![
            EnvVar {
                key: "PHOENIX_GITHUB_REPOSITORY".to_string(),
                value: self.repo.clone(),
                description: "GitHub repository (owner/name) this source polls.".to_string(),
            },
            EnvVar {
                key: "PHOENIX_GITHUB_ACCOUNT".to_string(),
                value: account,
                description: "GitHub account (repository owner) the source operates under."
                    .to_string(),
            },
        ]
    }
}

impl Trigger {
    /// Overwrite the trigger timestamp — used by the CI trigger, whose
    /// `at` comes from the check-run payloads rather than an `updated_at`
    /// field.
    fn with_at(mut self, at: i64) -> Trigger {
        self.at = at;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "acme/widgets";
    const AGENT: &str = "agentbot";

    // ------------------------------------------------------------------
    // FakeTransport: Vec/map-backed canned GitHub payloads.
    // ------------------------------------------------------------------

    /// A transport returning canned GitHub-shaped JSON. Map lookups that
    /// miss return an error, which doubles as a knob for exercising the
    /// poll-error paths.
    struct FakeTransport {
        notifications: Result<Vec<Value>, String>,
        issues: BTreeMap<u64, Value>,
        comments: BTreeMap<u64, Vec<Value>>,
        pulls: BTreeMap<u64, Value>,
        reviews: BTreeMap<u64, Vec<Value>>,
        check_runs: BTreeMap<String, Vec<Value>>,
        hint: Option<u64>,
    }

    impl Default for FakeTransport {
        fn default() -> Self {
            Self {
                notifications: Ok(Vec::new()),
                issues: BTreeMap::new(),
                comments: BTreeMap::new(),
                pulls: BTreeMap::new(),
                reviews: BTreeMap::new(),
                check_runs: BTreeMap::new(),
                hint: None,
            }
        }
    }

    #[async_trait::async_trait]
    impl GitHubTransport for FakeTransport {
        async fn notifications(&self, _since: Option<&str>) -> Result<Vec<Value>, String> {
            self.notifications.clone()
        }

        async fn issue(&self, number: u64) -> Result<Value, String> {
            self.issues
                .get(&number)
                .cloned()
                .ok_or_else(|| format!("no canned issue {number}"))
        }

        async fn issue_comments(
            &self,
            number: u64,
            _since: Option<&str>,
        ) -> Result<Vec<Value>, String> {
            self.comments
                .get(&number)
                .cloned()
                .ok_or_else(|| format!("no canned comments for {number}"))
        }

        async fn pull(&self, number: u64) -> Result<Value, String> {
            self.pulls
                .get(&number)
                .cloned()
                .ok_or_else(|| format!("no canned pull {number}"))
        }

        async fn pull_reviews(
            &self,
            number: u64,
            _since: Option<&str>,
        ) -> Result<Vec<Value>, String> {
            self.reviews
                .get(&number)
                .cloned()
                .ok_or_else(|| format!("no canned reviews for {number}"))
        }

        async fn check_runs(&self, head_sha: &str) -> Result<Vec<Value>, String> {
            self.check_runs
                .get(head_sha)
                .cloned()
                .ok_or_else(|| format!("no canned check-runs for {head_sha}"))
        }

        fn poll_interval_hint(&self) -> Option<u64> {
            self.hint
        }
    }

    // ------------------------------------------------------------------
    // Payload builders (GitHub REST shapes).
    // ------------------------------------------------------------------

    fn notification(number: u64, subject_type: &str, updated: &str) -> Value {
        json!({
            "id": format!("notif-{number}-{subject_type}"),
            "updated_at": updated,
            "reason": "mention",
            "repository": { "full_name": REPO },
            "subject": {
                "title": format!("Subject {number}"),
                "url": format!("https://api.github.com/repos/{REPO}/issues/{number}"),
                "latest_comment_url":
                    format!("https://api.github.com/repos/{REPO}/issues/comments/1"),
                "type": subject_type,
            }
        })
    }

    fn comment(id: u64, login: &str, login_type: &str, body: &str, updated: &str) -> Value {
        json!({
            "id": id,
            "body": body,
            "user": { "login": login, "type": login_type },
            "created_at": updated,
            "updated_at": updated,
        })
    }

    fn issue(number: u64, login: &str, body: &str, updated: &str) -> Value {
        json!({
            "id": format!("issue-{number}"),
            "number": number,
            "title": format!("Issue #{number}"),
            "body": body,
            "state": "open",
            "user": { "login": login, "type": "User" },
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": updated,
        })
    }

    fn pull(
        number: u64,
        login: &str,
        state: &str,
        merged: bool,
        sha: &str,
        updated: &str,
    ) -> Value {
        json!({
            "number": number,
            "title": format!("PR #{number}"),
            "body": format!("Body of PR #{number}"),
            "state": state,
            "merged": merged,
            "user": { "login": login, "type": "User" },
            "head": {
                "ref": "agent/fix-foo",
                "sha": sha,
                "repo": { "full_name": REPO },
            },
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": updated,
        })
    }

    fn check_run(name: &str, status: &str, conclusion: &str) -> Value {
        json!({
            "id": format!("run-{name}"),
            "name": name,
            "status": status,
            "conclusion": conclusion,
            "completed_at": "2026-01-02T05:00:00Z",
        })
    }

    fn source(transport: FakeTransport) -> GitHubSource {
        GitHubSource::new(REPO, AGENT, Arc::new(transport), GitHubSourceCfg::default())
    }

    /// Kinds of the triggers a round produced.
    fn kinds(result: &PollResult) -> Vec<&str> {
        result.triggers.iter().map(|t| t.kind.as_str()).collect()
    }

    // ------------------------------------------------------------------
    // Round behavior.
    // ------------------------------------------------------------------

    /// A notification for a commented issue produces exactly the comment
    /// trigger (the issue's own update is explained by the comment), with
    /// the documented deterministic id, mention addressing, and thread key
    /// — and re-polling the advanced cursor re-derives the same id.
    #[tokio::test]
    async fn notification_comment_trigger_is_deterministic_and_addresses() {
        let mut transport = FakeTransport::default();
        transport.notifications = Ok(vec![notification(7, "Issue", "2026-01-02T03:04:05Z")]);
        transport
            .issues
            .insert(7, issue(7, "prem", "please look", "2026-01-02T03:04:00Z"));
        transport.comments.insert(
            7,
            vec![comment(
                900,
                "prem",
                "User",
                "@agentbot please fix it",
                "2026-01-02T03:04:06Z",
            )],
        );
        let source = source(transport);

        let first = source.poll(&PollCtx { cursor: None }).await;
        assert_eq!(
            kinds(&first),
            vec!["issue_comment"],
            "one trigger: the comment"
        );
        assert!(first.poll_error.is_none());

        let trigger = &first.triggers[0];
        assert_eq!(
            trigger.id,
            ids::key(&["github", "comment:900@2026-01-02T03:04:06Z"])
        );
        assert_eq!(trigger.addressed, Addressing::Mention);
        assert_eq!(trigger.thread_key, thread_key(7));
        assert_eq!(trigger.thread_key.as_str(), "github:7");
        assert_eq!(trigger.actor, "prem");
        assert_eq!(trigger.trust, crate::sources::Trust::External);
        assert_eq!(trigger.meta["row"], "comments");
        assert_eq!(trigger.meta["number"], 7);

        // Deterministic across rounds: the same native event re-derived on
        // the next poll carries the same id (the caller dedupes on it).
        let second = source
            .poll(&PollCtx {
                cursor: first.next_cursor.clone(),
            })
            .await;
        assert_eq!(second.triggers[0].id, trigger.id);
        // The watermark advanced to the notification's updated_at.
        let cursor: Value = serde_json::from_str(first.next_cursor.as_deref().unwrap()).unwrap();
        assert_eq!(cursor["since"], "2026-01-02T03:04:05Z");
    }

    /// An issue notification whose issue update is *not* explained by a
    /// comment (issue.updated_at newer than every comment) emits the issue
    /// trigger itself.
    #[tokio::test]
    async fn issue_trigger_fires_when_the_issue_itself_changed() {
        let mut transport = FakeTransport::default();
        transport.notifications = Ok(vec![notification(7, "Issue", "2026-01-02T09:00:00Z")]);
        transport.issues.insert(
            7,
            issue(7, "prem", "@agentbot renamed", "2026-01-02T09:00:00Z"),
        );
        transport.comments.insert(
            7,
            vec![comment(
                900,
                "prem",
                "User",
                "earlier chatter",
                "2026-01-02T03:04:06Z",
            )],
        );
        let source = source(transport);

        let result = source.poll(&PollCtx { cursor: None }).await;
        assert_eq!(kinds(&result), vec!["issue_comment", "issue"]);
        let issue_trigger = result.triggers.last().unwrap();
        assert_eq!(issue_trigger.addressed, Addressing::Mention);
        assert_eq!(issue_trigger.meta["row"], "issues");
        assert_eq!(issue_trigger.meta["title"], "Issue #7");
    }

    /// A bot comment is flagged as a bot via both detection channels and
    /// carries `Trust::Machine`; a human stays `Trust::External`.
    #[tokio::test]
    async fn bot_comment_is_machine_authored() {
        let mut transport = FakeTransport::default();
        transport.notifications = Ok(vec![notification(7, "Issue", "2026-01-02T03:04:05Z")]);
        transport
            .issues
            .insert(7, issue(7, "prem", "body", "2026-01-02T03:00:00Z"));
        transport.comments.insert(
            7,
            vec![
                comment(
                    901,
                    "dependabot[bot]",
                    "Bot",
                    "dependency bump",
                    "2026-01-02T03:01:00Z",
                ),
                comment(
                    902,
                    "ci-runner",
                    "Bot",
                    "no [bot] suffix, but type Bot",
                    "2026-01-02T03:02:00Z",
                ),
                comment(903, "prem", "User", "human", "2026-01-02T03:03:00Z"),
            ],
        );
        let source = source(transport);

        let result = source.poll(&PollCtx { cursor: None }).await;
        let by_id = |id: u64| {
            result
                .triggers
                .iter()
                .find(|t| t.native_id.starts_with(&format!("comment:{id}@")))
                .unwrap()
        };
        for id in [901, 902] {
            let trigger = by_id(id);
            assert!(trigger.actor_is_bot, "comment {id} must be a bot");
            assert_eq!(trigger.trust, crate::sources::Trust::Machine);
        }
        let human = by_id(903);
        assert!(!human.actor_is_bot);
        assert_eq!(human.trust, crate::sources::Trust::External);
    }

    /// A `PullRequest` notification emits the pull trigger with the B7
    /// state facts in the meta: state, merged flag, and the B1
    /// `close_outcome` (`merged` / `closed` / `null` while open).
    #[tokio::test]
    async fn pr_trigger_carries_close_outcome_and_state_facts() {
        let mut merged_transport = FakeTransport::default();
        merged_transport.notifications =
            Ok(vec![notification(9, "PullRequest", "2026-01-02T03:04:05Z")]);
        merged_transport.pulls.insert(
            9,
            pull(9, "prem", "closed", true, "sha-a", "2026-01-02T03:04:00Z"),
        );
        merged_transport.comments.insert(9, Vec::new());
        merged_transport.reviews.insert(9, Vec::new());
        merged_transport.check_runs.insert(
            "sha-a".to_string(),
            vec![check_run("build", "completed", "success")],
        );

        let source = source(merged_transport);
        let result = source.poll(&PollCtx { cursor: None }).await;
        let pull_trigger = result.triggers.iter().find(|t| t.kind == "pull").unwrap();
        assert_eq!(pull_trigger.meta["state"], "merged");
        assert_eq!(pull_trigger.meta["merged"], true);
        assert_eq!(pull_trigger.meta["close_outcome"], "merged");
        assert_eq!(pull_trigger.meta["head_sha"], "sha-a");
        assert_eq!(pull_trigger.meta["head_branch"], "agent/fix-foo");
        assert_eq!(pull_trigger.meta["pull_ref"]["is_agent_authored"], false);
        assert_eq!(
            pull_trigger.addressed,
            Addressing::None,
            "no mention in body"
        );
        assert_eq!(
            result.triggers.iter().filter(|t| t.kind == "ci").count(),
            0,
            "first CI observation establishes the baseline silently"
        );

        // Closed without merging → close_outcome "closed".
        let mut closed_transport = FakeTransport::default();
        closed_transport.notifications =
            Ok(vec![notification(9, "PullRequest", "2026-01-02T03:04:05Z")]);
        closed_transport.pulls.insert(
            9,
            pull(9, "prem", "closed", false, "sha-a", "2026-01-02T03:04:00Z"),
        );
        closed_transport.comments.insert(9, Vec::new());
        closed_transport.reviews.insert(9, Vec::new());
        closed_transport.check_runs.insert(
            "sha-a".to_string(),
            vec![check_run("build", "completed", "success")],
        );
        let source2 = self::source(closed_transport);
        let result = source2.poll(&PollCtx { cursor: None }).await;
        let pull_trigger = result.triggers.iter().find(|t| t.kind == "pull").unwrap();
        assert_eq!(pull_trigger.meta["state"], "closed");
        assert_eq!(pull_trigger.meta["close_outcome"], "closed");

        // The agent's own PR is attested as agent-authored in the PullRef.
        let mut agent_transport = FakeTransport::default();
        agent_transport.notifications =
            Ok(vec![notification(9, "PullRequest", "2026-01-02T03:04:05Z")]);
        agent_transport.pulls.insert(
            9,
            pull(9, AGENT, "open", false, "sha-a", "2026-01-02T03:04:00Z"),
        );
        agent_transport.comments.insert(9, Vec::new());
        agent_transport.reviews.insert(9, Vec::new());
        agent_transport.check_runs.insert(
            "sha-a".to_string(),
            vec![check_run("build", "completed", "success")],
        );
        let source3 = self::source(agent_transport);
        let result = source3.poll(&PollCtx { cursor: None }).await;
        let pull_trigger = result.triggers.iter().find(|t| t.kind == "pull").unwrap();
        assert_eq!(pull_trigger.meta["pull_ref"]["is_agent_authored"], true);
        assert_eq!(pull_trigger.meta["close_outcome"], Value::Null, "open PR");
    }

    /// CI emits exactly one trigger when the failing set changes after
    /// baseline — not on the first observation, and one per change. Each
    /// round gets its own transport (the canned world is stateless); the
    /// cursor carries the baseline across rounds.
    #[tokio::test]
    async fn ci_changed_emits_exactly_one_trigger() {
        // A transport for one round over PR 9 with the given check outcomes.
        let round_transport = |checks: Vec<Value>| {
            let mut transport = FakeTransport::default();
            transport.notifications =
                Ok(vec![notification(9, "PullRequest", "2026-01-02T03:04:05Z")]);
            transport.pulls.insert(
                9,
                pull(9, "prem", "open", false, "sha-a", "2026-01-02T03:04:00Z"),
            );
            transport.comments.insert(9, Vec::new());
            transport.reviews.insert(9, Vec::new());
            transport.check_runs.insert("sha-a".to_string(), checks);
            source(transport)
        };
        let failing_build = || vec![check_run("build", "completed", "failure")];

        // Round 1: initial baseline — no CI trigger.
        let first = round_transport(failing_build())
            .poll(&PollCtx { cursor: None })
            .await;
        assert!(!kinds(&first).contains(&"ci"), "Initial emits nothing");

        // Round 2: unchanged failing set — still nothing.
        let second = round_transport(failing_build())
            .poll(&PollCtx {
                cursor: first.next_cursor.clone(),
            })
            .await;
        assert!(!kinds(&second).contains(&"ci"), "Unchanged emits nothing");

        // Round 3: the failing set grew — exactly one CI trigger.
        let third = round_transport(vec![
            check_run("build", "completed", "failure"),
            check_run("lint", "completed", "failure"),
        ])
        .poll(&PollCtx {
            cursor: second.next_cursor.clone(),
        })
        .await;
        let ci_triggers: Vec<&Trigger> = third.triggers.iter().filter(|t| t.kind == "ci").collect();
        assert_eq!(ci_triggers.len(), 1, "exactly one trigger per change");
        let ci = ci_triggers[0];
        assert_eq!(ci.meta["row"], "ci");
        assert_eq!(ci.meta["number"], 9);
        assert_eq!(ci.meta["head_sha"], "sha-a");
        assert_eq!(ci.meta["revision"], 2);
        assert_eq!(ci.meta["newly_failing"], json!(["lint"]));
        assert_eq!(ci.meta["recovered"], json!([]));
        assert_eq!(ci.meta["recovery"], false);
        assert!(ci.actor_is_bot);
        assert_eq!(ci.addressed, Addressing::None);
        assert_eq!(ci.at, epoch_ms("2026-01-02T05:00:00Z"));
    }

    /// CI unchanged across rounds emits no trigger (no flake-spam), while
    /// the comment/pull traffic of the same rounds still flows.
    #[tokio::test]
    async fn ci_unchanged_emits_none() {
        let mut transport = FakeTransport::default();
        transport.notifications = Ok(vec![notification(9, "PullRequest", "2026-01-02T03:04:05Z")]);
        transport.pulls.insert(
            9,
            pull(9, "prem", "open", false, "sha-a", "2026-01-02T03:04:00Z"),
        );
        transport.comments.insert(9, Vec::new());
        transport.reviews.insert(9, Vec::new());
        transport.check_runs.insert(
            "sha-a".to_string(),
            vec![check_run("build", "completed", "failure")],
        );
        let source = source(transport);

        let first = source.poll(&PollCtx { cursor: None }).await;
        let mut cursor = first.next_cursor.clone();
        for round in 1..=3 {
            let result = source
                .poll(&PollCtx {
                    cursor: cursor.clone(),
                })
                .await;
            assert!(
                !kinds(&result).contains(&"ci"),
                "round {round}: an unchanged fingerprint must never fire"
            );
            cursor = result.next_cursor;
        }
        assert!(cursor.is_some());
    }

    /// A full CI recovery (previous failing set non-empty, everything now
    /// passes) is flagged as a recovery in the trigger meta.
    #[tokio::test]
    async fn ci_recovery_is_flagged_once_when_all_pass() {
        let round_transport = |checks: Vec<Value>| {
            let mut transport = FakeTransport::default();
            transport.notifications =
                Ok(vec![notification(9, "PullRequest", "2026-01-02T03:04:05Z")]);
            transport.pulls.insert(
                9,
                pull(9, "prem", "open", false, "sha-a", "2026-01-02T03:04:00Z"),
            );
            transport.comments.insert(9, Vec::new());
            transport.reviews.insert(9, Vec::new());
            transport.check_runs.insert("sha-a".to_string(), checks);
            source(transport)
        };

        let first = round_transport(vec![check_run("build", "completed", "failure")])
            .poll(&PollCtx { cursor: None })
            .await;
        let second = round_transport(vec![check_run("build", "completed", "success")])
            .poll(&PollCtx {
                cursor: first.next_cursor.clone(),
            })
            .await;
        let ci = trigger_of_kind(&second, "ci").expect("recovery is a fingerprint change");
        assert_eq!(ci.meta["recovery"], true);
        assert_eq!(ci.meta["newly_failing"], json!([]));
        assert_eq!(ci.meta["recovered"], json!(["build"]));
    }

    /// Unwrap the single trigger of `kind` from a result.
    fn trigger_of_kind<'a>(result: &'a PollResult, kind: &str) -> Option<&'a Trigger> {
        result.triggers.iter().find(|t| t.kind == kind)
    }

    /// Duplicate notifications within one round collapse onto one trigger
    /// (the local seen-set), and the round's id matches the standalone id.
    #[tokio::test]
    async fn duplicate_notifications_dedupe_within_round() {
        let notification = notification(7, "Issue", "2026-01-02T03:04:05Z");
        let mut transport = FakeTransport::default();
        transport.notifications = Ok(vec![notification.clone(), notification]);
        transport
            .issues
            .insert(7, issue(7, "prem", "body", "2026-01-02T03:00:00Z"));
        transport.comments.insert(7, Vec::new());
        let source = source(transport);

        let result = source.poll(&PollCtx { cursor: None }).await;
        assert_eq!(kinds(&result), vec!["issue"]);
        assert_eq!(
            result.triggers[0].id,
            ids::key(&["github", "issue:7@2026-01-02T03:00:00Z"])
        );
    }

    // ------------------------------------------------------------------
    // Error semantics.
    // ------------------------------------------------------------------

    /// A failed notifications step records the error, leaves the cursor
    /// unadvanced, and the round is retried by the caller.
    #[tokio::test]
    async fn poll_error_keeps_cursor_and_collects_first_error() {
        let mut transport = FakeTransport::default();
        transport.notifications = Err("rate limited".to_string());
        let source = source(transport);

        let result = source.poll(&PollCtx { cursor: None }).await;
        assert_eq!(
            result.poll_error.as_deref(),
            Some("notifications: rate limited")
        );
        assert!(result.triggers.is_empty());
        assert_eq!(result.next_cursor, None, "cursor advances only on success");
    }

    /// A failed *step* does not abort the round: the pull trigger is still
    /// collected while the comments error is recorded — but the cursor does
    /// not advance (the SPI contract retries the previous one).
    #[tokio::test]
    async fn failed_step_runs_the_other_steps_and_records_the_first_error() {
        let mut transport = FakeTransport::default();
        transport.notifications = Ok(vec![notification(9, "PullRequest", "2026-01-02T03:04:05Z")]);
        transport.pulls.insert(
            9,
            pull(9, "prem", "open", false, "sha-a", "2026-01-02T03:04:00Z"),
        );
        // comments/reviews lookups miss on purpose → both steps error.
        let source = source(transport);

        let result = source.poll(&PollCtx { cursor: None }).await;
        let error = result
            .poll_error
            .clone()
            .expect("the failed step is recorded");
        assert!(
            error.contains("pull_reviews 9"),
            "the first failing step is recorded: {error}"
        );
        assert!(
            kinds(&result).contains(&"pull"),
            "the other steps still ran"
        );
        assert_eq!(result.next_cursor, None);
    }

    // ------------------------------------------------------------------
    // Cursor contract.
    // ------------------------------------------------------------------

    /// The cursor round-trips: `since` is the notifications watermark and
    /// the per-PR CI baseline (with revision and failing set) survives
    /// between rounds; a corrupted cursor degrades to the fresh state.
    #[tokio::test]
    async fn cursor_round_trips_through_json() {
        let round_transport = |checks: Vec<Value>| {
            let mut transport = FakeTransport::default();
            transport.notifications =
                Ok(vec![notification(9, "PullRequest", "2026-01-02T03:04:05Z")]);
            transport.pulls.insert(
                9,
                pull(9, "prem", "open", false, "sha-a", "2026-01-02T03:04:00Z"),
            );
            transport.comments.insert(9, Vec::new());
            transport.reviews.insert(9, Vec::new());
            transport.check_runs.insert("sha-a".to_string(), checks);
            source(transport)
        };

        let first = round_transport(vec![check_run("build", "completed", "failure")])
            .poll(&PollCtx { cursor: None })
            .await;
        let raw = first.next_cursor.as_deref().expect("clean round advances");
        let value: Value = serde_json::from_str(raw).unwrap();
        assert_eq!(value["since"], "2026-01-02T03:04:05Z");
        let baseline: CiBaseline = serde_json::from_value(value["ci"]["9"].clone()).unwrap();
        assert_eq!(baseline.revision(), 1, "first observation");
        assert_eq!(baseline.failing(), &BTreeSet::from(["build".to_string()]));

        // Round 2 with the round-tripped cursor keeps stepping (revision 2
        // on the next change proves the baseline was really restored).
        let second = round_transport(vec![
            check_run("build", "completed", "failure"),
            check_run("lint", "completed", "failure"),
        ])
        .poll(&PollCtx {
            cursor: first.next_cursor,
        })
        .await;
        let ci = trigger_of_kind(&second, "ci").expect("changed set fires");
        assert_eq!(ci.meta["revision"], 2);
        let value: Value = serde_json::from_str(second.next_cursor.as_deref().unwrap()).unwrap();
        let baseline: CiBaseline = serde_json::from_value(value["ci"]["9"].clone()).unwrap();
        assert_eq!(baseline.revision(), 2);
        assert_eq!(
            baseline.failing(),
            &BTreeSet::from(["build".to_string(), "lint".to_string()])
        );

        // Defensive parse: garbage degrades to the fresh first-poll state.
        let fresh = CursorState::parse(Some("not json at all"));
        assert!(fresh.since.is_none() && fresh.ci.is_empty());
        let fresh = CursorState::parse(Some("[1,2,3]"));
        assert!(fresh.since.is_none() && fresh.ci.is_empty());
        // A cursor whose ci entries are malformed keeps the valid parts.
        let partial = CursorState::parse(Some(
            r#"{"since":"2026-01-03T00:00:00Z","ci":{"9":{"fingerprint":42},"8":null}}"#,
        ));
        assert_eq!(partial.since.as_deref(), Some("2026-01-03T00:00:00Z"));
        assert!(partial.ci.is_empty(), "malformed baselines are dropped");
    }

    // ------------------------------------------------------------------
    // Addressing.
    // ------------------------------------------------------------------

    /// Boundary-safe `@login` detection: the exact login matches anywhere a
    /// mention can start, but a longer login, an email, or a login char
    /// suffix do not.
    #[test]
    fn address_detection_boundary_cases() {
        let mention = |body: &str| address_detection(body, "agent");
        // Exact login.
        assert_eq!(mention("@agent"), Addressing::Mention);
        assert_eq!(mention("@agent help me"), Addressing::Mention);
        // Case-insensitive.
        assert_eq!(mention("ping @Agent:"), Addressing::Mention);
        // Boundary after: a longer login is a different account.
        assert_eq!(mention("@agentbot"), Addressing::None);
        assert_eq!(mention("hey @agent-bot"), Addressing::None);
        assert_eq!(mention("@agent_bot"), Addressing::None);
        // Boundary before: email-ish.
        assert_eq!(mention("x@agent"), Addressing::None);
        assert_eq!(mention("first.last@agent"), Addressing::None);
        assert_eq!(mention("user-agent@agent.example.com"), Addressing::None);
        // Legal mention starts.
        assert_eq!(mention("(@agent)"), Addressing::Mention);
        assert_eq!(mention("@agent."), Addressing::Mention);
        assert_eq!(mention("cc @agent and @agentbot"), Addressing::Mention);
        // Empty inputs never match.
        assert_eq!(address_detection("", "agent"), Addressing::None);
        assert_eq!(address_detection("@agent", ""), Addressing::None);
        // The full login matches itself even when it is a prefix of another.
        assert_eq!(
            address_detection("@agentbot hi", AGENT),
            Addressing::Mention
        );
        assert_eq!(
            address_detection("@agentbot hi", "agentbot2"),
            Addressing::None
        );
    }

    // ------------------------------------------------------------------
    // SPI surface: scope, thread, policy, environment.
    // ------------------------------------------------------------------

    /// Scope rows are the four stream names, each observed exactly when its
    /// switch is on; the aggregate rule picks the first observed stream.
    #[test]
    fn scope_rows_follow_observe_switches() {
        // Defaults: everything observed, 60 s poll.
        let cfg = GitHubSourceCfg::default();
        assert_eq!(cfg.poll_seconds, 60);
        assert!(cfg.observe_issues && cfg.observe_pulls && cfg.observe_comments && cfg.observe_ci);

        let source = source(FakeTransport::default());
        assert_eq!(source.scope_for("issues").row, "issues");
        assert!(source.scope_for("issues").observes_all);
        assert!(source.scope_for("pulls").observes_all);
        assert!(source.scope_for("comments").observes_all);
        assert!(source.scope_for("ci").observes_all);

        // The trait scope over the wire config picks the first observed row.
        let scope = source.scope(&serde_json::json!({}));
        assert_eq!(scope.row, "issues");
        assert!(scope.observes_all);

        // Only CI observed: its row is the aggregate, everything else off.
        let scope = source.scope(&serde_json::json!({
            "observe_issues": false, "observe_pulls": false,
            "observe_comments": false, "observe_ci": true
        }));
        assert_eq!(scope.row, "ci");
        assert!(scope.observes_all);

        // Per-kind rows under a partial config.
        let mut partial = FakeTransport::default();
        partial.hint = Some(30);
        let source = GitHubSource::new(
            REPO,
            AGENT,
            Arc::new(partial),
            GitHubSourceCfg {
                observe_issues: false,
                observe_pulls: false,
                observe_comments: true,
                observe_ci: false,
                ..GitHubSourceCfg::default()
            },
        );
        assert!(!source.scope_for("issues").listened);
        assert!(source.scope_for("comments").listened);
        assert!(!source.scope_for("unknown").listened);
        // The transport hint feeds the poll interval, else the cfg default.
        assert_eq!(source.poll_interval_hint(), Some(30));
        let hinted_off = GitHubSource::new(
            REPO,
            AGENT,
            Arc::new(FakeTransport::default()),
            GitHubSourceCfg::default(),
        );
        assert_eq!(hinted_off.poll_interval_hint(), Some(60));
    }

    /// The thread of a trigger is recomputed canonically from its meta
    /// number: `github:<number>`, stable across restarts.
    #[test]
    fn thread_of_is_canonical_from_meta_number() {
        let source = source(FakeTransport::default());
        let mut trigger = Trigger {
            meta: serde_json::json!({ "number": 42 }),
            ..Trigger::default()
        };
        assert_eq!(
            source.thread_of(&trigger),
            ThreadKey("github:42".to_string())
        );
        // Without a meta number the embedded thread key is the fallback.
        trigger.meta = Value::Null;
        trigger.thread_key = ThreadKey("github:7".to_string());
        assert_eq!(
            source.thread_of(&trigger),
            ThreadKey("github:7".to_string())
        );
        // Neither: the empty default key.
        trigger.thread_key = ThreadKey::default();
        assert_eq!(source.thread_of(&trigger), ThreadKey::default());
    }

    /// The policy part carries the agent login as a bot identity and is
    /// replaceable via `with_policy`; the environment declares the renamed
    /// DSH-style variables.
    #[test]
    fn policy_part_and_environment_declare_the_source() {
        let source = source(FakeTransport::default());
        assert_eq!(source.id(), "github-acme-widgets");
        let part = source.policy_part().expect("the source declares a part");
        assert_eq!(part.bots, vec![AGENT.to_string()]);
        assert_eq!(part.cells, crate::gate::AdmissionCells::default());

        let env = source.environment();
        let keys: Vec<&str> = env.iter().map(|v| v.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["PHOENIX_GITHUB_REPOSITORY", "PHOENIX_GITHUB_ACCOUNT"]
        );
        let repo = env
            .iter()
            .find(|v| v.key == "PHOENIX_GITHUB_REPOSITORY")
            .unwrap();
        assert_eq!(repo.value, REPO);
        let account = env
            .iter()
            .find(|v| v.key == "PHOENIX_GITHUB_ACCOUNT")
            .unwrap();
        assert_eq!(account.value, "acme");
        assert!(!repo.description.is_empty() && !account.description.is_empty());

        let replaced = source.with_policy(SourcePolicyPart {
            allowed: vec![crate::sources::ActorRef {
                id: "prem".to_string(),
                display_name: Some("Prem".to_string()),
            }],
            bots: vec!["other-bot".to_string()],
            cells: crate::gate::AdmissionCells::default(),
        });
        let part = replaced.policy_part().unwrap();
        assert_eq!(part.bots, vec!["other-bot".to_string()]);
        assert_eq!(part.allowed.len(), 1);
    }

    /// The source is object-safe as the SPI requires: holdable as
    /// `Box<dyn WorkSource>` behind the registry.
    #[tokio::test]
    async fn works_through_dyn_work_source() {
        let mut transport = FakeTransport::default();
        transport.comments.insert(7, Vec::new());
        transport
            .issues
            .insert(7, issue(7, "prem", "body", "2026-01-02T00:00:00Z"));
        transport.notifications = Ok(vec![notification(7, "Issue", "2026-01-02T00:00:00Z")]);
        let boxed: Box<dyn WorkSource> = Box::new(source(transport));
        assert_eq!(boxed.id(), "github-acme-widgets");
        let result = boxed.poll(&PollCtx { cursor: None }).await;
        assert_eq!(kinds(&result), vec!["issue"]);
        assert!(boxed.policy_part().is_some());
        assert_eq!(boxed.environment().len(), 2);
    }

    // ------------------------------------------------------------------
    // Pure helpers.
    // ------------------------------------------------------------------

    /// Text is budgeted to the plan D4 ceiling on a char boundary.
    #[test]
    fn trigger_text_is_budgeted() {
        assert_eq!(budget_text("short"), "short");
        let long = "e".repeat(MAX_TRIGGER_TEXT + 10);
        assert_eq!(budget_text(&long).chars().count(), MAX_TRIGGER_TEXT);
        // Multibyte boundary: cut on chars, not bytes.
        let multibyte = "é".repeat(MAX_TRIGGER_TEXT + 3);
        let cut = budget_text(&multibyte);
        assert_eq!(cut.chars().count(), MAX_TRIGGER_TEXT);
        assert!(cut.ends_with('é'));
    }

    /// Check-run payloads map conservatively: only explicit failures enter
    /// the failing set; running, cancelled, and unknown states are pending.
    #[test]
    fn check_run_mapping_is_conservative() {
        let state = |status: &str, conclusion: &str| {
            check_from_json(&check_run("build", status, conclusion))
                .unwrap()
                .state
        };
        assert_eq!(state("completed", "failure"), CheckState::Failure);
        assert_eq!(state("completed", "success"), CheckState::Success);
        assert_eq!(state("completed", "neutral"), CheckState::Neutral);
        assert_eq!(state("completed", "skipped"), CheckState::Skipped);
        assert_eq!(state("completed", "stale"), CheckState::Stale);
        // Never fires: in-flight, cancelled, timed out, unknown.
        assert_eq!(state("in_progress", ""), CheckState::Pending);
        assert_eq!(state("queued", ""), CheckState::Pending);
        assert_eq!(state("completed", "cancelled"), CheckState::Pending);
        assert_eq!(state("completed", "timed_out"), CheckState::Pending);
        assert_eq!(state("completed", "mysterious"), CheckState::Pending);
        // A run without a name is not a check.
        assert!(
            check_from_json(&json!({ "status": "completed", "conclusion": "failure" })).is_none()
        );
    }

    /// Subject URLs yield their trailing numeric segment.
    #[test]
    fn subject_urls_yield_numbers() {
        assert_eq!(
            number_from_url("https://api.github.com/repos/o/r/issues/42"),
            Some(42)
        );
        assert_eq!(
            number_from_url("https://api.github.com/repos/o/r/pulls/7"),
            Some(7)
        );
        assert_eq!(
            number_from_url("https://api.github.com/repos/o/r/pulls/"),
            None
        );
        assert_eq!(number_from_url("no-number-here"), None);
    }

    /// Merged beats closed in the state mapping (plan B7 reconciliation).
    #[test]
    fn pull_state_maps_merged_first() {
        assert_eq!(
            pull_state(&json!({ "state": "closed", "merged": true })),
            PullState::Merged
        );
        assert_eq!(
            pull_state(&json!({ "state": "closed", "merged": false })),
            PullState::Closed
        );
        assert_eq!(
            pull_state(&json!({ "state": "open", "merged": false })),
            PullState::Open
        );
        assert_eq!(pull_state(&json!({})), PullState::Open);
    }
}
