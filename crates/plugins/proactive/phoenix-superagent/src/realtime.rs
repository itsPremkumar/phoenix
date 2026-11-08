//! Realtime push for the superagent pass loop and panel (plan §4 Plays 2-3,
//! the U3 phase).
//!
//! # Live vs changefeed (the design gate, proven empirically)
//!
//! `LIVE SELECT` push works **in-process on the embedded engines** this
//! workspace runs (`kv-mem` and `kv-surrealkv` both implement the engine
//! API's `subscribe_live`, and the SDK's own `tests/api_integration/live.rs`
//! exercises both). The probe test
//! `realtime::tests::probe_live_select_pushes_on_embedded_mem` proves it
//! against an in-process engine: a subscription opened before a write
//! receives the row's notification without any polling. The `SHOW CHANGES`
//! changefeed fallback was therefore **not** built.
//!
//! # Why the workspace filter is applied in the watcher, not in SurrealQL
//!
//! The SDK's public live-query API (`Surreal::select(..).live()`) generates a
//! fixed `LIVE SELECT * FROM <table>`: it accepts no `WHERE` clause and no
//! projection. A raw `db.query("LIVE SELECT ... WHERE workspace = $w")` does
//! register the query with the datastore, but the notification receiver is
//! wired by `subscribe_live`, which is crate-private in `surrealdb-4.0.0` —
//! there is no public path from a hand-written LIVE SELECT to a notification
//! stream. Scoping is therefore done the only public-API way: subscribe to
//! the whole table, deserialize each notification's record, and drop records
//! whose `workspace` field (the repository stamps it on every row, see
//! `SuperagentRepository::scoped_record`) does not match the watcher's
//! workspace. Records without a `workspace` field are treated as the legacy
//! `'local'` scope, matching the schema's `DEFAULT 'local'`.
//!
//! The same limitation applies to the projection: `LIVE SELECT *` delivers
//! whole records, and the compact panel event is projected at emission
//! ([`TicketEvent`]) instead of in SurrealQL. SurrealQL otherwise stays out
//! of this module by design — the only statements it holds are the test
//! schema's `DEFINE`s.
//!
//! # Wiring (the two activation edits, applied by the orchestrator)
//!
//! The pass loop keeps `SuperagentCoordinator::run_pass_cycle` but reads
//! `SuperagentCoordinator::pass_interval_secs` for its tick (2s fallback,
//! 30s while a watcher is live), and the watcher's callback triggers
//! `SuperagentCoordinator::request_pass` — the same pass, pushed.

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

/// The ticket table the watcher and the panel SSE stream subscribe to
/// (`storage/schema.rs` §5; carries `workspace`, `stage`, `title` and
/// `active_attention`).
pub const TICKET_TABLE: &str = "superagent_ticket";

/// How long a dead subscription waits before resubscribing. A watcher that
/// had a working subscription retries forever; while it reconnects the
/// liveness flag is down, so the pass loop is back on its 2s fallback tick.
const RESUBSCRIBE_DELAY: Duration = Duration::from_secs(1);

/// How many consecutive *initial* subscription failures a watcher tolerates
/// before it gives up and reports the error to its host (which falls back to
/// the 2s poll). A table that never appears (schema disabled) should fail
/// loudly once instead of warning forever.
const MAX_SETUP_ATTEMPTS: u32 = 3;

/// The compact ticket-state delta the panel's SSE surface emits (plan §4
/// Play 2: "the panel updates the instant a ticket changes"). Exactly the
/// fields the panel renders — id / stage / title / attention — plus the
/// triggering action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TicketEvent {
    /// The ticket's logical id (the record's `logical_id` when stamped, else
    /// the physical record key).
    pub id: String,
    /// The live-query action that caused the event (`CREATE`/`UPDATE`/`DELETE`).
    pub action: String,
    /// The stored stage string (snake_case), when the record carries one.
    #[serde(default)]
    pub stage: Option<String>,
    /// The ticket title, when the record carries one.
    #[serde(default)]
    pub title: Option<String>,
    /// The `active_attention` object, when present (a non-null JSON value).
    #[serde(default)]
    pub attention: Option<Json>,
}

/// Project one live notification's record into the compact panel event.
/// `None` for records that are not objects (a malformed notification is
/// dropped, never surfaced to the panel).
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

/// The ticket's logical id from a live record: the stamped `logical_id` field
/// when present (the scoped repository always stamps it), else the physical
/// record key with the engine's stringification (`table:key`, `⟨⟩`/backtick
/// escaping) stripped — the same decode `recall.rs` performs.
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

/// Whether a live record belongs to `wanted_workspace`. Absent `workspace`
/// fields are the legacy `'local'` scope (the schema default and the
/// repository's compatibility scope). `None` watches every workspace.
fn record_matches_workspace(record: &Json, wanted_workspace: Option<&str>) -> bool {
    let Some(wanted) = wanted_workspace else {
        return true;
    };
    let Some(object) = record.as_object() else {
        // Not a record object: the workspace filter cannot vouch for it, so
        // a scoped watcher drops it (an unscoped watcher keeps it).
        return false;
    };
    let actual = object
        .get("workspace")
        .and_then(Json::as_str)
        .unwrap_or("local");
    actual == wanted
}

/// How one serve round of [`RealtimeWatcher::run_until`] ended.
enum WatchOutcome {
    /// Cancellation fired — the clean stop.
    Cancelled,
    /// The subscriptions could not be established (engine down, table
    /// missing). Nothing was ever delivered.
    SetupFailed(String),
    /// The subscriptions were established and then a stream ended (the
    /// datastore killed the live query). Reconnectable.
    Ended(String),
}

/// A push-driven watcher over the superagent's hot tables (plan §4 Play 3:
/// "the runtime wakes when work exists"). Subscribes to `superagent_ticket`
/// and `superagent_effect` with LIVE SELECT, filters to the configured
/// workspace, and invokes the caller's callback on every matching change.
///
/// # Callback contract
///
/// The callback runs on the watcher's task (a tokio task — the callback may
/// spawn async work, which is exactly what the coordinator's
/// `request_pass` does). A panic in the callback aborts the watcher task;
/// the activation loop's fallback tick is unaffected.
///
/// # Cancellation
///
/// [`RealtimeWatcher::run_until`] returns as soon as the cancellation token
/// fires; dropping the live streams on the way out is what ends the live
/// queries (the SDK kills them in its stream `Drop`), so no subscription
/// outlives the watcher.
#[derive(Clone)]
pub struct RealtimeWatcher {
    db: Surreal<Any>,
    workspace: Option<String>,
    callback: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Flipped while the subscriptions are healthy; the activation loop reads
    /// it through `SuperagentCoordinator::pass_interval_secs`. Replaced by
    /// [`RealtimeWatcher::with_live_flag`] so the coordinator's flag and the
    /// watcher's are one cell.
    live: Arc<AtomicBool>,
}

impl RealtimeWatcher {
    /// Watch the hot tables over `db` (the shared engine's handle — a
    /// share-session clone; the datastore itself lives behind the engine's
    /// `Arc`).
    pub fn new(db: Surreal<Any>) -> Self {
        Self {
            db,
            workspace: None,
            callback: None,
            live: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Scope the watcher to one workspace's rows (see the module docs for why
    /// the filter runs in the watcher). Legacy `'local'` rows count as
    /// unscoped.
    pub fn in_workspace(mut self, workspace: impl Into<String>) -> Self {
        self.workspace = Some(workspace.into());
        self
    }

    /// Invoke `callback` on every matching change.
    pub fn on_change(mut self, callback: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.callback = Some(callback);
        self
    }

    /// Use `flag` as this watcher's liveness cell (the wiring passes the
    /// coordinator's flag so the pass loop and the watcher share one bit).
    pub fn with_live_flag(mut self, flag: Arc<AtomicBool>) -> Self {
        self.live = flag;
        self
    }

    /// The liveness cell this watcher flips.
    pub fn live_flag(&self) -> Arc<AtomicBool> {
        self.live.clone()
    }

    /// Whether the subscriptions are healthy right now.
    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    /// Drive the subscriptions until `cancel` fires. Returns `Err` when the
    /// subscriptions could not be established at all (after
    /// [`MAX_SETUP_ATTEMPTS`] attempts, and only then — a cancellation or a
    /// reconnectable drop of an established subscription is a clean stop).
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

    /// One serve round: subscribe to both tables, dispatch notifications and
    /// invoke the callback until cancellation or a stream ends. The liveness
    /// flag is up exactly while the subscriptions are established.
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

    /// Dispatch one notification: filter to the workspace, then fire the
    /// callback. Stream errors are logged and never end the serve round (the
    /// engines deliver per-notification errors for broken projections, which
    /// must not turn a healthy subscription into a reconnect loop).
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

/// The per-connection ticket event stream behind the panel's SSE route
/// (plan §4 Play 2). One LIVE SELECT subscription per client; the stream
/// ends when the subscription dies — which drops the SSE body, closes the
/// connection (EventSource reconnects), and kills the live query in the
/// SDK stream's `Drop` — so a client disconnect cannot leak a subscription.
pub async fn ticket_event_stream(
    db: Surreal<Any>,
    workspace: Option<String>,
) -> SdkResult<impl Stream<Item = TicketEvent>> {
    let notifications: surrealdb::Stream<Vec<SdkValue>> = db.select(TICKET_TABLE).live().await?;
    let wanted_workspace = workspace;
    Ok(futures_util::stream::unfold(
        (notifications, wanted_workspace),
        |(mut notifications, wanted_workspace)| async move {
            loop {
                match notifications.next().await {
                    Some(Ok(notification)) => {
                        if matches!(notification.action, Action::Killed) {
                            return None;
                        }
                        let record = notification.data.into_json_value();
                        if !record_matches_workspace(&record, wanted_workspace.as_deref()) {
                            continue;
                        }
                        if let Some(event) = ticket_event_from_record(notification.action, record) {
                            return Some((event, (notifications, wanted_workspace)));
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

/// The `axum` SSE event for one [`TicketEvent`] (`event: ticket`), following
/// the workspace's SSE conventions (`phoenix-agent`'s runs surface).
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

    /// A lightweight in-process engine with the two hot tables defined. The
    /// realtime tests do not need the full platform schema — `mem://` plus
    /// the two table definitions keep them fast and isolated.
    async fn test_db() -> Surreal<Any> {
        let db = surrealdb::engine::any::connect("mem://")
            .await
            .expect("mem engine");
        db.use_ns("test").use_db("test").await.expect("ns/db");
        db.query(
            "DEFINE TABLE IF NOT EXISTS superagent_ticket; \
             DEFINE FIELD IF NOT EXISTS workspace ON superagent_ticket TYPE string DEFAULT 'local'; \
             DEFINE FIELD IF NOT EXISTS title ON superagent_ticket TYPE option<string>; \
             DEFINE FIELD IF NOT EXISTS stage ON superagent_ticket TYPE option<string>; \
             DEFINE TABLE IF NOT EXISTS superagent_effect; \
             DEFINE FIELD IF NOT EXISTS workspace ON superagent_effect TYPE string DEFAULT 'local';",
        )
        .await
        .expect("realtime test schema")
        .check()
        .expect("realtime test schema check");
        db
    }

    /// A marker count shared across the callback.
    fn counter() -> Arc<AtomicUsize> {
        Arc::new(AtomicUsize::new(0))
    }

    /// Wait for the watcher's liveness flag (the serve round sets it once
    /// both subscriptions are established). Tests write only after this, so
    /// the proof "a write pushes to the watcher" is not voided by a race.
    async fn wait_until_live(flag: &AtomicBool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !flag.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("watcher became live within 5s");
    }

    /// Wait until the counter reaches `wanted` (the push fired).
    async fn wait_for_hits(hits: &AtomicUsize, wanted: usize) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while hits.load(Ordering::SeqCst) < wanted {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("callback fired within 2s");
    }

    /// THE DESIGN GATE (see the module docs): `LIVE SELECT` push works on the
    /// embedded in-process engine — no CHANGEFEED polling fallback exists.
    /// A subscription opened before the write receives the notification
    /// without any polling; the whole proof is that the notification arrives
    /// at all.
    #[tokio::test]
    async fn probe_live_select_pushes_on_embedded_mem() {
        let db = test_db().await;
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
    }

    /// A ticket insert fires the callback within ~2s (plan §4 Play 3: pass
    /// latency drops from the 2s tick to push delivery).
    #[tokio::test]
    async fn ticket_insert_triggers_callback_within_2s() {
        let db = test_db().await;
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
    }

    /// A row from another workspace never fires the watcher's callback.
    #[tokio::test]
    async fn watcher_filters_out_other_workspaces() {
        let db = test_db().await;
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
        // A cross-workspace row lands first and must stay silent.
        db.query("CREATE superagent_ticket:other SET workspace = 'ws-b', title = 'not mine';")
            .await
            .expect("cross workspace insert")
            .check()
            .expect("cross workspace insert check");
        // The matching row arrives and fires once.
        db.query("CREATE superagent_ticket:mine SET workspace = 'ws-a', title = 'mine';")
            .await
            .expect("own workspace insert")
            .check()
            .expect("own workspace insert check");
        wait_for_hits(&hits, 1).await;
        // Cross-workspace traffic never fires again: freeze the counter and
        // confirm it stays frozen.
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
    }

    /// Cancellation stops the watcher promptly and takes the liveness flag
    /// down with it; the callback never fires again afterwards.
    #[tokio::test]
    async fn cancellation_stops_watcher_and_clears_liveness() {
        let db = test_db().await;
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
    }

    /// An effect-row change fires the callback too (the pass loop wakes on
    /// the durable queue, plan §4 Play 3).
    #[tokio::test]
    async fn effect_insert_triggers_callback() {
        let db = test_db().await;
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
    }

    /// The event stream emits the compact panel event (id/stage/title/
    /// attention) when a ticket row changes, scoped to the workspace.
    #[tokio::test]
    async fn ticket_event_stream_emits_compact_event_on_change() {
        let db = test_db().await;
        let stream = ticket_event_stream(db.clone(), Some("ws-a".into()))
            .await
            .expect("event stream");
        let mut stream = std::pin::pin!(stream);
        db.query(
            "CREATE superagent_ticket:mine SET workspace = 'ws-a', logical_id = 'ticket-1', \
             title = 'Render me', stage = 'queued', active_attention = { prompt: 'why?' };",
        )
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
        // A cross-workspace row does not surface.
        db.query("CREATE superagent_ticket:notmine SET workspace = 'ws-b', logical_id = 'ticket-2', title = 'x', stage = 'queued';")
            .await
            .expect("cross insert")
            .check()
            .expect("cross insert check");
        tokio::time::sleep(Duration::from_millis(300)).await;
        // The stream is still healthy and delivers the next matching row.
        db.query("CREATE superagent_ticket:mine2 SET workspace = 'ws-a', logical_id = 'ticket-3', title = 'second', stage = 'queued';")
            .await
            .expect("second own insert")
            .check()
            .expect("second own insert check");
        let event = tokio::time::timeout(Duration::from_secs(2), stream.next())
            .await
            .expect("second event within 2s")
            .expect("stream alive");
        assert_eq!(event.id, "ticket-3");
    }

    /// Dropping the event stream (what a client disconnect does to the SSE
    /// body) ends the subscription instead of leaking it: the drop completes
    /// and the engine stays usable for the next client.
    #[tokio::test]
    async fn dropping_event_stream_ends_subscription_cleanly() {
        let db = test_db().await;
        let stream = ticket_event_stream(db.clone(), None)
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
        // The disconnect: drop the stream. The SDK kills the live query in
        // its `Drop`; the datastore must remain usable for the next client.
        drop(stream);
        let stream2 = ticket_event_stream(db.clone(), None)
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
    }

    /// The compact projection: a record without optional fields produces an
    /// event with absent optionals, and the logical id decode falls back to
    /// the record key.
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

    /// A minimal coordinator over the shared in-memory engine, for the
    /// pass-loop wiring tests below (the realtime behavior never touches the
    /// worktree, so plain temp directories suffice).
    async fn test_coordinator() -> SuperagentCoordinator {
        use crate::engine::eval::EvalEngine;
        use crate::storage::SuperagentRepository;
        use phoenix_storage_surrealdb::SurrealEngine;

        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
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

    /// The pass-loop interval follows the watcher liveness flag: 2s by
    /// default (unchanged behavior with no watcher), 30s while a watcher is
    /// live, and back to 2s once it stops — the flag drop is what turns the
    /// tick back into the safety net.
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

    /// The push wakeup path: a burst of notifications coalesces into the
    /// pass, and the guard clears so later wakeups run again (smoke — the
    /// coordinator has no wired queue here, so a pass is a fast no-op).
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
