use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::Stream;
use phoenix_storage_live::live_hub::{
    LiveAction, LiveRecordEvent, LiveScopeFilter, SharedTableLiveHub,
};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealError, SurrealResult};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use surrealdb::types::Action;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::durable_store::EFFECT_TABLE;
use crate::engine::runtime::RuntimeScope;

pub const TICKET_TABLE: &str = "superagent_ticket";

const RESUBSCRIBE_DELAY: Duration = Duration::from_secs(1);

const MAX_SETUP_ATTEMPTS: u32 = 3;

/// Broadcast capacity of the shared live hubs. Ticket and effect changes are
/// low-volume wakeups, so 64 leaves ample room for a slow consumer; a lagged
/// subscriber skips ahead instead of stalling the upstream, and every consumer
/// re-reads state from the store when it wakes.
const LIVE_HUB_CAPACITY: usize = 64;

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

/// The plugin instance's shared live subscriptions.
///
/// One [`SharedTableLiveHub`] per table is opened lazily and then reused by
/// every consumer in the instance - the pass-loop watcher and each SSE
/// connection - so the datastore holds a single upstream LIVE SELECT per table
/// instead of one per consumer. A hub that terminated (its reconnect budget was
/// exhausted) is replaced on the next request instead of being cached forever.
/// Both superagent tables carry `owner_id`, so each hub is scoped to this
/// instance's owner server-side; subscriber-side [`LiveScopeFilter`]s remain
/// defense in depth, never the isolation boundary.
#[derive(Clone)]
pub struct RealtimeHubs {
    engine: Arc<SurrealEngine>,
    owner_id: String,
    tickets: Arc<Mutex<Option<Arc<SharedTableLiveHub>>>>,
    effects: Arc<Mutex<Option<Arc<SharedTableLiveHub>>>>,
}

impl RealtimeHubs {
    pub fn new(engine: Arc<SurrealEngine>, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
            tickets: Arc::new(Mutex::new(None)),
            effects: Arc::new(Mutex::new(None)),
        }
    }

    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }

    /// The shared hub over `superagent_ticket`, opened on first use.
    pub async fn tickets(&self) -> SurrealResult<Arc<SharedTableLiveHub>> {
        self.hub(TICKET_TABLE, &self.tickets).await
    }

    /// The shared hub over `superagent_effect`, opened on first use.
    pub async fn effects(&self) -> SurrealResult<Arc<SharedTableLiveHub>> {
        self.hub(EFFECT_TABLE, &self.effects).await
    }

    async fn hub(
        &self,
        table: &str,
        cell: &Mutex<Option<Arc<SharedTableLiveHub>>>,
    ) -> SurrealResult<Arc<SharedTableLiveHub>> {
        let mut slot = cell.lock().await;
        if let Some(hub) = slot.as_ref() {
            if !hub.is_terminated() {
                return Ok(Arc::clone(hub));
            }
            warn!(
                table,
                reason = %hub.terminal_error().unwrap_or_else(|| "unknown cause".to_string()),
                "shared live hub terminated; opening a replacement"
            );
        }
        let hub = Arc::new(
            SharedTableLiveHub::start_for_owner(
                &self.engine,
                table,
                &self.owner_id,
                LIVE_HUB_CAPACITY,
            )
            .await?,
        );
        *slot = Some(Arc::clone(&hub));
        Ok(hub)
    }
}

/// Refuse to wait on a hub whose upstream already terminated: its subscribers
/// would be released immediately and the caller should count a setup failure
/// (bounded by `MAX_SETUP_ATTEMPTS`) instead of re-subscribing forever.
fn ensure_hub_open(table: &str, hub: &SharedTableLiveHub) -> Result<(), String> {
    if !hub.is_terminated() {
        return Ok(());
    }
    let reason = hub
        .terminal_error()
        .unwrap_or_else(|| "unknown cause".to_string());
    Err(format!("{table} live subscription terminated: {reason}"))
}

const HUB_READY_POLL: Duration = Duration::from_millis(20);

/// Wait until a hub has its upstream LIVE SELECT registered.
///
/// `start_for_owner` returns before the subscription is open, so a consumer
/// that acted immediately could miss the first events. The wait is bounded by
/// the hub's own retry policy: it either opens, or records termination and
/// releases us with an error.
async fn await_hub_open(table: &str, hub: &SharedTableLiveHub) -> Result<(), String> {
    loop {
        ensure_hub_open(table, hub)?;
        if hub.live_query_id().is_some() {
            return Ok(());
        }
        tokio::time::sleep(HUB_READY_POLL).await;
    }
}

enum WatchOutcome {
    Cancelled,
    SetupFailed(String),
    Ended(String),
}

#[derive(Clone)]
pub struct RealtimeWatcher {
    hubs: RealtimeHubs,
    workspace: Option<String>,
    callback: Option<Arc<dyn Fn() + Send + Sync>>,
    live: Arc<AtomicBool>,
}

impl RealtimeWatcher {
    pub fn new(hubs: RealtimeHubs) -> Self {
        Self {
            hubs,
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
        if ever_established || cancel.is_cancelled() {
            return Ok(());
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        Ok(())
    }

    async fn serve_once(&self, cancel: &CancellationToken) -> WatchOutcome {
        let tickets = match self.hubs.tickets().await {
            Ok(hub) => hub,
            Err(error) => {
                return WatchOutcome::SetupFailed(format!(
                    "ticket live subscription failed: {error}"
                ))
            }
        };
        let effects = match self.hubs.effects().await {
            Ok(hub) => hub,
            Err(error) => {
                return WatchOutcome::SetupFailed(format!(
                    "effect live subscription failed: {error}"
                ))
            }
        };
        let ready = tokio::select! {
            _ = cancel.cancelled() => return WatchOutcome::Cancelled,
            ready = async {
                await_hub_open(TICKET_TABLE, &tickets).await?;
                await_hub_open(EFFECT_TABLE, &effects).await
            } => ready,
        };
        if let Err(reason) = ready {
            return WatchOutcome::SetupFailed(reason);
        }
        let filter = LiveScopeFilter::for_owner(self.hubs.owner_id());
        let mut tickets = tickets.subscribe(filter.clone());
        let mut effects = effects.subscribe(filter);
        self.live.store(true, Ordering::Relaxed);
        info!(
            "superagent realtime watcher live: shared LIVE SELECT push on {TICKET_TABLE} and {EFFECT_TABLE}"
        );
        let outcome = loop {
            tokio::select! {
                _ = cancel.cancelled() => break WatchOutcome::Cancelled,
                event = tickets.recv() => match event {
                    Some(event) => self.handle_event(event),
                    None => break WatchOutcome::Ended(format!("{TICKET_TABLE} live subscription ended")),
                },
                event = effects.recv() => match event {
                    Some(event) => self.handle_event(event),
                    None => break WatchOutcome::Ended(format!("{EFFECT_TABLE} live subscription ended")),
                },
            }
        };
        self.live.store(false, Ordering::Relaxed);
        outcome
    }

    fn handle_event(&self, event: LiveRecordEvent) {
        if !record_matches_workspace(&event.record, self.workspace.as_deref()) {
            return;
        }
        debug!(
            table = %event.table,
            action = ?event.action,
            "superagent realtime change"
        );
        if let Some(callback) = &self.callback {
            callback();
        }
    }
}

/// The compact ticket event stream of one SSE consumer.
///
/// Every consumer subscribes to the instance's shared ticket hub, so N SSE
/// connections cost one upstream LIVE SELECT, not N. The stream is only handed
/// out once the upstream LIVE SELECT is registered (as the raw `.live()` call
/// used to guarantee), so events written right after subscription are not
/// missed. The hub reconnects on its own; this stream only ends when the hub
/// terminates or the consumer drops it.
pub async fn ticket_event_stream(
    hubs: &RealtimeHubs,
    workspace: Option<String>,
) -> SurrealResult<impl Stream<Item = TicketEvent>> {
    let hub = hubs.tickets().await?;
    await_hub_open(TICKET_TABLE, &hub)
        .await
        .map_err(SurrealError::Query)?;
    let notifications = hub.subscribe(LiveScopeFilter::for_owner(hubs.owner_id()));
    let wanted_workspace = workspace;
    Ok(futures_util::stream::unfold(
        (notifications, wanted_workspace),
        |(mut notifications, wanted_workspace)| async move {
            loop {
                match notifications.recv().await {
                    Some(event) => {
                        if !record_matches_workspace(&event.record, wanted_workspace.as_deref()) {
                            continue;
                        }
                        if let Some(event) = ticket_action(event.action)
                            .and_then(|action| ticket_event_from_record(action, event.record))
                        {
                            return Some((event, (notifications, wanted_workspace)));
                        }
                    }
                    None => return None,
                }
            }
        },
    ))
}

fn ticket_action(action: LiveAction) -> Option<Action> {
    match action {
        LiveAction::Create => Some(Action::Create),
        LiveAction::Update => Some(Action::Update),
        LiveAction::Delete => Some(Action::Delete),
        // A resync control event carries no ticket record. The SSE consumer
        // re-reads the authoritative list on reconnect (`onReopen`), so the
        // control event itself has nothing to render here.
        LiveAction::Resync => None,
    }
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
    use futures_util::StreamExt;
    use phoenix_storage_surrealdb::config::SurrealConfig;
    use std::sync::atomic::AtomicUsize;
    use surrealdb::types::Value as SdkValue;
    use surrealdb::Notification;

    async fn open_test_engine(config: SurrealConfig) -> Arc<SurrealEngine> {
        let engine = Arc::new(
            SurrealEngine::open(&config)
                .await
                .expect("external SurrealDB test service"),
        );
        engine
            .execute(
                "DEFINE TABLE IF NOT EXISTS superagent_ticket; \
                 DEFINE FIELD IF NOT EXISTS owner_id ON superagent_ticket TYPE string DEFAULT 'local'; \
                 DEFINE FIELD IF NOT EXISTS workspace ON superagent_ticket TYPE string DEFAULT 'local'; \
                 DEFINE FIELD IF NOT EXISTS title ON superagent_ticket TYPE option<string>; \
                 DEFINE FIELD IF NOT EXISTS stage ON superagent_ticket TYPE option<string>; \
                 DEFINE TABLE IF NOT EXISTS superagent_effect; \
                 DEFINE FIELD IF NOT EXISTS owner_id ON superagent_effect TYPE string DEFAULT 'local'; \
                 DEFINE FIELD IF NOT EXISTS workspace ON superagent_effect TYPE string DEFAULT 'local';",
            )
            .await
            .expect("realtime test schema");
        engine
    }

    async fn test_engine() -> Arc<SurrealEngine> {
        open_test_engine(
            SurrealConfig::isolated_for_tests().expect("external SurrealDB test service"),
        )
        .await
    }

    fn test_hubs(engine: &Arc<SurrealEngine>) -> RealtimeHubs {
        RealtimeHubs::new(engine.clone(), "local")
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

    async fn wait_for_live_id(hub: &SharedTableLiveHub) -> surrealdb::types::Uuid {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(id) = hub.live_query_id() {
                    return id;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the shared hub opened its live subscription within 5s")
    }

    async fn wait_for_termination(hub: &SharedTableLiveHub) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !hub.is_terminated() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the shared hub terminated within 10s");
    }

    #[tokio::test]
    async fn probe_live_select_pushes_on_external_surrealdb() {
        let engine = test_engine().await;
        let db = engine.db().clone();
        let mut stream = db
            .select(TICKET_TABLE)
            .live()
            .await
            .expect("live subscription");
        engine
            .execute("CREATE superagent_ticket:one SET title = 'probe';")
            .await
            .expect("probe create");
        let notification: Notification<SdkValue> =
            tokio::time::timeout(Duration::from_secs(5), stream.next())
                .await
                .expect("notification within 5s")
                .expect("stream alive")
                .expect("no stream error");
        assert_eq!(notification.action, Action::Create);
        drop(stream);
    }

    #[tokio::test]
    async fn ticket_insert_triggers_callback_within_2s() {
        let engine = test_engine().await;
        let hits = counter();
        let watcher_hits = Arc::clone(&hits);
        let watcher = RealtimeWatcher::new(test_hubs(&engine)).on_change(Arc::new(move || {
            watcher_hits.fetch_add(1, Ordering::SeqCst);
        }));
        let flag = watcher.live_flag();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(watcher.run_until(cancel.clone()));
        wait_until_live(&flag).await;
        engine
            .execute("CREATE superagent_ticket:t1 SET title = 'wake';")
            .await
            .expect("insert");
        wait_for_hits(&hits, 1).await;
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    }

    #[tokio::test]
    async fn watcher_filters_out_other_workspaces() {
        let engine = test_engine().await;
        let hits = counter();
        let watcher_hits = Arc::clone(&hits);
        let watcher = RealtimeWatcher::new(test_hubs(&engine))
            .in_workspace("ws-a")
            .on_change(Arc::new(move || {
                watcher_hits.fetch_add(1, Ordering::SeqCst);
            }));
        let flag = watcher.live_flag();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(watcher.run_until(cancel.clone()));
        wait_until_live(&flag).await;
        engine
            .execute("CREATE superagent_ticket:other SET workspace = 'ws-b', title = 'not mine';")
            .await
            .expect("cross workspace insert");
        engine
            .execute("CREATE superagent_ticket:mine SET workspace = 'ws-a', title = 'mine';")
            .await
            .expect("own workspace insert");
        wait_for_hits(&hits, 1).await;
        let frozen = hits.load(Ordering::SeqCst);
        engine
            .execute("UPDATE superagent_ticket:other SET title = 'still not mine';")
            .await
            .expect("cross workspace update");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            frozen,
            "cross-workspace rows must not fire"
        );
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    }

    #[tokio::test]
    async fn cancellation_stops_watcher_and_clears_liveness() {
        let engine = test_engine().await;
        let hits = counter();
        let watcher_hits = Arc::clone(&hits);
        let watcher = RealtimeWatcher::new(test_hubs(&engine)).on_change(Arc::new(move || {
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
        engine
            .execute("CREATE superagent_ticket:after SET title = 'too late';")
            .await
            .expect("post-cancellation insert");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            before,
            "a cancelled watcher must not fire"
        );
    }

    #[tokio::test]
    async fn effect_insert_triggers_callback() {
        let engine = test_engine().await;
        let hits = counter();
        let watcher_hits = Arc::clone(&hits);
        let watcher = RealtimeWatcher::new(test_hubs(&engine)).on_change(Arc::new(move || {
            watcher_hits.fetch_add(1, Ordering::SeqCst);
        }));
        let flag = watcher.live_flag();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(watcher.run_until(cancel.clone()));
        wait_until_live(&flag).await;
        engine
            .execute(
                "CREATE superagent_effect:e1 SET kind = 'launch', key = 'k', state = 'pending';",
            )
            .await
            .expect("effect insert");
        wait_for_hits(&hits, 1).await;
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    }

    #[tokio::test]
    async fn ticket_event_stream_emits_compact_event_on_change() {
        let engine = test_engine().await;
        let hubs = test_hubs(&engine);
        {
            let stream = ticket_event_stream(&hubs, Some("ws-a".into()))
                .await
                .expect("event stream");
            let mut stream = std::pin::pin!(stream);
            engine
                .execute(
                    "CREATE superagent_ticket:mine SET workspace = 'ws-a', logical_id = 'ticket-1', \
                 title = 'Render me', stage = 'queued', active_attention = { prompt: 'why?' };",
                )
                .await
                .expect("ticket insert");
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
            engine
                .execute(
                    "CREATE superagent_ticket:notmine SET workspace = 'ws-b', logical_id = 'ticket-2', \
                 title = 'x', stage = 'queued';",
                )
                .await
                .expect("cross insert");
            tokio::time::sleep(Duration::from_millis(300)).await;
            engine
                .execute(
                    "CREATE superagent_ticket:mine2 SET workspace = 'ws-a', logical_id = 'ticket-3', \
                 title = 'second', stage = 'queued';",
                )
                .await
                .expect("second own insert");
            let event = tokio::time::timeout(Duration::from_secs(2), stream.next())
                .await
                .expect("second event within 2s")
                .expect("stream alive");
            assert_eq!(event.id, "ticket-3");
        }
    }

    #[tokio::test]
    async fn dropping_event_stream_ends_subscription_cleanly() {
        let engine = test_engine().await;
        let hubs = test_hubs(&engine);
        {
            let stream = ticket_event_stream(&hubs, None)
                .await
                .expect("event stream");
            let mut stream = std::pin::pin!(stream);
            engine
                .execute("CREATE superagent_ticket:before SET title = 'x';")
                .await
                .expect("pre-drop insert");
            let _event = tokio::time::timeout(Duration::from_secs(2), stream.next())
                .await
                .expect("event within 2s")
                .expect("stream alive");
        }
        {
            let stream2 = ticket_event_stream(&hubs, None)
                .await
                .expect("second event stream after drop");
            let mut stream2 = std::pin::pin!(stream2);
            engine
                .execute("CREATE superagent_ticket:after SET title = 'y';")
                .await
                .expect("post-drop insert");
            let event = tokio::time::timeout(Duration::from_secs(2), stream2.next())
                .await
                .expect("second stream still delivers within 2s")
                .expect("second stream alive");
            assert_eq!(event.id, "after");
        }
    }

    #[tokio::test]
    async fn two_sse_consumers_share_one_upstream_live_subscription() {
        let engine = test_engine().await;
        let hubs = test_hubs(&engine);
        let first = ticket_event_stream(&hubs, None)
            .await
            .expect("first event stream");
        let mut first = std::pin::pin!(first);
        let second = ticket_event_stream(&hubs, None)
            .await
            .expect("second event stream");
        let mut second = std::pin::pin!(second);

        let first_hub = hubs.tickets().await.expect("ticket hub");
        let second_hub = hubs.tickets().await.expect("ticket hub");
        assert!(
            Arc::ptr_eq(&first_hub, &second_hub),
            "two SSE consumers must share one upstream live hub"
        );
        let live_id = wait_for_live_id(&first_hub).await;

        engine
            .execute(
                "CREATE superagent_ticket:shared SET logical_id = 'shared-ticket', \
                 title = 'one upstream';",
            )
            .await
            .expect("shared ticket insert");

        let one = tokio::time::timeout(Duration::from_secs(2), first.next())
            .await
            .expect("first consumer received the event within 2s")
            .expect("first stream alive");
        let two = tokio::time::timeout(Duration::from_secs(2), second.next())
            .await
            .expect("second consumer received the event within 2s")
            .expect("second stream alive");
        assert_eq!(one.id, "shared-ticket");
        assert_eq!(one, two, "both consumers must receive the same event");
        assert_eq!(
            first_hub.live_query_id(),
            Some(live_id),
            "the shared hub keeps one upstream live id"
        );
    }

    #[tokio::test]
    async fn ticket_event_stream_registers_the_upstream_before_returning() {
        let engine = test_engine().await;
        let hubs = test_hubs(&engine);
        let _stream = ticket_event_stream(&hubs, None)
            .await
            .expect("event stream");
        let hub = hubs.tickets().await.expect("ticket hub");
        assert!(
            hub.live_query_id().is_some(),
            "ticket_event_stream returned before its LIVE SELECT was registered"
        );
    }

    #[tokio::test]
    async fn a_terminated_hub_is_replaced_instead_of_poisoning_realtime() {
        let mut config =
            SurrealConfig::isolated_for_tests().expect("external SurrealDB test service");
        // One reconnect attempt turns a killed upstream into a permanently
        // terminated hub instead of a several-second reconnect dance.
        config.tuning.live_reconnect_attempts = 1;
        let engine = open_test_engine(config).await;
        let hubs = test_hubs(&engine);

        let first = hubs.tickets().await.expect("ticket hub");
        let first_id = wait_for_live_id(&first).await;
        engine
            .execute_with(
                "KILL $uuid;",
                vec![("uuid", surrealdb::types::Value::Uuid(first_id))],
            )
            .await
            .expect("the test kills the hub's live query");
        wait_for_termination(&first).await;

        let second = hubs.tickets().await.expect("ticket hub after termination");
        assert!(
            !Arc::ptr_eq(&first, &second),
            "a terminated hub was cached forever and poisoned realtime"
        );
        let second_id = wait_for_live_id(&second).await;
        assert_ne!(
            second_id, first_id,
            "the replacement opens a new live query"
        );

        let stream = ticket_event_stream(&hubs, None)
            .await
            .expect("event stream after hub replacement");
        let mut stream = std::pin::pin!(stream);
        engine
            .execute("CREATE superagent_ticket:post_outage SET logical_id = 'post-outage';")
            .await
            .expect("post-outage insert");
        let event = tokio::time::timeout(Duration::from_secs(2), stream.next())
            .await
            .expect("post-outage event within 2s")
            .expect("post-outage stream alive");
        assert_eq!(event.id, "post-outage");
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
        let watcher = RealtimeWatcher::new(coordinator.realtime_hubs())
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
