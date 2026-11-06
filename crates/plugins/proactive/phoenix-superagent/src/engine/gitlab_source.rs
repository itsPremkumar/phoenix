//! Injectable GitLab repository work source, not a chat-channel connection.
//! REST-shaped events, issue/MR objects and notes are normalized into the
//! same WorkSource contract as GitHub. No credentials, HTTP client, or database
//! are constructed here. Mention detection and close outcomes reuse the
//! canonical GitHub/pull helpers.
//!
//! Cursor `{version, since?, seen, pipelines}` advances only on a clean round.
//! Issue and MR iids have SEPARATE namespaces in GitLab; both the project and
//! object kind are included in identities. Pipeline events are optional facts
//! in the transport envelope (the project-events REST endpoint alone does not
//! expose all pipelines; a host transport must supply them for full CI coverage).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::engine::github_source::address_detection;
use crate::gate::Addressing;
use crate::ids;
use crate::integrations::pull::{close_outcome, PullRef, PullState};
use crate::sources::{
    ActorRef, EnvVar, PollCtx, PollResult, ScopeRule, SourceCfg, SourcePolicyPart, ThreadKey,
    Trigger, Trust, WorkSource,
};

const SEEN_LIMIT: usize = 512;
const MAX_EVENTS: usize = 100;
const MAX_TRIGGERS: usize = 500;
const MAX_TEXT: usize = 4_000;

#[async_trait::async_trait]
pub trait GitLabTransport: Send + Sync {
    async fn project_events(&self, since: Option<&str>) -> Result<Vec<Value>, String>;
    async fn merge_request(&self, iid: u64) -> Result<Value, String>;
    async fn merge_request_notes(
        &self,
        iid: u64,
        since: Option<&str>,
    ) -> Result<Vec<Value>, String>;
    async fn issue(&self, iid: u64) -> Result<Value, String>;
    async fn issue_notes(&self, iid: u64, since: Option<&str>) -> Result<Vec<Value>, String>;
    fn poll_interval_hint(&self) -> Option<u64> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLabSourceCfg {
    #[serde(default = "default_project")]
    pub project: String,
    #[serde(default)]
    pub agent_username: String,
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_poll")]
    pub poll_seconds: u64,
    #[serde(default = "default_on")]
    pub observe_issues: bool,
    #[serde(default = "default_on")]
    pub observe_merge_requests: bool,
    #[serde(default = "default_on")]
    pub observe_notes: bool,
    #[serde(default = "default_on")]
    pub observe_pipelines: bool,
    #[serde(default)]
    pub allowed_users: Vec<String>,
    #[serde(default)]
    pub bot_usernames: Vec<String>,
}
fn default_project() -> String {
    "local/project".into()
}
fn default_host() -> String {
    "https://gitlab.com".into()
}
fn default_poll() -> u64 {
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
            host: default_host(),
            poll_seconds: default_poll(),
            observe_issues: true,
            observe_merge_requests: true,
            observe_notes: true,
            observe_pipelines: true,
            allowed_users: Vec::new(),
            bot_usernames: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ObjectKind {
    Issue,
    MergeRequest,
}
impl ObjectKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::MergeRequest => "merge_request",
        }
    }
    fn row(self) -> &'static str {
        match self {
            Self::Issue => "issues",
            Self::MergeRequest => "merge_requests",
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PipelineBaseline {
    #[serde(default)]
    fingerprint: String,
    #[serde(default)]
    revision: u64,
}
#[derive(Debug, Default, Serialize, Deserialize)]
struct GitLabCursor {
    #[serde(default = "cursor_version")]
    version: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    since: Option<String>,
    #[serde(default)]
    seen: Vec<String>,
    #[serde(default)]
    pipelines: BTreeMap<String, PipelineBaseline>,
}
fn cursor_version() -> u8 {
    1
}

pub struct GitLabSource {
    project: String,
    agent_username: String,
    source_id: String,
    cfg: GitLabSourceCfg,
    policy: SourcePolicyPart,
    transport: Arc<dyn GitLabTransport>,
}

impl GitLabSource {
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
        let mut bots = cfg.bot_usernames.clone();
        if !agent_username.is_empty() && !bots.contains(&agent_username) {
            bots.push(agent_username.clone());
        }
        let policy = SourcePolicyPart {
            bots,
            allowed: cfg
                .allowed_users
                .iter()
                .map(|id| ActorRef {
                    id: id.clone(),
                    display_name: None,
                })
                .collect(),
            ..SourcePolicyPart::default()
        };
        let source_id = format!("gitlab-{}", ids::key(&[&cfg.host, &project]));
        Self {
            project,
            agent_username,
            source_id,
            cfg,
            policy,
            transport,
        }
    }
    pub fn with_policy(mut self, policy: SourcePolicyPart) -> Self {
        self.policy = policy;
        self
    }
    pub fn poll_interval_hint(&self) -> Option<u64> {
        Some(
            self.transport
                .poll_interval_hint()
                .unwrap_or(self.cfg.poll_seconds)
                .clamp(1, 3600),
        )
    }
    pub fn scope_for(&self, row: &str) -> ScopeRule {
        let on = match row {
            "issues" => self.cfg.observe_issues,
            "merge_requests" => self.cfg.observe_merge_requests,
            "notes" => self.cfg.observe_notes,
            "pipelines" => self.cfg.observe_pipelines,
            _ => false,
        };
        ScopeRule {
            row: row.into(),
            observes_all: on,
            listened: on,
        }
    }
    fn thread(&self, kind: &str, iid: u64) -> ThreadKey {
        ThreadKey(format!("gitlab:{}:{kind}:{iid}", self.source_id))
    }
    fn trigger(
        &self,
        kind: &str,
        parent: ObjectKind,
        iid: u64,
        native_id: String,
        body: &str,
        at: &str,
        payload: &Value,
        meta: Value,
    ) -> Trigger {
        let actor = payload
            .pointer("/author/username")
            .and_then(Value::as_str)
            .or_else(|| payload.get("author_username").and_then(Value::as_str))
            .unwrap_or("unknown");
        let actor_is_bot = payload
            .pointer("/author/bot")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || self
                .policy
                .bots
                .iter()
                .any(|b| b.eq_ignore_ascii_case(actor))
            || actor.ends_with("[bot]")
            || actor.ends_with("-bot");
        Trigger {
            id: ids::key(&["gitlab", &self.source_id, &native_id]),
            source_id: self.source_id.clone(),
            kind: kind.into(),
            actor: actor.into(),
            actor_is_bot,
            addressed: address_detection(body, &self.agent_username),
            text: body.chars().take(MAX_TEXT).collect(),
            at: epoch_ms(at).unwrap_or(0),
            thread_key: self.thread(parent.as_str(), iid),
            native_id,
            trust: if actor_is_bot {
                Trust::Machine
            } else {
                Trust::External
            },
            meta,
        }
    }
    fn object_trigger(&self, kind: ObjectKind, iid: u64, object: &Value) -> Trigger {
        let at = string(object, "updated_at");
        let body = string(object, "description");
        let mut meta = json!({"row":kind.row(), "iid":iid, "object_kind":kind.as_str(), "title":string(object,"title")});
        if kind == ObjectKind::MergeRequest {
            let state = match string(object, "state") {
                "merged" => PullState::Merged,
                "closed" => PullState::Closed,
                _ => PullState::Open,
            };
            let author = object
                .pointer("/author/username")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let pull = PullRef {
                number: iid,
                head_branch: string(object, "source_branch").into(),
                head_repo: self.project.clone(),
                author: author.into(),
                is_agent_authored: !self.agent_username.is_empty() && author == self.agent_username,
                state,
            };
            meta["pull_ref"] = json!(pull);
            meta["close_outcome"] = json!(close_outcome(state).map(|o| o.as_str()));
            meta["web_url"] = json!(string(object, "web_url"));
        }
        self.trigger(
            kind.as_str(),
            kind,
            iid,
            format!("{}:{iid}@{at}", kind.as_str()),
            body,
            at,
            object,
            meta,
        )
    }
    fn note_trigger(&self, kind: ObjectKind, iid: u64, note: &Value) -> Option<Trigger> {
        if note.get("system").and_then(Value::as_bool).unwrap_or(false) {
            return None;
        }
        let id = note.get("id")?.as_u64()?;
        let at = note
            .get("updated_at")
            .and_then(Value::as_str)
            .unwrap_or_else(|| string(note, "created_at"));
        Some(self.trigger(
            "note",
            kind,
            iid,
            format!("note:{}:{iid}:{id}@{at}", kind.as_str()),
            string(note, "body"),
            at,
            note,
            json!({"row":"notes", "iid":iid, "object_kind":kind.as_str(), "note_id":id}),
        ))
    }

    async fn poll_inner(&self, cx: &PollCtx) -> Result<PollResult, String> {
        if !valid_host(&self.cfg.host) || self.project.trim().is_empty() {
            return Err("invalid GitLab routing configuration".into());
        }
        let mut cursor = match cx.cursor.as_deref() {
            Some(raw) => serde_json::from_str::<GitLabCursor>(raw)
                .map_err(|_| "invalid GitLab cursor".to_string())?,
            None => GitLabCursor {
                version: 1,
                ..GitLabCursor::default()
            },
        };
        if cursor.version != 1
            || cursor.seen.len() > SEEN_LIMIT
            || cursor.pipelines.len() > MAX_EVENTS
        {
            return Err("unsupported or oversized GitLab cursor".into());
        }
        if cursor
            .since
            .as_deref()
            .is_some_and(|s| epoch_ms(s).is_none())
        {
            return Err("invalid GitLab cursor timestamp".into());
        }
        if !["issues", "merge_requests", "notes", "pipelines"]
            .iter()
            .any(|r| self.scope_for(r).listened)
        {
            return Ok(PollResult::default());
        }
        let events = self
            .transport
            .project_events(cursor.since.as_deref())
            .await
            .map_err(|_| "GitLab project events poll failed".to_string())?;
        if events.len() > MAX_EVENTS {
            return Err("GitLab events batch exceeds 100 items".into());
        }
        let mut targets = BTreeSet::new();
        let mut seen: BTreeSet<String> = cursor.seen.iter().cloned().collect();
        let mut triggers = Vec::new();
        let mut error = None;
        let mut max_at = cursor.since.as_deref().and_then(epoch_ms);
        let mut pipeline_events: BTreeMap<String, (i64, &Value)> = BTreeMap::new();
        for event in &events {
            if let Some(at) = epoch_ms(string(event, "created_at")) {
                max_at = Some(max_at.map_or(at, |old| old.max(at)));
            }
            if let Some(parent) = object_target(event) {
                targets.insert(parent);
            }
            if self.cfg.observe_notes {
                if let Some(note) = event.get("note") {
                    if let Some((kind, iid)) = object_target(event) {
                        if let Some(t) = self.note_trigger(kind, iid, note) {
                            push(&mut triggers, &mut seen, t);
                        }
                    }
                    // Do not fabricate a parent from a global target_id. An
                    // unresolvable note is a retryable transport gap.
                    else {
                        error.get_or_insert("GitLab note is missing its parent iid".to_string());
                    }
                }
            }
            if self.cfg.observe_pipelines {
                if let Some(pipeline) = event
                    .get("pipeline")
                    .filter(|p| p.get("status").and_then(Value::as_str).is_some())
                {
                    let key = format!("{}:{}", string(pipeline, "ref"), string(pipeline, "sha"));
                    let at = epoch_ms(string(event, "created_at")).unwrap_or(0);
                    if pipeline_events.get(&key).is_none_or(|(old, _)| at > *old) {
                        pipeline_events.insert(key, (at, pipeline));
                    }
                }
            }
        }
        for (kind, iid) in targets {
            if self.scope_for(kind.row()).listened {
                let object = match kind {
                    ObjectKind::Issue => self.transport.issue(iid).await,
                    ObjectKind::MergeRequest => self.transport.merge_request(iid).await,
                };
                match object {
                    Ok(object) if object.get("iid").and_then(Value::as_u64) == Some(iid) => {
                        push(
                            &mut triggers,
                            &mut seen,
                            self.object_trigger(kind, iid, &object),
                        );
                    }
                    Ok(_) => {
                        error.get_or_insert("GitLab object iid mismatch".to_string());
                    }
                    Err(_) => {
                        error.get_or_insert(format!("GitLab {} fetch failed", kind.as_str()));
                    }
                }
            }
            if self.cfg.observe_notes {
                let notes = match kind {
                    ObjectKind::Issue => {
                        self.transport
                            .issue_notes(iid, cursor.since.as_deref())
                            .await
                    }
                    ObjectKind::MergeRequest => {
                        self.transport
                            .merge_request_notes(iid, cursor.since.as_deref())
                            .await
                    }
                };
                match notes {
                    Ok(notes) if notes.len() <= MAX_EVENTS => {
                        for note in &notes {
                            if let Some(t) = self.note_trigger(kind, iid, note) {
                                push(&mut triggers, &mut seen, t);
                            }
                        }
                    }
                    Ok(_) => {
                        error.get_or_insert("GitLab notes batch exceeds 100 items".to_string());
                    }
                    Err(_) => {
                        error.get_or_insert("GitLab notes fetch failed".to_string());
                    }
                }
            }
        }
        for (key, (at, pipeline)) in pipeline_events {
            let fingerprint = ids::key(&["pipeline", &key, string(pipeline, "status")]);
            let baseline = cursor.pipelines.entry(key.clone()).or_default();
            if baseline.fingerprint == fingerprint {
                continue;
            }
            baseline.revision = baseline
                .revision
                .checked_add(1)
                .ok_or_else(|| "GitLab pipeline revision exhausted".to_string())?;
            baseline.fingerprint = fingerprint.clone();
            let native_id = format!("pipeline:{key}:{}:{fingerprint}", baseline.revision);
            let text = format!(
                "GitLab pipeline on {} is {}.",
                string(pipeline, "ref"),
                string(pipeline, "status")
            );
            push(
                &mut triggers,
                &mut seen,
                Trigger {
                    id: ids::key(&["gitlab", &self.source_id, &native_id]),
                    source_id: self.source_id.clone(),
                    kind: "pipeline".into(),
                    actor: "gitlab-ci[bot]".into(),
                    actor_is_bot: true,
                    addressed: Addressing::None,
                    text,
                    at,
                    thread_key: ThreadKey(format!("gitlab:{}:pipeline:{key}", self.source_id)),
                    native_id,
                    trust: Trust::Machine,
                    meta: json!({"row":"pipelines", "fingerprint":fingerprint, "revision":baseline.revision,
                    "status":string(pipeline,"status"), "sha":string(pipeline,"sha"), "ref":string(pipeline,"ref")}),
                },
            );
        }
        if triggers.len() > MAX_TRIGGERS || cursor.pipelines.len() > MAX_EVENTS {
            return Err("GitLab poll exceeds its output bound".into());
        }
        if let Some(error) = error {
            return Ok(PollResult {
                triggers,
                next_cursor: None,
                poll_error: Some(error),
            });
        }
        cursor.seen.extend(triggers.iter().map(|t| t.id.clone()));
        if cursor.seen.len() > SEEN_LIMIT {
            cursor.seen.drain(..cursor.seen.len() - SEEN_LIMIT);
        }
        cursor.since = max_at
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|at| at.to_rfc3339());
        Ok(PollResult {
            triggers,
            next_cursor: Some(serde_json::to_string(&cursor).map_err(|e| e.to_string())?),
            poll_error: None,
        })
    }
}

fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn valid_host(host: &str) -> bool {
    reqwest::Url::parse(host).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    })
}
fn epoch_ms(raw: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|at| at.timestamp_millis())
}
fn parse_kind(raw: &str) -> Option<ObjectKind> {
    match raw {
        "Issue" | "issue" => Some(ObjectKind::Issue),
        "MergeRequest" | "merge_request" => Some(ObjectKind::MergeRequest),
        _ => None,
    }
}
fn object_target(event: &Value) -> Option<(ObjectKind, u64)> {
    if let Some(kind) = parse_kind(string(event, "target_type")) {
        return Some((kind, event.get("target_iid")?.as_u64()?));
    }
    let note = event.get("note")?;
    Some((
        parse_kind(string(note, "noteable_type"))?,
        note.get("noteable_iid")?.as_u64()?,
    ))
}
fn push(triggers: &mut Vec<Trigger>, seen: &mut BTreeSet<String>, trigger: Trigger) {
    if seen.insert(trigger.id.clone()) {
        triggers.push(trigger);
    }
}

#[async_trait::async_trait]
impl WorkSource for GitLabSource {
    fn id(&self) -> &str {
        &self.source_id
    }
    fn scope(&self, cfg: &SourceCfg) -> ScopeRule {
        let on = serde_json::from_value::<GitLabSourceCfg>(cfg.clone())
            .map(|c| {
                !c.project.trim().is_empty()
                    && valid_host(&c.host)
                    && (c.observe_issues
                        || c.observe_merge_requests
                        || c.observe_notes
                        || c.observe_pipelines)
            })
            .unwrap_or(false);
        ScopeRule {
            row: "gitlab".into(),
            observes_all: on,
            listened: on,
        }
    }
    async fn poll(&self, cx: &PollCtx) -> PollResult {
        match self.poll_inner(cx).await {
            Ok(result) => result,
            Err(error) => PollResult {
                poll_error: Some(error),
                ..PollResult::default()
            },
        }
    }
    fn thread_of(&self, trigger: &Trigger) -> ThreadKey {
        trigger.thread_key.clone()
    }
    fn policy_part(&self) -> Option<SourcePolicyPart> {
        Some(self.policy.clone())
    }
    fn environment(&self) -> Vec<EnvVar> {
        if !valid_host(&self.cfg.host) {
            return Vec::new();
        }
        vec![
            EnvVar {
                key: "PHOENIX_GITLAB_PROJECT".into(),
                value: self.project.clone(),
                description: "GitLab project routing identity (not credentials).".into(),
            },
            EnvVar {
                key: "PHOENIX_GITLAB_HOST".into(),
                value: self.cfg.host.clone(),
                description: "GitLab host routing identity.".into(),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TS: &str = "2026-11-06T12:00:00Z";
    #[derive(Default)]
    struct FakeTransport {
        events: Vec<Value>,
        objects: BTreeMap<(ObjectKind, u64), Value>,
        notes: BTreeMap<(ObjectKind, u64), Vec<Value>>,
        fail_events: bool,
        fail_objects: bool,
        fail_notes: bool,
    }
    #[async_trait::async_trait]
    impl GitLabTransport for FakeTransport {
        async fn project_events(&self, _: Option<&str>) -> Result<Vec<Value>, String> {
            if self.fail_events {
                Err("provider credentials must be redacted".into())
            } else {
                Ok(self.events.clone())
            }
        }
        async fn merge_request(&self, iid: u64) -> Result<Value, String> {
            self.object(ObjectKind::MergeRequest, iid)
        }
        async fn issue(&self, iid: u64) -> Result<Value, String> {
            self.object(ObjectKind::Issue, iid)
        }
        async fn merge_request_notes(
            &self,
            iid: u64,
            _: Option<&str>,
        ) -> Result<Vec<Value>, String> {
            self.notes(ObjectKind::MergeRequest, iid)
        }
        async fn issue_notes(&self, iid: u64, _: Option<&str>) -> Result<Vec<Value>, String> {
            self.notes(ObjectKind::Issue, iid)
        }
    }
    impl FakeTransport {
        fn object(&self, kind: ObjectKind, iid: u64) -> Result<Value, String> {
            if self.fail_objects {
                Err("fetch failed".into())
            } else {
                self.objects
                    .get(&(kind, iid))
                    .cloned()
                    .ok_or_else(|| "missing".into())
            }
        }
        fn notes(&self, kind: ObjectKind, iid: u64) -> Result<Vec<Value>, String> {
            if self.fail_notes {
                Err("notes failed".into())
            } else {
                Ok(self.notes.get(&(kind, iid)).cloned().unwrap_or_default())
            }
        }
    }
    fn event(kind: &str, iid: u64) -> Value {
        json!({"target_type":kind,"target_iid":iid,"created_at":TS})
    }
    fn object(iid: u64, state: &str) -> Value {
        json!({"iid":iid,"state":state,"description":"@agent fix only what the user requested",
        "title":"User bug report","updated_at":TS,"author":{"username":"alice"},"source_branch":"agent/fix-test"})
    }
    fn note(id: u64, body: &str) -> Value {
        json!({"id":id,"body":body,"created_at":TS,"author":{"username":"alice"}})
    }
    fn source(t: FakeTransport) -> GitLabSource {
        GitLabSource::new(
            "group/repo",
            "agent",
            Arc::new(t),
            GitLabSourceCfg::default(),
        )
    }
    fn transport() -> FakeTransport {
        let mut t = FakeTransport {
            events: vec![event("MergeRequest", 7)],
            ..FakeTransport::default()
        };
        t.objects
            .insert((ObjectKind::MergeRequest, 7), object(7, "opened"));
        t
    }
    #[tokio::test]
    async fn mr_event_is_deterministic_threaded_and_preserves_request_text() {
        let s = source(transport());
        let r = s.poll(&PollCtx::default()).await;
        let t = &r.triggers[0];
        assert_eq!(
            t.id,
            ids::key(&["gitlab", s.id(), &format!("merge_request:7@{TS}")])
        );
        assert_eq!(t.addressed, Addressing::Mention);
        assert!(t.text.contains("only what the user requested"));
        assert_eq!(t.trust, Trust::External);
        assert_eq!(s.thread_of(t), t.thread_key);
    }
    #[tokio::test]
    async fn live_notes_and_history_backfill_collapse_to_one_id() {
        let mut t = transport();
        let mut n = note(44, "@agent continue");
        n["noteable_type"] = json!("MergeRequest");
        n["noteable_iid"] = json!(7);
        t.events
            .push(json!({"target_type":"Note","note":n,"created_at":TS}));
        t.notes.insert((ObjectKind::MergeRequest, 7), vec![n]);
        let s = source(t);
        let r = s.poll(&PollCtx::default()).await;
        assert_eq!(r.triggers.iter().filter(|t| t.kind == "note").count(), 1);
        assert!(s
            .poll(&PollCtx {
                cursor: r.next_cursor
            })
            .await
            .triggers
            .is_empty());
    }
    #[tokio::test]
    async fn issue_and_mr_iids_do_not_share_threads_or_ids() {
        let mut t = transport();
        t.events.push(event("Issue", 7));
        t.objects
            .insert((ObjectKind::Issue, 7), object(7, "opened"));
        let r = source(t).poll(&PollCtx::default()).await;
        assert_eq!(r.triggers.len(), 2);
        assert_ne!(r.triggers[0].id, r.triggers[1].id);
        assert_ne!(r.triggers[0].thread_key, r.triggers[1].thread_key);
    }
    #[tokio::test]
    async fn identities_are_scoped_to_the_repository_and_host() {
        let a = source(transport()).poll(&PollCtx::default()).await;
        let b = GitLabSource::new(
            "other/repo",
            "agent",
            Arc::new(transport()),
            GitLabSourceCfg::default(),
        )
        .poll(&PollCtx::default())
        .await;
        assert_ne!(a.triggers[0].id, b.triggers[0].id);
        assert_ne!(a.triggers[0].thread_key, b.triggers[0].thread_key);
    }
    #[tokio::test]
    async fn bot_detection_uses_flags_config_and_suffixes() {
        let mut t = transport();
        let mut a = note(1, "check");
        a["author"] = json!({"username":"runner","bot":true});
        let mut b = note(2, "check");
        b["author"] = json!({"username":"deps-bot"});
        let mut c = note(3, "check");
        c["author"] = json!({"username":"agent"});
        t.notes.insert((ObjectKind::MergeRequest, 7), vec![a, b, c]);
        let r = source(t).poll(&PollCtx::default()).await;
        for n in r.triggers.iter().filter(|t| t.kind == "note") {
            assert!(n.actor_is_bot);
            assert_eq!(n.trust, Trust::Machine);
        }
    }
    #[test]
    fn mention_detector_is_boundary_safe() {
        for text in ["@agent", "(@AGENT):", "please @agent."] {
            assert_eq!(address_detection(text, "agent"), Addressing::Mention);
        }
        for text in ["x@agent", "first.last@agent", "@agentbot", "@agent-else"] {
            assert_eq!(address_detection(text, "agent"), Addressing::None);
        }
    }
    #[tokio::test]
    async fn system_notes_are_not_work_triggers() {
        let mut t = transport();
        let mut n = note(1, "system update");
        n["system"] = json!(true);
        t.notes.insert((ObjectKind::MergeRequest, 7), vec![n]);
        assert!(!source(t)
            .poll(&PollCtx::default())
            .await
            .triggers
            .iter()
            .any(|t| t.kind == "note"));
    }
    #[tokio::test]
    async fn mr_close_outcomes_reuse_pull_rules() {
        for (state, outcome) in [
            ("merged", json!("merged")),
            ("closed", json!("closed")),
            ("opened", Value::Null),
            ("locked", Value::Null),
        ] {
            let mut t = transport();
            t.objects
                .insert((ObjectKind::MergeRequest, 7), object(7, state));
            assert_eq!(
                source(t).poll(&PollCtx::default()).await.triggers[0].meta["close_outcome"],
                outcome
            );
        }
    }
    #[tokio::test]
    async fn global_target_id_is_never_guessed_to_be_a_project_iid() {
        let t = FakeTransport {
            events: vec![json!({"target_type":"MergeRequest","target_id":7000,"created_at":TS})],
            ..FakeTransport::default()
        };
        assert!(source(t)
            .poll(&PollCtx::default())
            .await
            .triggers
            .is_empty());
    }
    #[tokio::test]
    async fn failed_events_poll_keeps_cursor_and_redacts_errors() {
        let r = source(FakeTransport {
            fail_events: true,
            ..FakeTransport::default()
        })
        .poll(&PollCtx::default())
        .await;
        assert!(r.poll_error.is_some());
        assert!(!r.poll_error.unwrap().contains("credentials"));
        assert!(r.next_cursor.is_none());
    }
    #[tokio::test]
    async fn failed_object_step_does_not_prevent_independent_notes_read() {
        let mut t = transport();
        t.fail_objects = true;
        t.notes
            .insert((ObjectKind::MergeRequest, 7), vec![note(1, "hi")]);
        let r = source(t).poll(&PollCtx::default()).await;
        assert!(r.triggers.iter().any(|t| t.kind == "note"));
        assert!(r.next_cursor.is_none());
        assert!(r.poll_error.is_some());
    }
    #[tokio::test]
    async fn note_failure_prevents_cursor_advance() {
        let mut t = transport();
        t.fail_notes = true;
        let r = source(t).poll(&PollCtx::default()).await;
        assert!(r.poll_error.is_some());
        assert!(r.next_cursor.is_none());
    }
    #[tokio::test]
    async fn invalid_cursor_is_an_explicit_error_not_a_reset() {
        for raw in ["bad", "{\"version\":2}", "{\"since\":\"not-a-time\"}"] {
            let r = source(transport())
                .poll(&PollCtx {
                    cursor: Some(raw.into()),
                })
                .await;
            assert!(r.poll_error.is_some());
            assert!(r.next_cursor.is_none());
        }
    }
    #[tokio::test]
    async fn timestamp_watermark_is_advanced_only_on_success() {
        let r = source(transport()).poll(&PollCtx::default()).await;
        let c: GitLabCursor = serde_json::from_str(r.next_cursor.as_ref().unwrap()).unwrap();
        assert_eq!(c.since.as_deref().and_then(epoch_ms), epoch_ms(TS));
        assert!(!c.seen.is_empty());
    }
    fn pipeline(status: &str) -> Value {
        json!({"created_at":TS,"pipeline":{"status":status,"sha":"abc","ref":"main"}})
    }
    #[tokio::test]
    async fn pipeline_fingerprint_changes_once_and_recurrences_are_not_lost() {
        let s = source(FakeTransport {
            events: vec![pipeline("failed")],
            ..FakeTransport::default()
        });
        let a = s.poll(&PollCtx::default()).await;
        assert_eq!(a.triggers.len(), 1);
        assert_eq!(a.triggers[0].trust, Trust::Machine);
        assert!(s
            .poll(&PollCtx {
                cursor: a.next_cursor.clone()
            })
            .await
            .triggers
            .is_empty());
        let recovered = source(FakeTransport {
            events: vec![pipeline("success")],
            ..FakeTransport::default()
        })
        .poll(&PollCtx {
            cursor: a.next_cursor,
        })
        .await;
        let again = s
            .poll(&PollCtx {
                cursor: recovered.next_cursor,
            })
            .await;
        assert_ne!(again.triggers[0].id, a.triggers[0].id);
        assert_eq!(again.triggers[0].meta["revision"], 3);
    }
    #[test]
    fn cfg_defaults_and_policy_environment_are_non_secret() {
        let cfg: GitLabSourceCfg = serde_json::from_value(json!({})).unwrap();
        assert_eq!(cfg, GitLabSourceCfg::default());
        let s = source(FakeTransport::default());
        assert_eq!(s.environment()[0].value, "group/repo");
        assert_eq!(s.policy_part().unwrap().bots, vec!["agent"]);
        assert_eq!(s.poll_interval_hint(), Some(60));
        assert!(!s.scope(&json!({"project":null})).listened);
    }
    #[tokio::test]
    async fn disabled_observation_switches_make_poll_a_noop() {
        let s = GitLabSource::new(
            "group/repo",
            "agent",
            Arc::new(FakeTransport {
                fail_events: true,
                ..FakeTransport::default()
            }),
            GitLabSourceCfg {
                observe_issues: false,
                observe_merge_requests: false,
                observe_notes: false,
                observe_pipelines: false,
                ..GitLabSourceCfg::default()
            },
        );
        assert_eq!(s.poll(&PollCtx::default()).await, PollResult::default());
    }
    #[tokio::test]
    async fn trigger_text_is_bounded_on_unicode_char_boundaries() {
        let mut t = transport();
        let mut o = object(7, "opened");
        o["description"] = json!("é".repeat(MAX_TEXT + 1));
        t.objects.insert((ObjectKind::MergeRequest, 7), o);
        assert_eq!(
            source(t).poll(&PollCtx::default()).await.triggers[0]
                .text
                .chars()
                .count(),
            MAX_TEXT
        );
    }
    #[tokio::test]
    async fn works_through_the_provider_neutral_dyn_source_contract() {
        let s: Box<dyn WorkSource> = Box::new(source(transport()));
        assert_eq!(s.poll(&PollCtx::default()).await.triggers.len(), 1);
        assert!(s.policy_part().is_some());
    }

    #[tokio::test]
    async fn credential_urls_are_not_exported_or_polled() {
        let s = GitLabSource::new(
            "group/repo",
            "agent",
            Arc::new(transport()),
            GitLabSourceCfg {
                host: "https://user:credential@gitlab.example".into(),
                ..GitLabSourceCfg::default()
            },
        );
        assert!(s.environment().is_empty());
        assert!(s.poll(&PollCtx::default()).await.poll_error.is_some());
    }
}
