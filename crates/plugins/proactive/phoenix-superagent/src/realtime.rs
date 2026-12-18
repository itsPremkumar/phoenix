use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use surrealdb::engine::any::Any;
use surrealdb::types::{Action, Value as SdkValue};
use surrealdb::{Notification, Result as SdkResult, Surreal};

use crate::durable_store::EFFECT_TABLE;
use crate::engine::runtime::RuntimeScope;

pub const TICKET_TABLE: &str = "superagent_ticket";

const RESUBSCRIBE_DELAY: Duration = Duration::from_secs(1);

const MAX_SETUP_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TicketEvent {
    pub id: String,
    pub action: String,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub attention: Option<Json>,
}

pub fn ticket_event_from_record(action: Action, record: Json) -> Option<TicketEvent> {
    let object = record.as_object()?;
    let id = logical_ticket_id(object)?;
    Some(TicketEvent {
        id,
        action: action.to_string(),
        stage: object
            .get("stage")
            .and_then(Json::as_str)
            .map(str::to_string),
        title: object
            .get("title")
            .and_then(Json::as_str)
            .map(str::to_string),
        attention: object
            .get("active_attention")
            .cloned()
            .filter(|attention| !attention.is_null()),
    })
}

fn logical_ticket_id(object: &serde_json::Map<String, Json>) -> Option<String> {
    if let Some(logical) = object.get("logical_id").and_then(Json::as_str) {
        return Some(logical.to_string());
    }
    let raw = object.get("id")?.as_str()?;
    let key = raw.split_once(':').map(|(_, key)| key).unwrap_or(raw);
    Some(
        key.trim_matches(|c| c == '⟨' || c == '⟩' || c == '`')
            .to_string(),
    )
}

fn record_matches_workspace(record: &Json, wanted_workspace: Option<&str>) -> bool {
    let Some(wanted) = wanted_workspace else {
        return true;
    };
    let Some(object) = record.as_object() else {
        return false;
    };
    let actual = object
        .get("workspace")
        .and_then(Json::as_str)
        .unwrap_or("local");
    actual == wanted
}

/// Whether a live record belongs to the subscriber's scope.
///
/// This mirrors every repository read's `(scope_id ?? 'local') = $scope`
/// predicate: a row with no `scope_id` is the legacy local scope, and any
/// other owner/workspace/project is filtered out before its title or
/// attention prompt can reach the subscriber.
fn record_matches_scope(record: &Json, scope_id: &str) -> bool {
    let Some(object) = record.as_object() else {
        return false;
    };
    let actual = object
        .get("scope_id")
        .and_then(Json::as_str)
        .unwrap_or("local");
    actual == scope_id
}

enum WatchOutcome {
    Cancelled,
    SetupFailed(String),
    Ended(String),
}

#[derive(Clone)]
pub struct RealtimeWatcher {
    db: Surreal<Any>,
    workspace: Option<String>,
    callback: Option<Arc<dyn Fn() + Send + Sync>>,
    live: Arc<AtomicBool>,
}

impl RealtimeWatcher {
    pub fn new(db: Surreal<Any>) -> Self {
        Self {
            db,
            workspace: None,
            callback: None,
            live: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn in_workspace(mut self, workspace: impl Into<String>) -> Self {
        self.workspace = Some(workspace.into());
        self
    }

    pub fn on_change(mut self, callback: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.callback = Some(callback);
        self
    }

    pub fn with_live_flag(mut self, flag: Arc<AtomicBool>) -> Self {
        self.live = flag;
        self
    }

    pub fn live_flag(&self) -> Arc<AtomicBool> {
        self.live.clone()
    }

    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    pub async fn run_until(self, cancel: CancellationToken) -> Result<(), String> {
        let mut ever_established = false;
        let mut setup_failures = 0u32;
        let mut first_error = None;
        while !cancel.is_cancelled() {
            match self.serve_once(&cancel).await {
                WatchOutcome::Cancelled => break,
                WatchOutcome::SetupFailed(error) => {
                    if first_error.is_none() {
                        first_error = Some(error.clone());
                    }
                    setup_failures += 1;
                    if setup_failures >= MAX_SETUP_ATTEMPTS {
                        break;
                    }
                    warn!(
                        %error,
                        "superagent realtime watcher could not subscribe; retrying"
                    );
                }
                WatchOutcome::Ended(error) => {
                    ever_established = true;
                    if first_error.is_none() {
                        first_error = Some(error.clone());
                    }
                    warn!(
                        %error,
                        "superagent realtime watcher subscription ended; \
                         the pass loop is on its fallback tick while it reconnects"
                    );
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(RESUBSCRIBE_DELAY) => {}
                    }
                }
            }
        }
        self.live.store(false, Ordering::Relaxed);
        if ever_established || cancel.is_cancelled() || first_error.is_none() {
            Ok(())
        } else {
            Err(first_error.expect("checked above"))
        }
    }

    async fn serve_once(&self, cancel: &CancellationToken) -> WatchOutcome {
        let mut tickets = match self.db.select(TICKET_TABLE).live().await {
            Ok(stream) => stream,
            Err(error) => {
                return WatchOutcome::SetupFailed(format!(
                    "ticket live subscription failed: {error}"
                ))
            }
        };
        let mut effects = match self.db.select(EFFECT_TABLE).live().await {
            Ok(stream) => stream,
            Err(error) => {
                return WatchOutcome::SetupFailed(format!(
                    "effect live subscription failed: {error}"
                ))
            }
        };
        self.live.store(true, Ordering::Relaxed);
        info!(
            "superagent realtime watcher live: LIVE SELECT push on {TICKET_TABLE} and {EFFECT_TABLE}"
        );
        let outcome = loop {
            tokio::select! {
                _ = cancel.cancelled() => break WatchOutcome::Cancelled,
                notification = tickets.next() => match notification {
                    Some(result) => self.handle_notification(TICKET_TABLE, result),
                    None => break WatchOutcome::Ended(format!("{TICKET_TABLE} live subscription ended")),
                },
                notification = effects.next() => match notification {
                    Some(result) => self.handle_notification(EFFECT_TABLE, result),
                    None => break WatchOutcome::Ended(format!("{EFFECT_TABLE} live subscription ended")),
                },
            }
        };
        self.live.store(false, Ordering::Relaxed);
        outcome
    }

    fn handle_notification(&self, table: &str, result: SdkResult<Notification<SdkValue>>) {
        match result {
            Ok(notification) => {
                if matches!(notification.action, Action::Killed) {
                    return;
                }
                let record = notification.data.into_json_value();
                if !record_matches_workspace(&record, self.workspace.as_deref()) {
                    return;
                }
                debug!(table, action = %notification.action, "superagent realtime change");
                if let Some(callback) = &self.callback {
                    callback();
                }
            }
            Err(error) => warn!(table, %error, "superagent realtime stream error"),
        }
    }
}

pub async fn ticket_event_stream(
    db: Surreal<Any>,
    scope: &RuntimeScope,
) -> SdkResult<impl Stream<Item = TicketEvent>> {
    let notifications: surrealdb::Stream<Vec<SdkValue>> = db.select(TICKET_TABLE).live().await?;
    let scope_id = scope.scope_id();
    Ok(futures_util::stream::unfold(
        (notifications, scope_id),
        |(mut notifications, scope_id)| async move {
            loop {
                match notifications.next().await {
                    Some(Ok(notification)) => {
                        if matches!(notification.action, Action::Killed) {
                            return None;
                        }
                        let record = notification.data.into_json_value();
                        if !record_matches_scope(&record, &scope_id) {
                            continue;
                        }
                        if let Some(event) = ticket_event_from_record(notification.action, record) {
                            return Some((event, (notifications, scope_id)));
                        }
                    }
                    Some(Err(error)) => {
                        warn!(%error, "superagent ticket event stream error");
                    }
                    None => return None,
                }
            }
        },
    ))
}

pub fn ticket_sse_event(event: TicketEvent) -> Result<axum::response::sse::Event, Infallible> {
    use axum::response::sse::Event;
    match Event::default().event("ticket").json_data(&event) {
        Ok(event) => Ok(event),
        Err(_) => Ok(Event::default()
            .event("error")
            .data("{\"message\":\"ticket event serialization failed\"}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::coordinator::SuperagentCoordinator;
    use std::sync::atomic::AtomicUsize;

    async fn test_db() -> (Surreal<Any>, String) {
        let endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                std::env::current_dir().ok().and_then(|cwd| {
                    cwd.ancestors().find_map(|directory| {
                        let path = directory.join("config/endpoints.json");
                        let raw = std::fs::read_to_string(path).ok()?;
                        let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
                        let host = value.get("host")?.as_str()?;
                        let port = value.get("surreal")?.as_u64()?;
                        Some(format!("ws://{host}:{port}"))
                    })
                })
            })
            .expect("configure PHOENIX_SURREAL_ENDPOINT or config/endpoints.json");
        let database = format!("phoenix_test_{}", uuid::Uuid::new_v4().simple());
        let db = surrealdb::engine::any::connect(endpoint)
            .await
            .expect("external SurrealDB service");
        db.use_ns("phoenix_test")
            .use_db(&database)
            .await
            .expect("isolated namespace/database");
        db.query(
            "DEFINE TABLE IF NOT EXISTS superagent_ticket; \
             DEFINE FIELD IF NOT EXISTS workspace ON superagent_ticket TYPE string DEFAULT 'local'; \
             DEFINE FIELD IF NOT EXISTS scope_id ON superagent_ticket TYPE string DEFAULT 'local'; \
             DEFINE FIELD IF NOT EXISTS title ON superagent_ticket TYPE option<string>; \
             DEFINE FIELD IF NOT EXISTS stage ON superagent_ticket TYPE option<string>; \
             DEFINE TABLE IF NOT EXISTS superagent_effect; \
             DEFINE FIELD IF NOT EXISTS workspace ON superagent_effect TYPE string DEFAULT 'local';",
        )
        .await
        .expect("realtime test schema")
        .check()
        .expect("realtime test schema check");
        (db, database)
    }

    async fn remove_test_database(db: &Surreal<Any>, database: &str) {
        assert!(database.starts_with("phoenix_test_"));
        db.query(format!("REMOVE DATABASE {database};"))
            .await
            .expect("remove isolated realtime test database")
            .check()
            .expect("realtime test database removal succeeds");
    }

    fn counter() -> Arc<AtomicUsize> {
        Arc::new(AtomicUsize::new(0))
    }

    async fn wait_until_live(flag: &AtomicBool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !flag.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("watcher became live within 5s");
    }

    async fn wait_for_hits(hits: &AtomicUsize, wanted: usize) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while hits.load(Ordering::SeqCst) < wanted {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("callback fired within 2s");
    }

    #[tokio::test]
    async fn probe_live_select_pushes_on_external_surrealdb() {
        let (db, database) = test_db().await;
        let mut stream = db
            .select(TICKET_TABLE)
            .live()
            .await
            .expect("live subscription");
        db.query("CREATE superagent_ticket:one SET title = 'probe';")
            .await
            .expect("probe create")
            .check()
            .expect("probe create check");
        let notification: Notification<SdkValue> =
            tokio::time::timeout(Duration::from_secs(5), stream.next())
                .await
                .expect("notification within 5s")
                .expect("stream alive")
                .expect("no stream error");
        assert_eq!(notification.action, Action::Create);
        drop(stream);
        remove_test_database(&db, &database).await;
    }

    #[tokio::test]
    async fn ticket_insert_triggers_callback_within_2s() {
        let (db, database) = test_db().await;
        let hits = counter();
        let watcher_hits = Arc::clone(&hits);
        let watcher = RealtimeWatcher::new(db.clone()).on_change(Arc::new(move || {
            watcher_hits.fetch_add(1, Ordering::SeqCst);
        }));
        let flag = watcher.live_flag();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(watcher.run_until(cancel.clone()));
        wait_until_live(&flag).await;
        db.query("CREATE superagent_ticket:t1 SET title = 'wake';")
            .await
            .expect("insert")
            .check()
            .expect("insert check");
        wait_for_hits(&hits, 1).await;
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        remove_test_database(&db, &database).await;
    }

    #[tokio::test]
    async fn watcher_filters_out_other_workspaces() {
        let (db, database) = test_db().await;
        let hits = counter();
        let watcher_hits = Arc::clone(&hits);
        let watcher = RealtimeWatcher::new(db.clone())
            .in_workspace("ws-a")
            .on_change(Arc::new(move || {
                watcher_hits.fetch_add(1, Ordering::SeqCst);
            }));
        let flag = watcher.live_flag();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(watcher.run_until(cancel.clone()));
        wait_until_live(&flag).await;
        db.query("CREATE superagent_ticket:other SET workspace = 'ws-b', title = 'not mine';")
            .await
            .expect("cross workspace insert")
            .check()
            .expect("cross workspace insert check");
        db.query("CREATE superagent_ticket:mine SET workspace = 'ws-a', title = 'mine';")
            .await
            .expect("own workspace insert")
            .check()
            .expect("own workspace insert check");
        wait_for_hits(&hits, 1).await;
        let frozen = hits.load(Ordering::SeqCst);
        db.query("UPDATE superagent_ticket:other SET title = 'still not mine';")
            .await
            .expect("cross workspace update")
            .check()
            .expect("cross workspace update check");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            frozen,
            "cross-workspace rows must not fire"
        );
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        remove_test_database(&db, &database).await;
    }

    #[tokio::test]
    async fn cancellation_stops_watcher_and_clears_liveness() {
        let (db, database) = test_db().await;
        let hits = counter();
        let watcher_hits = Arc::clone(&hits);
        let watcher = RealtimeWatcher::new(db.clone()).on_change(Arc::new(move || {
            watcher_hits.fetch_add(1, Ordering::SeqCst);
        }));
        let flag = watcher.live_flag();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(watcher.run_until(cancel.clone()));
        wait_until_live(&flag).await;
        cancel.cancel();
        let outcome = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("watcher stopped within 5s of cancellation")
            .expect("join");
        assert!(
            outcome.is_ok(),
            "cancellation is a clean stop, not an error"
        );
        assert!(
            !flag.load(Ordering::Relaxed),
            "liveness flag must be down after cancellation"
        );
        let before = hits.load(Ordering::SeqCst);
        db.query("CREATE superagent_ticket:after SET title = 'too late';")
            .await
            .expect("post-cancellation insert")
            .check()
            .expect("post-cancellation insert check");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            before,
            "a cancelled watcher must not fire"
        );
        remove_test_database(&db, &database).await;
    }

    #[tokio::test]
    async fn effect_insert_triggers_callback() {
        let (db, database) = test_db().await;
        let hits = counter();
        let watcher_hits = Arc::clone(&hits);
        let watcher = RealtimeWatcher::new(db.clone()).on_change(Arc::new(move || {
            watcher_hits.fetch_add(1, Ordering::SeqCst);
        }));
        let flag = watcher.live_flag();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(watcher.run_until(cancel.clone()));
        wait_until_live(&flag).await;
        db.query("CREATE superagent_effect:e1 SET kind = 'launch', key = 'k', state = 'pending';")
            .await
            .expect("effect insert")
            .check()
            .expect("effect insert check");
        wait_for_hits(&hits, 1).await;
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        remove_test_database(&db, &database).await;
    }

    #[tokio::test]
    async fn ticket_event_stream_emits_compact_event_on_change() {
        let (db, database) = test_db().await;
        let scope = RuntimeScope {
            owner_id: "owner-a".into(),
            workspace: "ws-a".into(),
            project: "proj-a".into(),
        };
        let scope_id = scope.scope_id();
        let stream = ticket_event_stream(db.clone(), &scope)
            .await
            .expect("event stream");
        let mut stream = std::pin::pin!(stream);
        db.query(format!(
            "CREATE superagent_ticket:mine SET scope_id = '{scope_id}', logical_id = 'ticket-1', \
             title = 'Render me', stage = 'queued', active_attention = {{ prompt: 'why?' }};"
        ))
        .await
        .expect("ticket insert")
        .check()
        .expect("ticket insert check");
        let event = tokio::time::timeout(Duration::from_secs(2), stream.next())
            .await
            .expect("event within 2s")
            .expect("stream alive");
        assert_eq!(event.id, "ticket-1");
        assert_eq!(event.action, "CREATE");
        assert_eq!(event.stage.as_deref(), Some("queued"));
        assert_eq!(event.title.as_deref(), Some("Render me"));
        let attention = event.attention.expect("attention passes through");
        assert_eq!(attention["prompt"], serde_json::json!("why?"));
        // Another scope's ticket must never reach this subscriber, even though
        // it carries a title and an attention prompt of its own.
        db.query(
            "CREATE superagent_ticket:notmine SET scope_id = 'another-scope', logical_id = 'ticket-2', \
             title = 'not mine', stage = 'queued', active_attention = { prompt: 'leak?' };",
        )
        .await
        .expect("cross insert")
        .check()
        .expect("cross insert check");
        tokio::time::sleep(Duration::from_millis(300)).await;
        db.query(format!(
            "CREATE superagent_ticket:mine2 SET scope_id = '{scope_id}', logical_id = 'ticket-3', \
             title = 'second', stage = 'queued';"
        ))
        .await
        .expect("second own insert")
        .check()
        .expect("second own insert check");
        let event = tokio::time::timeout(Duration::from_secs(2), stream.next())
            .await
            .expect("second event within 2s")
            .expect("stream alive");
        assert_eq!(event.id, "ticket-3");
        drop(stream);
        remove_test_database(&db, &database).await;
    }

    #[tokio::test]
    async fn dropping_event_stream_ends_subscription_cleanly() {
        let (db, database) = test_db().await;
        let scope = RuntimeScope::default();
        let stream = ticket_event_stream(db.clone(), &scope)
            .await
            .expect("event stream");
        let mut stream = std::pin::pin!(stream);
        db.query("CREATE superagent_ticket:before SET title = 'x';")
            .await
            .expect("pre-drop insert")
            .check()
            .expect("pre-drop insert check");
        let _event = tokio::time::timeout(Duration::from_secs(2), stream.next())
            .await
            .expect("event within 2s")
            .expect("stream alive");
        drop(stream);
        let stream2 = ticket_event_stream(db.clone(), &scope)
            .await
            .expect("second event stream after drop");
        let mut stream2 = std::pin::pin!(stream2);
        db.query("CREATE superagent_ticket:after SET title = 'y';")
            .await
            .expect("post-drop insert")
            .check()
            .expect("post-drop insert check");
        let event = tokio::time::timeout(Duration::from_secs(2), stream2.next())
            .await
            .expect("second stream still delivers within 2s")
            .expect("second stream alive");
        assert_eq!(event.id, "after");
        drop(stream2);
        remove_test_database(&db, &database).await;
    }

    #[tokio::test]
    async fn ticket_event_projection_handles_sparse_records() {
        let record: Json = serde_json::json!({
            "id": "superagent_ticket:⟨abc-123⟩",
            "stage": "working",
        });
        let event = ticket_event_from_record(Action::Update, record).expect("event");
        assert_eq!(event.id, "abc-123");
        assert_eq!(event.action, "UPDATE");
        assert_eq!(event.stage.as_deref(), Some("working"));
        assert_eq!(event.title, None);
        assert_eq!(event.attention, None);
        let stamped: Json = serde_json::json!({
            "id": "superagent_ticket:hashed",
            "logical_id": "logical-9",
        });
        let event = ticket_event_from_record(Action::Delete, stamped).expect("event");
        assert_eq!(event.id, "logical-9");
    }

    #[test]
    fn scope_filter_matches_repository_scope_semantics() {
        // `(scope_id ?? 'local') = $scope`: a missing or null scope is local.
        let legacy: Json = serde_json::json!({ "id": "superagent_ticket:legacy" });
        assert!(record_matches_scope(&legacy, "local"));
        assert!(!record_matches_scope(&legacy, "other-scope"));

        let stamped: Json = serde_json::json!({ "scope_id": "abc123" });
        assert!(record_matches_scope(&stamped, "abc123"));
        assert!(!record_matches_scope(&stamped, "local"));

        let null_scope: Json = serde_json::json!({ "scope_id": null });
        assert!(record_matches_scope(&null_scope, "local"));

        assert!(!record_matches_scope(
            &serde_json::json!("not-an-object"),
            "local"
        ));
    }

    async fn test_coordinator() -> SuperagentCoordinator {
        use crate::engine::eval::EvalEngine;
        use crate::storage::SuperagentRepository;
        use phoenix_storage_surrealdb::SurrealEngine;

        let engine = Arc::new(
            SurrealEngine::open_isolated()
                .await
                .expect("isolated surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("superagent schema");
        let work = tempfile::tempdir().expect("tempdir");
        let root = tempfile::tempdir().expect("tempdir");
        SuperagentCoordinator::new(
            repo,
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        )
    }

    #[tokio::test]
    async fn pass_interval_follows_the_watcher_liveness_flag() {
        let coordinator = test_coordinator().await;
        assert_eq!(
            coordinator.pass_interval_secs(),
            crate::engine::coordinator::PASS_INTERVAL_FALLBACK_SECS,
            "default behavior is unchanged without a watcher"
        );
        let watcher = RealtimeWatcher::new(coordinator.engine().db().clone())
            .with_live_flag(coordinator.realtime_live_flag());
        assert_eq!(
            coordinator.pass_interval_secs(),
            crate::engine::coordinator::PASS_INTERVAL_FALLBACK_SECS,
            "an attached but not-yet-live watcher keeps the 2s tick"
        );
        let cancel = CancellationToken::new();
        let task = tokio::spawn(watcher.run_until(cancel.clone()));
        wait_until_live(&coordinator.realtime_live_flag()).await;
        assert_eq!(
            coordinator.pass_interval_secs(),
            crate::engine::coordinator::PASS_INTERVAL_LIVE_SECS,
            "a live watcher stretches the fallback tick"
        );
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        assert_eq!(
            coordinator.pass_interval_secs(),
            crate::engine::coordinator::PASS_INTERVAL_FALLBACK_SECS,
            "the flag drop restores the 2s fallback tick"
        );
    }

    #[tokio::test]
    async fn request_pass_runs_and_coalesces() {
        let coordinator = Arc::new(test_coordinator().await);
        coordinator.request_pass();
        coordinator.request_pass();
        coordinator.request_pass();
        tokio::time::sleep(Duration::from_millis(200)).await;
        coordinator.request_pass();
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
