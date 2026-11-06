//! The GitLab [`WorkSource`] adapter — the poll-driven sibling of
//! [`crate::engine::github_source::GitHubSource`].
//!
//! This module is deliberately shaped like `github_source.rs`: an injectable
//! [`GitLabTransport`] seam carrying REST-shaped [`Value`] payloads, a
//! serde-defaulted [`GitLabSourceCfg`], deterministic trigger ids via
//! [`crate::ids::key`], a JSON cursor, soft poll errors, and a `FakeTransport`
//! test double. Nothing here performs HTTP or touches the coordinator — all
//! I/O goes through the seam and all output is plain [`Trigger`]s.
//!
//! Reused from the pure decision layers:
//!
//! * [`crate::integrations::pull`] — [`PullRef`], [`PullState`], and the B1
//!   [`close_outcome`] mapping. GitLab MR states (`merged`/`closed`/anything
//!   else) map onto `PullState`; **no claim decision is made here** — that
//!   needs the ticket record and belongs to the ticket layer (see `pull.rs`).
//! * [`crate::engine::github_source::address_detection`] — the one canonical,
//!   boundary-safe `@mention` detector. It is reused verbatim (documented
//!   reuse): email-ish prefixes and login-suffix boundaries are already
//!   handled there, so this adapter does not reimplement mention parsing.
//! * [`crate::ids::key`] — deterministic trigger ids (plan C3).
//! * [`crate::gate::Addressing`] — the one canonical addressing enum.
//!
//! # What one poll round does
//!
//! 1. **Project events** ([`GitLabTransport::project_events`]): each
//!    `MergeRequest`/`Issue`/`Note` event is resolved to one `(kind, iid)`
//!    target. Targets are expanded once per round (deduped) by fetching the
//!    object and its notes, producing `merge_request`, `issue`, and `note`
//!    triggers. A note event whose parent cannot be resolved still emits its
//!    note directly from the event payload, so a comment is never lost.
//! 2. **MR state facts**: each fetched MR maps onto [`PullRef`] and the
//!    trigger meta carries `state`, `close_outcome`, `source_branch`, `sha`,
//!    and `pull_ref`. Claim decisions are NOT made here.
//! 3. **Pipelines**: an event that carries a `pipeline` (or
//!    `object_attributes`) object with a `status` yields a `pipeline`
//!    trigger whose meta carries a deterministic fingerprint. Within a round
//!    at most one pipeline trigger per `iid` is emitted (the latest by
//!    timestamp), and the cursor's bounded `seen` list suppresses repeating
//!    an unchanged fingerprint across rounds — so a fingerprint change emits
//!    at most one trigger. **Gap**: unlike `github_source`'s
//!    [`crate::integrations::ci::CiBaseline`], there is no per-ref baseline
//!    here. GitLab project events do not expose a stable per-ref check-run
//!    set and this transport has no pipeline endpoint, and the cursor
//!    contract below has no baseline field; cross-round dedup is therefore a
//!    bounded *id* memory, not a diffed baseline. This gap is documented
//!    rather than papered over with a fabricated CI model.
//!
//! # Trust tiers
//!
//! Bot actors (`author.bot == true` or a username ending in `-bot`/`[bot]`)
//! get `actor_is_bot: true` and [`Trust::Machine`]; humans get `false` and
//! [`Trust::External`]. Pipeline triggers are machine-authored by
//! construction. Address detection is boundary-safe and case-insensitive.
//!
//! # Poll-error semantics
//!
//! Each step fails soft: a failed fetch records the first error and the
//! remaining steps still run. If any step failed the result carries
//! `poll_error` (first error) and `next_cursor: None`; per the SPI contract
//! the caller ignores those triggers and retries with the previous cursor.
//! That retry is safe by construction: trigger ids are deterministic, so the
//! same event re-derives the same id and deduplication is idempotent.
//!
//! # Cursor encoding contract
//!
//! `PollCtx::cursor` / `PollResult::next_cursor` is one opaque JSON string:
//!
//! ```json
//! { "since": "2026-01-02T03:04:05Z", "seen": ["<trigger-id>", "..."] }
//! ```
//!
//! * `since` — the events watermark (RFC 3339), advanced to the max
//!   `created_at` seen among events on a fully clean round and passed back to
//!   `project_events` / the notes endpoints.
//! * `seen` — a bounded (512) list of trigger ids emitted on recent clean
//!   rounds. It suppresses re-emitting an event that is returned again at the
//!   inclusive `since` boundary, or that overlaps between live events and a
//!   history/notes backfill. Because ids are deterministic, a bounded memory
//!   is enough for idempotent intake; the caller dedupes too.
//!
//! Parsing is defensive: a cursor that is not JSON, not an object, or whose
//! `seen` entries are not strings degrades to the fresh first-poll state —
//! never to a poll error. `seen` is advanced only on a clean round; on any
//! step error the cursor is not written back and the retry is idempotent.
//!
//! # Environment
//!
//! [`WorkSource::environment`] declares `PHOENIX_GITLAB_PROJECT` and
//! `PHOENIX_GITLAB_HOST`. Both values are source-declared, non-secret routing
//! facts (a project path and a default host); secrets never live here. The
//! transport is the real owner of auth and host configuration.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};

// Documented reuse: github_source owns the canonical boundary-safe mention
// detector; GitLab uses it verbatim instead of duplicating the logic.
use crate::engine::github_source::address_detection;
use crate::gate::{Addressing, AdmissionCells};
use crate::ids;
use crate::integrations::pull::{close_outcome, PullRef, PullState};
use crate::sources::{
    ActorRef, EnvVar, PollCtx, PollResult, ScopeRule, SourceCfg, SourcePolicyPart, ThreadKey,
    Trigger, Trust, WorkSource,
};

/// The trigger-text budget (plan D4: <= 4,000 chars per trigger).
const MAX_TRIGGER_TEXT: usize = 4_000;
/// Maximum trigger ids remembered across rounds in the cursor (bounded).
const SEEN_LIMIT: usize = 512;
/// Default GitLab host declared in [`crate::sources::EnvVar`] (non-secret).
const DEFAULT_GITLAB_HOST: &str = "https://gitlab.com";

/// The injectable I/O seam of the GitLab source, bound to one project.
///
/// The URL-encoded project id (e.g. `group%2Fproject`) is a `&str` owned by
/// the configuration ([`GitLabSourceCfg::project`]); the transport closes over
/// it and over auth/paging. Every method returns plain [`Value`]s shaped like
/// the GitLab REST payloads named below — extra fields are ignored. This is
/// what makes the poll round testable (the `FakeTransport` in this file's
/// tests) and the adapter hostable behind any client.
///
/// Payload shapes (only the fields this adapter reads are listed):
///
/// * `project_events` — array of `GET /projects/:id/events` items:
///   `{ "id", "created_at": RFC3339, "action_name", "target_type",
///   "target_id", "target_iid", "author": { "username", "name" },
///   "note": { "id", "body", "author": { "username", "bot" },
///   "created_at", "system", "noteable_type", "noteable_iid" },
///   "pipeline": { "id", "status", "sha", "ref" } }`.
/// * `merge_request` — one `GET .../merge_requests/:iid` object:
///   `{ "iid", "title", "description", "state": "opened"|"closed"|"merged"|
///   "locked", "author", "source_branch", "sha", "web_url", "updated_at" }`.
/// * `merge_request_notes` / `issue_notes` — arrays of note items:
///   `{ "id", "body", "author": { "username", "bot" }, "created_at",
///   "system": bool }`.
/// * `issue` — one `GET .../issues/:iid` object:
///   `{ "iid", "title", "description", "state", "author", "updated_at" }`.
#[async_trait::async_trait]
pub trait GitLabTransport: Send + Sync {
    /// Project events, optionally only those created at/after `since`.
    async fn project_events(&self, since: Option<&str>) -> Result<Vec<Value>, String>;

    /// One merge request by its project-local `iid`.
    async fn merge_request(&self, iid: u64) -> Result<Value, String>;

    /// The merge request's notes, optionally only those newer than `since`.
    async fn merge_request_notes(
        &self,
        iid: u64,
        since: Option<&str>,
    ) -> Result<Vec<Value>, String>;

    /// One issue by its project-local `iid`.
    async fn issue(&self, iid: u64) -> Result<Value, String>;

    /// The issue's notes, optionally only those newer than `since`.
    async fn issue_notes(&self, iid: u64, since: Option<&str>) -> Result<Vec<Value>, String>;

    /// The transport's suggested seconds between polls, or `None` to fall
    /// back to [`GitLabSourceCfg::poll_seconds`].
    fn poll_interval_hint(&self) -> Option<u64>;
}

/// The GitLab source's own config schema (validated per source, plan D1).
///
/// Every field carries a serde default so stored configs stay readable as the
/// schema grows (repo rule in `AGENTS.md`). The observation switches default
/// to `true`. `bot_usernames` feeds the default policy's bot list alongside
/// the agent username; `allowed_users` feeds the allowed list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct GitLabSourceCfg {
    /// URL-encoded project id / path (`group/project`).
    #[serde(default = "default_project")]
    pub project: String,
    /// The GitLab username the agent works as (drives mention addressing and
    /// the default bot list). The constructor argument wins when non-empty.
    #[serde(default)]
    pub agent_username: String,
    /// Seconds between poll rounds when the transport gives no hint.
    #[serde(default = "default_poll_seconds")]
    pub poll_seconds: u64,
    /// Observe issue objects (kind `issue`, scope row `issues`).
    #[serde(default = "default_on")]
    pub observe_issues: bool,
    /// Observe merge requests (kind `merge_request`, scope row
    /// `merge_requests`).
    #[serde(default = "default_on")]
    pub observe_merge_requests: bool,
    /// Observe issue/MR notes (kind `note`, scope row `notes`).
    #[serde(default = "default_on")]
    pub observe_notes: bool,
    /// Observe pipeline status carried on events (kind `pipeline`, scope row
    /// `pipelines`).
    #[serde(default = "default_on")]
    pub observe_pipelines: bool,
    /// Usernames allowed to address the agent (default policy allowed list).
    #[serde(default)]
    pub allowed_users: Vec<String>,
    /// Extra bot usernames seeded into the default policy's bot list.
    #[serde(default)]
    pub bot_usernames: Vec<String>,
}

fn default_project() -> String {
    "local/project".to_string()
}

fn default_poll_seconds() -> u64 {
    60
}

fn default_on() -> bool {
    true
}

impl Default for GitLabSourceCfg {
    fn default() -> Self {
        Self {
            project: default_project(),
            agent_username: String::new(),
            poll_seconds: default_poll_seconds(),
            observe_issues: true,
            observe_merge_requests: true,
            observe_notes: true,
            observe_pipelines: true,
            allowed_users: Vec::new(),
            bot_usernames: Vec::new(),
        }
    }
}

/// Which project-local object a trigger belongs to. GitLab issues and merge
/// requests share one `iid` space per project, so `(kind, iid)` is sufficient
/// and the thread key `gitlab:<iid>` is unambiguous.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ObjKind {
    Issue,
    MergeRequest,
}

impl ObjKind {
    fn row(self) -> &'static str {
        match self {
            ObjKind::Issue => "issues",
            ObjKind::MergeRequest => "merge_requests",
        }
    }

    fn noteable(self) -> &'static str {
        match self {
            ObjKind::Issue => "issue",
            ObjKind::MergeRequest => "merge_request",
        }
    }
}

/// The poll-driven GitLab [`WorkSource`] over one project.
///
/// See the module docs for the round semantics, the cursor contract, the
/// trust tiers, and the CI/pipeline gap.
pub struct GitLabSource {
    /// The observed project (URL-encoded id or `group/project` path).
    project: String,
    /// The GitLab username the agent works as.
    agent_username: String,
    /// The injected I/O seam.
    transport: Arc<dyn GitLabTransport>,
    /// This source's declared policy part.
    policy: SourcePolicyPart,
    /// The validated per-instance config.
    cfg: GitLabSourceCfg,
    /// The canonical instance id (`Trigger::source_id`).
    source_id: String,
}

impl GitLabSource {
    /// Build a source over `project` acting as `agent_username`.
    ///
    /// Empty constructor arguments fall back to the corresponding config
    /// fields, so a config-only wiring still names a project and an agent.
    /// The default policy seeds `bots` with the agent username plus
    /// [`GitLabSourceCfg::bot_usernames`] and `allowed` from
    /// [`GitLabSourceCfg::allowed_users`]; [`Self::with_policy`] replaces it.
    pub fn new(
        project: impl Into<String>,
        agent_username: impl Into<String>,
        transport: Arc<dyn GitLabTransport>,
        cfg: GitLabSourceCfg,
    ) -> Self {
        let project = project.into();
        let agent_username = agent_username.into();
        let project = if project.is_empty() {
            cfg.project.clone()
        } else {
            project
        };
        let agent_username = if agent_username.is_empty() {
            cfg.agent_username.clone()
        } else {
            agent_username
        };

        let mut bots: Vec<String> = Vec::new();
        if !agent_username.is_empty() {
            bots.push(agent_username.clone());
        }
        for username in &cfg.bot_usernames {
            if !bots.contains(username) {
                bots.push(username.clone());
            }
        }
        let allowed = cfg
            .allowed_users
            .iter()
            .map(|id| ActorRef {
                id: id.clone(),
                display_name: None,
            })
            .collect();
        let policy = SourcePolicyPart {
            allowed,
            bots,
            cells: AdmissionCells::default(),
        };
        let source_id = format!("gitlab-{}", project.replace('/', "-"));
        Self {
            project,
            agent_username,
            transport,
            policy,
            cfg,
            source_id,
        }
    }

    /// Replace the declared policy part (allowed list, bots, cells).
    pub fn with_policy(mut self, policy: SourcePolicyPart) -> Self {
        self.policy = policy;
        self
    }

    /// Seconds the scheduler should wait between rounds: the transport's
    /// hint when it has one, else [`GitLabSourceCfg::poll_seconds`].
    pub fn poll_interval_hint(&self) -> Option<u64> {
        Some(
            self.transport
                .poll_interval_hint()
                .unwrap_or(self.cfg.poll_seconds),
        )
    }

    /// The scope rule for one stream row (`"issues" | "merge_requests" |
    /// "notes" | "pipelines"`): `observes_all`/`listened` are the matching
    /// observe switch. Unknown rows are unlistened.
    pub fn scope_for(&self, row: &str) -> ScopeRule {
        scope_of(&self.cfg, row)
    }

    /// Whether `username` is the agent identity this source works as.
    fn is_agent(&self, username: &str) -> bool {
        !self.agent_username.is_empty() && username == self.agent_username
    }

    /// Turn a merge-request payload into a trigger, embedding the B1 state
    /// facts into the meta. No claim decision is made here (ticket layer).
    fn merge_request_trigger(&self, mr: &Value, iid: u64) -> Option<Trigger> {
        let iid = mr.get("iid").and_then(Value::as_u64).unwrap_or(iid);
        let (actor, is_bot) = actor_of(mr);
        let body = str_at(mr, &["description"]).unwrap_or_default();
        let title = str_at(mr, &["title"]).unwrap_or_default();
        let updated = str_at(mr, &["updated_at"]).unwrap_or_default();
        let raw_state = str_at(mr, &["state"]).unwrap_or_default();
        let state = mr_state(raw_state);
        let source_branch = str_at(mr, &["source_branch"]).unwrap_or_default();
        let sha = str_at(mr, &["sha"]).unwrap_or_default();
        let pull_ref = PullRef {
            number: iid,
            head_branch: source_branch.to_string(),
            head_repo: self.project.clone(),
            author: actor.to_string(),
            is_agent_authored: self.is_agent(actor),
            state,
        };
        let native_id = format!("merge_request:{iid}@{updated}");
        let meta = json!({
            "row": "merge_requests",
            "iid": iid,
            "title": title,
            "state": serde_json::to_value(state).unwrap_or(Value::Null),
            "mr_state": raw_state,
            "close_outcome": close_outcome(state).map(|o| o.as_str()),
            "merged": matches!(state, PullState::Merged),
            "source_branch": source_branch,
            "sha": sha,
            "web_url": str_at(mr, &["web_url"]),
            "pull_ref": serde_json::to_value(&pull_ref).unwrap_or(Value::Null),
        });
        Some(self.trigger(
            "merge_request",
            native_id,
            actor,
            is_bot,
            address_detection(body, &self.agent_username),
            body,
            updated,
            iid,
            meta,
        ))
    }

    /// Turn an issue payload into a trigger.
    fn issue_trigger(&self, issue: &Value, iid: u64) -> Option<Trigger> {
        let iid = issue.get("iid").and_then(Value::as_u64).unwrap_or(iid);
        let (actor, is_bot) = actor_of(issue);
        let body = str_at(issue, &["description"]).unwrap_or_default();
        let updated = str_at(issue, &["updated_at"]).unwrap_or_default();
        let native_id = format!("issue:{iid}@{updated}");
        let meta = json!({
            "row": "issues",
            "iid": iid,
            "title": str_at(issue, &["title"]),
            "state": str_at(issue, &["state"]),
        });
        Some(self.trigger(
            "issue",
            native_id,
            actor,
            is_bot,
            address_detection(body, &self.agent_username),
            body,
            updated,
            iid,
            meta,
        ))
    }

    /// Turn a note payload into a trigger. Notes flagged `system: true` are
    /// GitLab-generated bookkeeping, not work, and are skipped.
    fn note_trigger(&self, note: &Value, iid: u64, on: &str) -> Option<Trigger> {
        if note.get("system").and_then(Value::as_bool).unwrap_or(false) {
            return None;
        }
        let id = note.get("id").and_then(Value::as_u64)?;
        let (actor, is_bot) = actor_of(note);
        let body = str_at(note, &["body"]).unwrap_or_default();
        let created = str_at(note, &["created_at"])
            .or_else(|| str_at(note, &["updated_at"]))
            .unwrap_or_default();
        let native_id = format!("note:{id}@{created}");
        let meta = json!({
            "row": "notes",
            "iid": iid,
            "noteable": on,
            "note_id": id,
        });
        Some(self.trigger(
            "note",
            native_id,
            actor,
            is_bot,
            address_detection(body, &self.agent_username),
            body,
            created,
            iid,
            meta,
        ))
    }

    /// Build a pipeline trigger from a deterministic fingerprint of the
    /// event's pipeline status/sha/ref. The fingerprint is embedded in the
    /// meta and in `native_id`, so an unchanged fingerprint is one id.
    fn pipeline_trigger(&self, pf: &PipelineFacts) -> Trigger {
        let native_id = format!("pipeline:{}:{}", pf.iid, pf.fingerprint);
        let text = format!("GitLab pipeline on !{} is {}.", pf.iid, pf.status);
        let meta = json!({
            "row": "pipelines",
            "iid": pf.iid,
            "status": pf.status,
            "sha": pf.sha,
            "ref": pf.ref_name,
            "fingerprint": pf.fingerprint,
        });
        self.trigger(
            "pipeline",
            native_id,
            "gitlab-ci[bot]",
            true,
            Addressing::None,
            &text,
            &pf.created,
            pf.iid,
            meta,
        )
    }

    /// The common trigger constructor: deterministic id, thread key, trust,
    /// text budget (plan D4), and the `row`/`iid`-tagged meta.
    #[allow(clippy::too_many_arguments)]
    fn trigger(
        &self,
        kind: &str,
        native_id: String,
        actor: &str,
        actor_is_bot: bool,
        addressed: Addressing,
        text: &str,
        created_at: &str,
        iid: u64,
        meta: Value,
    ) -> Trigger {
        Trigger {
            id: ids::key(&["gitlab", &native_id]),
            source_id: self.source_id.clone(),
            kind: kind.to_string(),
            actor: actor.to_string(),
            actor_is_bot,
            addressed,
            text: budget_text(text),
            at: epoch_ms(created_at),
            thread_key: thread_key(iid),
            native_id,
            trust: if actor_is_bot {
                Trust::Machine
            } else {
                Trust::External
            },
            meta,
        }
    }

    /// Expand one `(kind, iid)` target: fetch the object and its notes. The
    /// object fetch and the notes fetch are independent soft steps — if one
    /// fails, the other still runs.
    #[allow(clippy::too_many_arguments)]
    async fn observe_object(
        &self,
        kind: ObjKind,
        iid: u64,
        since: Option<&str>,
        triggers: &mut Vec<Trigger>,
        seen: &mut HashSet<String>,
        round_ids: &mut Vec<String>,
        error: &mut Option<String>,
    ) {
        let object = match kind {
            ObjKind::MergeRequest => self.transport.merge_request(iid).await,
            ObjKind::Issue => self.transport.issue(iid).await,
        };
        match object {
            Ok(object) => {
                let observe = match kind {
                    ObjKind::MergeRequest => self.cfg.observe_merge_requests,
                    ObjKind::Issue => self.cfg.observe_issues,
                };
                if observe {
                    let trigger = match kind {
                        ObjKind::MergeRequest => self.merge_request_trigger(&object, iid),
                        ObjKind::Issue => self.issue_trigger(&object, iid),
                    };
                    if let Some(trigger) = trigger {
                        push_new(triggers, seen, round_ids, trigger);
                    }
                }
            }
            Err(e) => {
                error.get_or_insert_with(|| format!("{} {iid}: {e}", kind.row()));
            }
        }

        if self.cfg.observe_notes {
            let notes = match kind {
                ObjKind::MergeRequest => self.transport.merge_request_notes(iid, since).await,
                ObjKind::Issue => self.transport.issue_notes(iid, since).await,
            };
            match notes {
                Ok(notes) => {
                    for note in &notes {
                        if let Some(trigger) = self.note_trigger(note, iid, kind.noteable()) {
                            push_new(triggers, seen, round_ids, trigger);
                        }
                    }
                }
                Err(e) => {
                    error.get_or_insert_with(|| format!("{}_notes {iid}: {e}", kind.row()));
                }
            }
        }
    }
}

/// The thread key of one GitLab `iid`: `gitlab:<iid>`. Issues and MRs share
/// one `iid` space per project, so the key is unambiguous and stable across
/// restarts.
fn thread_key(iid: u64) -> ThreadKey {
    ThreadKey(format!("gitlab:{iid}"))
}

/// Map a GitLab MR `state` onto [`PullState`] (B1/B7): `merged` beats
/// `closed`; `opened`, `locked`, and anything unknown are `Open`.
fn mr_state(raw: &str) -> PullState {
    match raw {
        "merged" => PullState::Merged,
        "closed" => PullState::Closed,
        _ => PullState::Open,
    }
}

/// Map a target-type string onto an [`ObjKind`].
fn kind_of(target: Option<&str>) -> Option<ObjKind> {
    match target {
        Some("MergeRequest") | Some("Merge request") | Some("merge_request") => {
            Some(ObjKind::MergeRequest)
        }
        Some("Issue") | Some("issue") => Some(ObjKind::Issue),
        _ => None,
    }
}

/// Resolve the `(kind, iid)` an event refers to. Explicit `target_type` +
/// `target_iid` wins; note events resolve from the note's `noteable_type` /
/// `noteable_iid` instead. Returns `None` when it cannot be determined.
fn object_of(event: &Value) -> Option<(ObjKind, u64)> {
    if let Some(kind) = kind_of(str_at(event, &["target_type"])) {
        if let Some(iid) = event
            .get("target_iid")
            .and_then(Value::as_u64)
            .or_else(|| event.get("target_id").and_then(Value::as_u64))
        {
            return Some((kind, iid));
        }
    }
    let note = event.get("note")?;
    let kind = kind_of(str_at(note, &["noteable_type"]))?;
    let iid = note
        .get("noteable_iid")
        .and_then(Value::as_u64)
        .or_else(|| event.get("target_iid").and_then(Value::as_u64))
        .or_else(|| event.get("target_id").and_then(Value::as_u64))?;
    Some((kind, iid))
}

/// The actor behind a payload object (`author: { username, bot }`). Bot
/// detection: `author.bot == true` OR a username ending in `-bot`/`[bot]`.
fn actor_of(obj: &Value) -> (&str, bool) {
    let username = str_at(obj, &["author", "username"])
        .or_else(|| obj.get("author_username").and_then(Value::as_str))
        .unwrap_or("unknown");
    let flag = obj
        .get("author")
        .and_then(|a| a.get("bot"))
        .and_then(Value::as_bool)
        .or_else(|| obj.get("bot").and_then(Value::as_bool))
        .unwrap_or(false);
    let is_bot = flag || username.ends_with("-bot") || username.ends_with("[bot]");
    (username, is_bot)
}

/// Pipeline facts extracted from an event, when it carries a pipeline status.
struct PipelineFacts {
    iid: u64,
    status: String,
    sha: String,
    ref_name: String,
    fingerprint: String,
    created: String,
}

fn pipeline_of(event: &Value) -> Option<PipelineFacts> {
    let p = event
        .get("pipeline")
        .or_else(|| event.get("object_attributes"))?;
    if !p.is_object() {
        return None;
    }
    let status = str_at(p, &["status"])?;
    if status.is_empty() {
        return None;
    }
    let iid = event
        .get("target_iid")
        .and_then(Value::as_u64)
        .or_else(|| p.get("id").and_then(Value::as_u64))
        .unwrap_or(0);
    let sha = str_at(p, &["sha"]).unwrap_or_default().to_string();
    let ref_name = str_at(p, &["ref"]).unwrap_or_default().to_string();
    let fingerprint = ids::key(&["pipeline", &iid.to_string(), status, &sha, &ref_name]);
    Some(PipelineFacts {
        iid,
        status: status.to_string(),
        sha,
        ref_name,
        fingerprint,
        created: str_at(event, &["created_at"])
            .unwrap_or_default()
            .to_string(),
    })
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

/// Read a nested string field (`["author"]["username"]` style) from a
/// payload. Defensive: a missing key or a non-string value yields `None`.
fn str_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str()
}

/// Push a trigger unless this round (or a prior round via the cursor's
/// `seen` list) already emitted its deterministic id. New ids are recorded
/// so a clean round can extend the bounded cursor memory.
fn push_new(
    triggers: &mut Vec<Trigger>,
    seen: &mut HashSet<String>,
    round_ids: &mut Vec<String>,
    trigger: Trigger,
) {
    if seen.insert(trigger.id.clone()) {
        round_ids.push(trigger.id.clone());
        triggers.push(trigger);
    }
}

/// The scope rule of one stream row under a config.
fn scope_of(cfg: &GitLabSourceCfg, row: &str) -> ScopeRule {
    let observed = match row {
        "issues" => cfg.observe_issues,
        "merge_requests" => cfg.observe_merge_requests,
        "notes" => cfg.observe_notes,
        "pipelines" => cfg.observe_pipelines,
        _ => false,
    };
    ScopeRule {
        row: row.to_string(),
        observes_all: observed,
        listened: observed,
    }
}

/// The aggregate scope of a whole instance: the rule of the first observed
/// stream in the fixed `issues -> merge_requests -> notes -> pipelines`
/// order. A source that observes nothing is configured but unlistened.
fn aggregate_scope(cfg: &GitLabSourceCfg) -> ScopeRule {
    for row in ["issues", "merge_requests", "notes", "pipelines"] {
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

/// The cursor's round state: the events watermark plus the bounded list of
/// trigger ids emitted on recent clean rounds (see the module docs).
#[derive(Debug, Clone, Default)]
struct CursorState {
    since: Option<String>,
    seen: Vec<String>,
}

impl CursorState {
    /// Parse the stored cursor defensively: anything that is not an object
    /// with a string `since` and an array-of-strings `seen` degrades to the
    /// fresh first-poll state, never to a poll error.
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
        let mut seen: Vec<String> = value
            .get("seen")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if seen.len() > SEEN_LIMIT {
            seen.drain(..seen.len() - SEEN_LIMIT);
        }
        Self { since, seen }
    }

    /// Encode into the documented cursor JSON (a `Value`-shaped document
    /// cannot fail to serialize; `{}` is the defensive fallback).
    fn encode(&self) -> String {
        serde_json::to_string(&json!({ "since": self.since, "seen": self.seen }))
            .unwrap_or_else(|_| "{}".to_string())
    }
}

#[async_trait::async_trait]
impl WorkSource for GitLabSource {
    fn id(&self) -> &str {
        &self.source_id
    }

    fn scope(&self, cfg: &SourceCfg) -> ScopeRule {
        // The registry owns the validated config; a config that does not
        // parse falls back to the defaults (never a panic, plan D1).
        let parsed: GitLabSourceCfg = serde_json::from_value(cfg.clone()).unwrap_or_default();
        aggregate_scope(&parsed)
    }

    async fn poll(&self, cx: &PollCtx) -> PollResult {
        let mut state = CursorState::parse(cx.cursor.as_deref());
        let since = state.since.clone();

        let mut triggers: Vec<Trigger> = Vec::new();
        // Seeded from prior clean rounds + grown with this round's ids: the
        // within-round HashSet and the cross-round dedup are one structure.
        let mut seen: HashSet<String> = state.seen.iter().cloned().collect();
        let mut round_ids: Vec<String> = Vec::new();
        let mut error: Option<String> = None;
        let mut max_created: Option<String> = None;

        let mut expanded: HashSet<(ObjKind, u64)> = HashSet::new();
        let mut expansions: Vec<(ObjKind, u64)> = Vec::new();
        // At most one pipeline trigger per iid per round (latest by time).
        let mut pipelines: BTreeMap<u64, (i64, Trigger)> = BTreeMap::new();

        match self.transport.project_events(since.as_deref()).await {
            Ok(events) => {
                for event in &events {
                    if let Some(created) = str_at(event, &["created_at"]) {
                        max_created = Some(match max_created {
                            Some(current) if current.as_str() >= created => current,
                            _ => created.to_string(),
                        });
                    }

                    let parent = object_of(event);
                    if let Some((kind, iid)) = parent {
                        if expanded.insert((kind, iid)) {
                            expansions.push((kind, iid));
                        }
                    }

                    // A note event whose parent cannot be resolved still
                    // emits its note directly, so a comment is never lost.
                    // The canonical path is the notes endpoint (expansion).
                    if self.cfg.observe_notes && parent.is_none() {
                        if let Some(note) = event.get("note") {
                            let iid = event
                                .get("target_iid")
                                .and_then(Value::as_u64)
                                .or_else(|| event.get("target_id").and_then(Value::as_u64))
                                .or_else(|| note.get("noteable_iid").and_then(Value::as_u64))
                                .unwrap_or(0);
                            if let Some(trigger) = self.note_trigger(note, iid, "unknown") {
                                push_new(&mut triggers, &mut seen, &mut round_ids, trigger);
                            }
                        }
                    }

                    if self.cfg.observe_pipelines {
                        if let Some(pf) = pipeline_of(event) {
                            let trigger = self.pipeline_trigger(&pf);
                            let at = trigger.at;
                            match pipelines.get(&pf.iid) {
                                Some((prev_at, _)) if *prev_at >= at => {}
                                _ => {
                                    pipelines.insert(pf.iid, (at, trigger));
                                }
                            }
                        }
                    }
                }
            }
            Err(e) => {
                error.get_or_insert_with(|| format!("project_events: {e}"));
            }
        }

        for (_, (_, trigger)) in pipelines {
            push_new(&mut triggers, &mut seen, &mut round_ids, trigger);
        }

        for (kind, iid) in expansions {
            self.observe_object(
                kind,
                iid,
                since.as_deref(),
                &mut triggers,
                &mut seen,
                &mut round_ids,
                &mut error,
            )
            .await;
        }

        // Cursor advance only on a fully clean round. On any step error the
        // caller retries the previous cursor; deterministic ids make that
        // retry idempotent (see the SPI contract / module docs).
        if let Some(e) = error {
            return PollResult {
                triggers,
                next_cursor: None,
                poll_error: Some(e),
            };
        }
        if let Some(created) = max_created {
            state.since = Some(created);
        }
        state.seen.extend(round_ids);
        if state.seen.len() > SEEN_LIMIT {
            let drain = state.seen.len() - SEEN_LIMIT;
            state.seen.drain(..drain);
        }
        PollResult {
            triggers,
            next_cursor: Some(state.encode()),
            poll_error: None,
        }
    }

    fn thread_of(&self, t: &Trigger) -> ThreadKey {
        // Prefer the canonical recomputation from the payload's iid; the
        // embedded key is the fallback for triggers of other shapes.
        if let Some(iid) = t.meta.get("iid").and_then(Value::as_u64) {
            return thread_key(iid);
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
        // Both values are non-secret routing facts; the transport owns auth
        // and the real host. Secrets never live in config or this structure.
        vec![
            EnvVar {
                key: "PHOENIX_GITLAB_PROJECT".to_string(),
                value: self.project.clone(),
                description: "GitLab project (URL-encoded id / group/project) this source polls."
                    .to_string(),
            },
            EnvVar {
                key: "PHOENIX_GITLAB_HOST".to_string(),
                value: DEFAULT_GITLAB_HOST.to_string(),
                description:
                    "Default GitLab host for this source (non-secret; the transport owns auth)."
                        .to_string(),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "acme/widgets";
    const AGENT: &str = "agentbot";
    const TS: &str = "2026-01-02T03:04:05Z";
    const OBJ_TS: &str = "2026-01-02T03:00:00Z";

    // ------------------------------------------------------------------
    // FakeTransport: map-backed canned GitLab payloads plus error knobs.
    // ------------------------------------------------------------------

    /// Object-map misses are errors (an error knob); notes-map misses are
    /// empty `Ok(vec![])` so happy-path tests need no notes boilerplate.
    /// Explicit `fail_*` knobs force a step error on demand.
    struct FakeTransport {
        events: Result<Vec<Value>, String>,
        merge_requests: BTreeMap<u64, Value>,
        mr_notes: BTreeMap<u64, Vec<Value>>,
        issues: BTreeMap<u64, Value>,
        issue_notes: BTreeMap<u64, Vec<Value>>,
        fail_mr: Option<String>,
        fail_mr_notes: Option<String>,
        fail_issue: Option<String>,
        fail_issue_notes: Option<String>,
        hint: Option<u64>,
    }

    impl Default for FakeTransport {
        fn default() -> Self {
            Self {
                events: Ok(Vec::new()),
                merge_requests: BTreeMap::new(),
                mr_notes: BTreeMap::new(),
                issues: BTreeMap::new(),
                issue_notes: BTreeMap::new(),
                fail_mr: None,
                fail_mr_notes: None,
                fail_issue: None,
                fail_issue_notes: None,
                hint: None,
            }
        }
    }

    #[async_trait::async_trait]
    impl GitLabTransport for FakeTransport {
        async fn project_events(&self, _since: Option<&str>) -> Result<Vec<Value>, String> {
            self.events.clone()
        }

        async fn merge_request(&self, iid: u64) -> Result<Value, String> {
            if let Some(e) = &self.fail_mr {
                return Err(e.clone());
            }
            self.merge_requests
                .get(&iid)
                .cloned()
                .ok_or_else(|| format!("no canned merge_request {iid}"))
        }

        async fn merge_request_notes(
            &self,
            iid: u64,
            _since: Option<&str>,
        ) -> Result<Vec<Value>, String> {
            if let Some(e) = &self.fail_mr_notes {
                return Err(e.clone());
            }
            Ok(self.mr_notes.get(&iid).cloned().unwrap_or_default())
        }

        async fn issue(&self, iid: u64) -> Result<Value, String> {
            if let Some(e) = &self.fail_issue {
                return Err(e.clone());
            }
            self.issues
                .get(&iid)
                .cloned()
                .ok_or_else(|| format!("no canned issue {iid}"))
        }

        async fn issue_notes(&self, iid: u64, _since: Option<&str>) -> Result<Vec<Value>, String> {
            if let Some(e) = &self.fail_issue_notes {
                return Err(e.clone());
            }
            Ok(self.issue_notes.get(&iid).cloned().unwrap_or_default())
        }

        fn poll_interval_hint(&self) -> Option<u64> {
            self.hint
        }
    }

    // ------------------------------------------------------------------
    // Payload builders (GitLab REST shapes).
    // ------------------------------------------------------------------

    fn author(username: &str, bot: bool) -> Value {
        json!({ "username": username, "name": username, "bot": bot })
    }

    fn mr_event(iid: u64, action: &str, created: &str) -> Value {
        json!({
            "id": iid * 10,
            "created_at": created,
            "action_name": action,
            "target_type": "MergeRequest",
            "target_id": iid * 100,
            "target_iid": iid,
            "author": author("prem", false),
        })
    }

    fn issue_event(iid: u64, action: &str, created: &str) -> Value {
        json!({
            "id": iid * 10,
            "created_at": created,
            "action_name": action,
            "target_type": "Issue",
            "target_iid": iid,
            "author": author("prem", false),
        })
    }

    fn note_event_bare(iid: u64, note: Value, created: &str) -> Value {
        json!({
            "id": 700,
            "created_at": created,
            "action_name": "commented",
            "target_type": "Note",
            "target_iid": iid,
            "author": author("prem", false),
            "note": note,
        })
    }

    /// A note without `noteable_type`/`noteable_iid` (parent unresolvable).
    fn bare_note(id: u64, body: &str, created: &str) -> Value {
        json!({
            "id": id,
            "body": body,
            "author": author("prem", false),
            "created_at": created,
            "system": false,
        })
    }

    fn note(id: u64, body: &str, username: &str, bot: bool, created: &str, system: bool) -> Value {
        json!({
            "id": id,
            "body": body,
            "author": author(username, bot),
            "created_at": created,
            "system": system,
            "noteable_type": "MergeRequest",
            "noteable_iid": 9,
        })
    }

    fn mr(iid: u64, state: &str, author_username: &str, updated: &str) -> Value {
        json!({
            "iid": iid,
            "title": format!("MR !{iid}"),
            "description": "please review",
            "state": state,
            "author": author(author_username, false),
            "source_branch": "agent/fix-foo",
            "sha": "sha-a",
            "web_url": format!("https://gitlab.example/-/merge_requests/{iid}"),
            "updated_at": updated,
        })
    }

    fn issue(iid: u64, updated: &str) -> Value {
        json!({
            "iid": iid,
            "title": format!("Issue #{iid}"),
            "description": "something is broken",
            "state": "opened",
            "author": author("prem", false),
            "updated_at": updated,
        })
    }

    fn pipeline_event(iid: u64, status: &str, created: &str) -> Value {
        json!({
            "id": 1,
            "created_at": created,
            "action_name": "updated",
            "target_type": "Pipeline",
            "target_iid": iid,
            "pipeline": { "id": 77, "status": status, "sha": "sha-a", "ref": "main" },
        })
    }

    fn source(transport: FakeTransport) -> GitLabSource {
        GitLabSource::new(PROJECT, AGENT, Arc::new(transport), GitLabSourceCfg::default())
    }

    fn kinds(result: &PollResult) -> Vec<&str> {
        result.triggers.iter().map(|t| t.kind.as_str()).collect()
    }

    fn of_kind<'a>(result: &'a PollResult, kind: &str) -> Option<&'a Trigger> {
        result.triggers.iter().find(|t| t.kind == kind)
    }

    // ------------------------------------------------------------------
    // Round behavior.
    // ------------------------------------------------------------------

    /// An MR event produces a deterministic, threaded `merge_request`
    /// trigger with the documented id algebra and meta facts.
    #[tokio::test]
    async fn mr_trigger_is_deterministic_and_threaded() {
        let mut t = FakeTransport::default();
        t.events = Ok(vec![mr_event(9, "opened", TS)]);
        t.merge_requests.insert(9, mr(9, "opened", "prem", OBJ_TS));
        let s = source(t);

        let r = s.poll(&PollCtx { cursor: None }).await;
        assert!(r.poll_error.is_none());
        let mt = of_kind(&r, "merge_request").expect("merge_request trigger");
        assert_eq!(
            mt.id,
            ids::key(&["gitlab", &format!("merge_request:9@{OBJ_TS}")])
        );
        assert_eq!(mt.thread_key.as_str(), "gitlab:9");
        assert_eq!(mt.meta["row"], "merge_requests");
        assert_eq!(mt.meta["iid"], 9);
        assert_eq!(mt.meta["source_branch"], "agent/fix-foo");
        assert_eq!(mt.meta["sha"], "sha-a");
        assert_eq!(mt.meta["pull_ref"]["head_branch"], "agent/fix-foo");
        assert_eq!(mt.meta["pull_ref"]["is_agent_authored"], false);
        assert_eq!(mt.addressed, Addressing::None);
        assert_eq!(mt.trust, Trust::External);
    }

    /// The same event seen as a live event, a duplicate live event, a history
    /// (notes-endpoint) backfill, and a re-poll is one deterministic id:
    /// within-round dedup via the HashSet, cross-round via the cursor `seen`.
    #[tokio::test]
    async fn dedupe_across_live_history_and_poll() {
        let shared = bare_note(500, "hi @agentbot", TS);
        let mut t = FakeTransport::default();
        t.events = Ok(vec![
            note_event_bare(9, shared.clone(), TS), // live
            note_event_bare(9, shared.clone(), TS), // duplicate live
            mr_event(9, "opened", TS),              // history expansion
        ]);
        t.merge_requests.insert(9, mr(9, "opened", "prem", OBJ_TS));
        t.mr_notes.insert(9, vec![shared]); // same note via notes endpoint
        let s = source(t);

        let first = s.poll(&PollCtx { cursor: None }).await;
        let note_triggers: Vec<_> = first
            .triggers
            .iter()
            .filter(|t| t.kind == "note")
            .collect();
        assert_eq!(note_triggers.len(), 1, "live + history note collapse to one");
        assert_eq!(
            note_triggers[0].id,
            ids::key(&["gitlab", &format!("note:500@{TS}")])
        );
        assert!(of_kind(&first, "merge_request").is_some());

        // Re-poll with the advanced cursor: FakeTransport ignores `since` and
        // returns everything again, but every id is in `seen` -> no triggers.
        let second = s
            .poll(&PollCtx {
                cursor: first.next_cursor.clone(),
            })
            .await;
        assert!(second.triggers.is_empty(), "deterministic ids are idempotent");
        assert!(second.poll_error.is_none());
    }

    /// Bot actors (flag, `-bot`, `[bot]`) are machine-trusted; humans are
    /// external.
    #[tokio::test]
    async fn bot_actors_are_machine_trusted() {
        let mut t = FakeTransport::default();
        t.events = Ok(vec![mr_event(9, "opened", TS)]);
        t.merge_requests.insert(9, mr(9, "opened", "prem", OBJ_TS));
        t.mr_notes.insert(
            9,
            vec![
                note(1, "flag bot", "ci-runner", true, TS, false),
                note(2, "suffix bot", "renovate-bot", false, TS, false),
                note(3, "bracket bot", "dep[bot]", false, TS, false),
                note(4, "a human", "prem", false, TS, false),
            ],
        );
        let s = source(t);

        let r = s.poll(&PollCtx { cursor: None }).await;
        let by_id = |id: u64| {
            r.triggers
                .iter()
                .find(|t| t.native_id == format!("note:{id}@{TS}"))
                .unwrap()
        };
        for id in [1, 2, 3] {
            let tr = by_id(id);
            assert!(tr.actor_is_bot, "note {id} must be a bot");
            assert_eq!(tr.trust, Trust::Machine);
        }
        let human = by_id(4);
        assert!(!human.actor_is_bot);
        assert_eq!(human.trust, Trust::External);
    }

    /// GitLab MR state maps onto PullState and the B1 close_outcome
    /// (merged/closed -> terminal, opened/locked -> open/null).
    #[tokio::test]
    async fn mr_close_outcome_mapping() {
        for (raw, state_s, outcome) in [
            ("merged", "merged", Value::String("merged".into())),
            ("closed", "closed", Value::String("closed".into())),
            ("opened", "open", Value::Null),
            ("locked", "open", Value::Null),
        ] {
            let mut t = FakeTransport::default();
            t.events = Ok(vec![mr_event(9, "updated", TS)]);
            t.merge_requests.insert(9, mr(9, raw, "prem", OBJ_TS));
            let s = source(t);
            let r = s.poll(&PollCtx { cursor: None }).await;
            let mt = of_kind(&r, "merge_request").unwrap();
            assert_eq!(mt.meta["state"], state_s, "state for {raw}");
            assert_eq!(mt.meta["close_outcome"], outcome, "outcome for {raw}");
            assert_eq!(mt.meta["pull_ref"]["state"], state_s);
            assert_eq!(mt.meta["merged"], raw == "merged");
        }
    }

    /// Note mention addressing is boundary-safe (reused detector), and
    /// `system: true` notes are skipped.
    #[tokio::test]
    async fn note_mention_and_system_flag() {
        let mut t = FakeTransport::default();
        t.events = Ok(vec![mr_event(9, "opened", TS)]);
        t.merge_requests.insert(9, mr(9, "opened", "prem", OBJ_TS));
        t.mr_notes.insert(
            9,
            vec![
                note(10, "@agentbot please look", "prem", false, TS, false),
                note(11, "system generated", "gitlab", true, TS, true),
            ],
        );
        let s = source(t);

        let r = s.poll(&PollCtx { cursor: None }).await;
        let note_triggers: Vec<_> = r.triggers.iter().filter(|t| t.kind == "note").collect();
        assert_eq!(note_triggers.len(), 1, "system note is skipped");
        assert_eq!(note_triggers[0].meta["note_id"], 10);
        assert_eq!(note_triggers[0].addressed, Addressing::Mention);
        assert_eq!(note_triggers[0].meta["row"], "notes");
        assert_eq!(note_triggers[0].meta["iid"], 9);
    }

    /// An issue event produces an issue trigger with canonical thread key.
    #[tokio::test]
    async fn issue_trigger_and_thread() {
        let mut t = FakeTransport::default();
        t.events = Ok(vec![issue_event(4, "opened", TS)]);
        t.issues.insert(4, issue(4, OBJ_TS));
        let s = source(t);

        let r = s.poll(&PollCtx { cursor: None }).await;
        assert!(r.poll_error.is_none());
        let it = of_kind(&r, "issue").expect("issue trigger");
        assert_eq!(it.id, ids::key(&["gitlab", &format!("issue:4@{OBJ_TS}")]));
        assert_eq!(it.thread_key.as_str(), "gitlab:4");
        assert_eq!(it.meta["row"], "issues");
        assert_eq!(it.meta["title"], "Issue #4");
    }

    // ------------------------------------------------------------------
    // Error semantics.
    // ------------------------------------------------------------------

    /// A failed events step records the first error and leaves the cursor
    /// unadvanced (also when a prior cursor was supplied).
    #[tokio::test]
    async fn poll_error_keeps_cursor() {
        let mut t = FakeTransport::default();
        t.events = Err("rate limited".to_string());
        let s = source(t);

        let r = s.poll(&PollCtx { cursor: None }).await;
        assert_eq!(r.poll_error.as_deref(), Some("project_events: rate limited"));
        assert!(r.triggers.is_empty());
        assert!(r.next_cursor.is_none(), "cursor advances only on success");

        let prior = r#"{"since":"2026-01-01T00:00:00Z","seen":["abc"]}"#;
        let r2 = s
            .poll(&PollCtx {
                cursor: Some(prior.to_string()),
            })
            .await;
        assert!(r2.next_cursor.is_none(), "previous cursor is preserved");
    }

    /// A failed *step* does not abort the round: the object fetch fails but
    /// the independent notes step still emits its trigger, while the cursor
    /// does not advance.
    #[tokio::test]
    async fn failed_step_still_runs_other_steps() {
        let mut t = FakeTransport::default();
        t.events = Ok(vec![mr_event(9, "opened", TS)]);
        t.fail_mr = Some("boom".to_string());
        t.mr_notes.insert(9, vec![note(1, "hello", "prem", false, TS, false)]);
        let s = source(t);

        let r = s.poll(&PollCtx { cursor: None }).await;
        let err = r.poll_error.clone().expect("failed step is recorded");
        assert!(err.contains("merge_requests 9: boom"), "first error: {err}");
        assert!(
            kinds(&r).contains(&"note"),
            "the independent notes step still ran"
        );
        assert_eq!(r.next_cursor, None);
    }

    // ------------------------------------------------------------------
    // Cursor contract.
    // ------------------------------------------------------------------

    /// The cursor round-trips (`since` watermark + bounded `seen`), and a
    /// corrupted / non-object / partially-malformed cursor degrades to a
    /// fresh first poll defensively.
    #[tokio::test]
    async fn cursor_round_trip_and_corrupted_parse() {
        let mut t = FakeTransport::default();
        t.events = Ok(vec![mr_event(9, "opened", TS)]);
        t.merge_requests.insert(9, mr(9, "opened", "prem", OBJ_TS));
        let s = source(t);

        let first = s.poll(&PollCtx { cursor: None }).await;
        let raw = first.next_cursor.as_deref().expect("clean round advances");
        let v: Value = serde_json::from_str(raw).unwrap();
        assert_eq!(v["since"], TS);
        assert!(v["seen"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x.as_str() == Some(first.triggers[0].id.as_str())));

        let fresh = CursorState::parse(Some("not json at all"));
        assert!(fresh.since.is_none() && fresh.seen.is_empty());
        let fresh = CursorState::parse(Some("[1,2,3]"));
        assert!(fresh.since.is_none() && fresh.seen.is_empty());
        let partial = CursorState::parse(Some(r#"{"since":"X","seen":[1,"ok",null]}"#));
        assert_eq!(partial.since.as_deref(), Some("X"));
        assert_eq!(partial.seen, vec!["ok".to_string()]);
    }

    // ------------------------------------------------------------------
    // Addressing (documented reuse of github_source::address_detection).
    // ------------------------------------------------------------------

    /// Boundary-safe `@username` detection is reused verbatim from
    /// `github_source`: exact logins match, emails/longer logins do not.
    #[test]
    fn mention_addressing_is_boundary_safe() {
        let mention = |body: &str| address_detection(body, "agent");
        assert_eq!(mention("@agent"), Addressing::Mention);
        assert_eq!(mention("ping @Agent:"), Addressing::Mention);
        assert_eq!(mention("(@agent)"), Addressing::Mention);
        assert_eq!(mention("@agent."), Addressing::Mention);
        assert_eq!(mention("@agentbot"), Addressing::None);
        assert_eq!(mention("x@agent"), Addressing::None);
        assert_eq!(mention("first.last@agent"), Addressing::None);
        assert_eq!(address_detection("", "agent"), Addressing::None);
        assert_eq!(address_detection("@agent", ""), Addressing::None);
        assert_eq!(address_detection("@agentbot hi", AGENT), Addressing::Mention);
    }

    // ------------------------------------------------------------------
    // SPI surface: scope, thread, policy, environment, interval, dyn.
    // ------------------------------------------------------------------

    /// Scope rows follow the observe switches; the aggregate picks the first
    /// observed stream in fixed order.
    #[test]
    fn scope_rows_follow_observe_switches() {
        let s = source(FakeTransport::default());
        for row in ["issues", "merge_requests", "notes", "pipelines"] {
            assert_eq!(s.scope_for(row).row, row);
            assert!(s.scope_for(row).observes_all);
            assert!(s.scope_for(row).listened);
        }
        assert!(!s.scope_for("unknown").listened);

        let scope = s.scope(&json!({}));
        assert_eq!(scope.row, "issues");
        assert!(scope.observes_all);

        let scope = s.scope(&json!({
            "observe_issues": false, "observe_merge_requests": false,
            "observe_notes": true, "observe_pipelines": false
        }));
        assert_eq!(scope.row, "notes");

        let scope = s.scope(&json!({
            "observe_issues": false, "observe_merge_requests": false,
            "observe_notes": false, "observe_pipelines": true
        }));
        assert_eq!(scope.row, "pipelines");
    }

    /// The default policy seeds bots from the agent + configured bot
    /// usernames and allowed from `allowed_users`; `with_policy` replaces it;
    /// environment declares the two non-secret variables.
    #[test]
    fn policy_and_environment() {
        let cfg = GitLabSourceCfg {
            allowed_users: vec!["prem".to_string(), "lead".to_string()],
            bot_usernames: vec!["custom-bot".to_string()],
            ..GitLabSourceCfg::default()
        };
        let s = GitLabSource::new(PROJECT, AGENT, Arc::new(FakeTransport::default()), cfg);
        let part = s.policy_part().expect("the source declares a part");
        assert_eq!(part.bots, vec![AGENT.to_string(), "custom-bot".to_string()]);
        assert_eq!(part.allowed.len(), 2);
        assert_eq!(part.allowed[0].id, "prem");
        assert_eq!(part.cells, AdmissionCells::default());

        let env = s.environment();
        let keys: Vec<&str> = env.iter().map(|v| v.key.as_str()).collect();
        assert_eq!(keys, vec!["PHOENIX_GITLAB_PROJECT", "PHOENIX_GITLAB_HOST"]);
        assert_eq!(env[0].value, PROJECT);
        assert!(!env[0].description.is_empty() && !env[1].description.is_empty());

        // Empty constructor project falls back to the config-declared one.
        let s2 = GitLabSource::new(
            "",
            AGENT,
            Arc::new(FakeTransport::default()),
            GitLabSourceCfg {
                project: "fallback/proj".to_string(),
                ..GitLabSourceCfg::default()
            },
        );
        assert_eq!(s2.environment()[0].value, "fallback/proj");

        let replaced = s.with_policy(SourcePolicyPart {
            bots: vec!["other-bot".to_string()],
            ..SourcePolicyPart::default()
        });
        assert_eq!(replaced.policy_part().unwrap().bots, vec!["other-bot"]);
    }

    /// `thread_of` recomputes canonically from `meta["iid"]`, falling back to
    /// the embedded key then the empty default.
    #[test]
    fn thread_of_is_canonical_from_meta_iid() {
        let s = source(FakeTransport::default());
        let mut trigger = Trigger {
            meta: json!({ "iid": 42 }),
            ..Trigger::default()
        };
        assert_eq!(s.thread_of(&trigger), ThreadKey("gitlab:42".to_string()));
        trigger.meta = Value::Null;
        trigger.thread_key = ThreadKey("gitlab:7".to_string());
        assert_eq!(s.thread_of(&trigger), ThreadKey("gitlab:7".to_string()));
        trigger.thread_key = ThreadKey::default();
        assert_eq!(s.thread_of(&trigger), ThreadKey::default());
    }

    /// Text is budgeted to the plan D4 ceiling on a char boundary.
    #[test]
    fn trigger_text_is_budgeted() {
        assert_eq!(budget_text("short"), "short");
        let long = "e".repeat(MAX_TRIGGER_TEXT + 10);
        assert_eq!(budget_text(&long).chars().count(), MAX_TRIGGER_TEXT);
        let multibyte = "é".repeat(MAX_TRIGGER_TEXT + 3);
        let cut = budget_text(&multibyte);
        assert_eq!(cut.chars().count(), MAX_TRIGGER_TEXT);
        assert!(cut.ends_with('é'));
    }

    /// The transport hint feeds the poll interval, else the cfg default.
    #[test]
    fn poll_interval_hint_prefers_transport() {
        let mut t = FakeTransport::default();
        t.hint = Some(30);
        let s = GitLabSource::new(PROJECT, AGENT, Arc::new(t), GitLabSourceCfg::default());
        assert_eq!(s.poll_interval_hint(), Some(30));
        assert_eq!(source(FakeTransport::default()).poll_interval_hint(), Some(60));
    }

    /// The source is object-safe: holdable as `Box<dyn WorkSource>`.
    #[tokio::test]
    async fn works_through_dyn_work_source() {
        let mut t = FakeTransport::default();
        t.events = Ok(vec![mr_event(9, "opened", TS)]);
        t.merge_requests.insert(9, mr(9, "opened", "prem", OBJ_TS));
        let boxed: Box<dyn WorkSource> = Box::new(source(t));
        assert_eq!(boxed.id(), "gitlab-acme-widgets");
        let r = boxed.poll(&PollCtx { cursor: None }).await;
        assert!(kinds(&r).contains(&"merge_request"));
        assert!(boxed.policy_part().is_some());
        assert_eq!(boxed.environment().len(), 2);
    }

    // ------------------------------------------------------------------
    // Pipelines & config defaults.
    // ------------------------------------------------------------------

    /// Pipeline status on events yields at most one trigger per iid per round
    /// (the latest by time), with a deterministic fingerprint in the meta.
    #[tokio::test]
    async fn pipeline_trigger_once_per_iid() {
        let mut t = FakeTransport::default();
        t.events = Ok(vec![
            pipeline_event(9, "running", "2026-01-02T01:00:00Z"),
            pipeline_event(9, "failed", "2026-01-02T02:00:00Z"),
        ]);
        let s = source(t);

        let r = s.poll(&PollCtx { cursor: None }).await;
        let pipelines: Vec<_> = r.triggers.iter().filter(|t| t.kind == "pipeline").collect();
        assert_eq!(pipelines.len(), 1, "at most one trigger per iid per round");
        assert_eq!(pipelines[0].meta["row"], "pipelines");
        assert_eq!(pipelines[0].meta["status"], "failed", "latest state wins");
        assert!(pipelines[0].meta["fingerprint"].is_string());
        assert_eq!(pipelines[0].trust, Trust::Machine);
        assert!(pipelines[0].actor_is_bot);
    }

    /// Every serde field is defaulted so partial/empty configs deserialize.
    #[test]
    fn cfg_serde_defaults_are_total() {
        let cfg: GitLabSourceCfg = serde_json::from_value(json!({})).unwrap();
        assert_eq!(cfg, GitLabSourceCfg::default());
        assert_eq!(cfg.project, "local/project");
        assert_eq!(cfg.agent_username, "");
        assert_eq!(cfg.poll_seconds, 60);
        assert!(cfg.observe_issues && cfg.observe_merge_requests && cfg.observe_notes);
        assert!(cfg.observe_pipelines);
        assert!(cfg.allowed_users.is_empty() && cfg.bot_usernames.is_empty());

        let partial: GitLabSourceCfg =
            serde_json::from_value(json!({ "observe_notes": false, "poll_seconds": 5 })).unwrap();
        assert!(!partial.observe_notes);
        assert!(partial.observe_issues, "unspecified fields keep their defaults");
        assert_eq!(partial.poll_seconds, 5);
    }
}
