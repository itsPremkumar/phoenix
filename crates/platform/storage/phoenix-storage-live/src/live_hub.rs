use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use surrealdb::types::{Action, Value as SdkValue};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, error, warn};

use crate::engine::SurrealEngine;
use crate::error::{SurrealError, SurrealResult};

/// Bounded reconnect policy for a live stream that ends unexpectedly (the
/// datastore restarted, the connection reset, or the subscription was killed
/// server-side). Without it a dropped stream silently stops delivering events.
/// Attempt counts and backoff bounds come from `ConnectionTuning`.
/// Exponential backoff for live-stream reconnects, capped so a long outage
/// settles at one retry per few seconds instead of hammering the datastore.
/// The bounds come from the typed connection tuning, shared with the
/// connection-open retry policy.
fn reconnect_delay(attempt: u32, tuning: &crate::config::ConnectionTuning) -> Duration {
    let exponent = attempt.saturating_sub(1).min(6);
    let millis = tuning
        .connect_retry_base_ms
        .saturating_mul(1u64 << exponent)
        .min(tuning.connect_retry_max_ms);
    Duration::from_millis(millis)
}

/// Sticky termination signal shared by a live stream's producer task and
/// every consumer forwarding from it. The first reason recorded wins.
/// Consumers select on this so a dead upstream releases them promptly
/// instead of leaving them parked on a channel whose sender is held by a
/// struct that outlives the task.
struct LiveTermination {
    sender: watch::Sender<Option<String>>,
}

impl LiveTermination {
    fn new() -> Self {
        Self {
            sender: watch::channel(None).0,
        }
    }

    fn terminate(&self, reason: impl Into<String>) {
        let reason = reason.into();
        let _ = self.sender.send_if_modified(|slot| {
            if slot.is_none() {
                *slot = Some(reason.clone());
                true
            } else {
                false
            }
        });
    }

    fn subscribe(&self) -> watch::Receiver<Option<String>> {
        self.sender.subscribe()
    }

    fn is_terminated(&self) -> bool {
        self.sender.borrow().is_some()
    }

    fn terminal_error(&self) -> Option<String> {
        self.sender.borrow().clone()
    }
}

async fn wait_for_termination(rx: &mut watch::Receiver<Option<String>>) {
    loop {
        if rx.borrow().is_some() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

async fn await_live_open<T, E: std::fmt::Display>(
    table: &str,
    timeout: Duration,
    open: impl Future<Output = Result<T, E>>,
) -> SurrealResult<T> {
    match tokio::time::timeout(timeout, open).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(error)) => Err(SurrealError::Query(format!(
            "cannot open live select on `{table}`: {error}"
        ))),
        Err(_) => Err(SurrealError::Query(format!(
            "timed out after {timeout:?} opening live select on `{table}`"
        ))),
    }
}

/// The notification stream of one LIVE SELECT opened through `query`, so the
/// subscription id is available for an explicit `KILL`.
type LiveStream = surrealdb::method::QueryStream<surrealdb::Notification<SdkValue>>;

/// One server-side LIVE SELECT registration.
///
/// `Drop` cannot await, so it spawns the `KILL` on a short task instead of
/// leaving the subscription registered (and costing every later write) until
/// the connection closes. The SDK stream's own teardown remains a backstop.
struct LiveQueryGuard {
    db: surrealdb::Surreal<surrealdb::engine::any::Any>,
    uuid: surrealdb::types::Uuid,
}

impl Drop for LiveQueryGuard {
    fn drop(&mut self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            // No runtime left to send KILL from; the session teardown that
            // accompanies runtime shutdown removes the subscription.
            return;
        };
        let db = self.db.clone();
        let uuid = self.uuid;
        runtime.spawn(async move {
            let result = db
                .query("KILL $uuid;")
                .bind(("uuid", surrealdb::types::Value::Uuid(uuid)))
                .await;
            match result {
                Ok(response) => {
                    if let Err(error) = response.check() {
                        debug!(%uuid, %error, "the live query was already gone when KILL ran");
                    }
                }
                Err(error) => {
                    debug!(%uuid, %error, "cannot send KILL for a dropped live query");
                }
            }
        });
    }
}

/// Table names are interpolated into `LIVE SELECT * FROM <table>`, so only a
/// plain identifier is accepted; anything else is refused instead of escaped.
fn live_table_identifier(table: &str) -> SurrealResult<&str> {
    if table.is_empty()
        || table.len() > 128
        || !table
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(SurrealError::Query(format!(
            "`{table}` is not a valid live-select table identifier"
        )));
    }
    Ok(table)
}

/// Open one LIVE SELECT and keep its subscription id beside the stream.
///
/// `owner_id` narrows the subscription server-side to one owner's rows. The
/// table is validated as an identifier and the owner is bound as `$owner`,
/// never interpolated into the statement.
async fn open_live_query(
    engine: &SurrealEngine,
    table: &str,
    owner_id: Option<&str>,
) -> SurrealResult<(LiveQueryGuard, LiveStream)> {
    let table = live_table_identifier(table)?;
    let db = engine.db().clone();
    let query = match owner_id {
        Some(owner) => db
            .query(format!(
                "LIVE SELECT * FROM {table} WHERE owner_id = $owner;"
            ))
            .bind(("owner", owner.to_string())),
        None => db.query(format!("LIVE SELECT * FROM {table};")),
    };
    let mut response = query
        .await
        .map_err(|error| {
            SurrealError::Query(format!("cannot open live select on `{table}`: {error}"))
        })?
        .check()
        .map_err(|error| {
            SurrealError::Query(format!("cannot open live select on `{table}`: {error}"))
        })?;
    let id: surrealdb::types::Value = response.take(0).map_err(|error| {
        SurrealError::Query(format!(
            "cannot read the live select id on `{table}`: {error}"
        ))
    })?;
    let uuid = match id {
        surrealdb::types::Value::Uuid(uuid) => uuid,
        _ => {
            return Err(SurrealError::Query(format!(
                "live select on `{table}` did not return a subscription id"
            )))
        }
    };
    let stream = response
        .stream::<surrealdb::Notification<SdkValue>>(0)
        .map_err(|error| {
            SurrealError::Query(format!(
                "cannot stream the live select on `{table}`: {error}"
            ))
        })?;
    Ok((LiveQueryGuard { db, uuid }, stream))
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveScopeFilter {
    #[serde(default)]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub swarm_id: Option<String>,
}

impl LiveScopeFilter {
    pub fn for_owner(owner_id: impl Into<String>) -> Self {
        Self {
            owner_id: Some(owner_id.into()),
            ..Default::default()
        }
    }

    pub fn matches(&self, record: &Json) -> bool {
        if let Some(expected) = self.owner_id.as_deref() {
            if record.get("owner_id").and_then(|v| v.as_str()) != Some(expected) {
                return false;
            }
        }
        if let Some(expected) = self.scope.as_deref() {
            if record.get("scope").and_then(|v| v.as_str()) != Some(expected) {
                return false;
            }
        }
        if let Some(expected) = self.project_id.as_deref() {
            let pid = record.get("project_id").and_then(|v| v.as_str());
            let matches_exact = pid == Some(expected);
            let matches_suffixed = pid.is_some_and(|v| v.ends_with(&format!(":{expected}")));
            if !matches_exact && !matches_suffixed {
                return false;
            }
        }
        if let Some(expected) = self.swarm_id.as_deref() {
            let sid = record.get("swarm_id").and_then(|v| v.as_str());
            let matches_exact = sid == Some(expected);
            let matches_suffixed = sid.is_some_and(|v| v.ends_with(&format!(":{expected}")));
            if !matches_exact && !matches_suffixed {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveAction {
    Create,
    Update,
    Delete,
    /// Control event: events were missed (broadcast lag or a live-stream
    /// reconnect) and the consumer must refetch authoritatively before
    /// trusting later events. `record` carries `skipped` and `reason`.
    Resync,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveRecordEvent {
    pub table: String,
    pub action: LiveAction,
    pub record: Json,
}

impl LiveRecordEvent {
    /// A `Resync` control event. It is delivered regardless of a subscriber's
    /// scope filter: a missed window is not owner-specific.
    fn resync(table: &str, skipped: u64, reason: &str) -> Self {
        Self {
            table: table.to_string(),
            action: LiveAction::Resync,
            record: serde_json::json!({ "skipped": skipped, "reason": reason }),
        }
    }

    /// Whether this is a control event rather than a record change.
    pub fn is_resync(&self) -> bool {
        self.action == LiveAction::Resync
    }
}

pub struct LiveSubscription {
    pub table: String,
    pub events: mpsc::Receiver<LiveRecordEvent>,
    task: JoinHandle<()>,
    termination: Arc<LiveTermination>,
    live_query_id: Arc<std::sync::Mutex<Option<surrealdb::types::Uuid>>>,
}

impl Drop for LiveSubscription {
    fn drop(&mut self) {
        // Aborting the producer drops its `LiveQueryGuard`, which spawns the
        // server-side KILL (Drop cannot await).
        self.task.abort();
    }
}

impl LiveSubscription {
    /// Whether the producer task has exited (normally, on error, or by abort).
    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    /// The current server-side LIVE SELECT id, when a subscription is open.
    /// Diagnostic and test surface: it changes when the stream reconnects.
    pub fn live_query_id(&self) -> Option<surrealdb::types::Uuid> {
        self.live_query_id.lock().ok().and_then(|slot| *slot)
    }

    /// Whether the underlying stream terminated abnormally (error, killed,
    /// or ended). Consumers that only hold `events` observe the same death
    /// as a channel close; this distinguishes it and names the cause.
    pub fn is_terminated(&self) -> bool {
        self.termination.is_terminated()
    }

    /// The recorded cause when `is_terminated` is true.
    pub fn terminal_error(&self) -> Option<String> {
        self.termination.terminal_error()
    }
}

pub struct SharedTableLiveHub {
    pub table: String,
    sender: broadcast::Sender<LiveRecordEvent>,
    task: JoinHandle<()>,
    termination: Arc<LiveTermination>,
    live_query_id: Arc<std::sync::Mutex<Option<surrealdb::types::Uuid>>>,
    lagged: Arc<std::sync::atomic::AtomicU64>,
}

impl Drop for SharedTableLiveHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn forward_shared_events(
    table: String,
    mut rx: broadcast::Receiver<LiveRecordEvent>,
    tx: mpsc::Sender<LiveRecordEvent>,
    filter: LiveScopeFilter,
    termination: Arc<LiveTermination>,
    lagged: Arc<std::sync::atomic::AtomicU64>,
) {
    let mut termination_rx = termination.subscribe();
    'forward: loop {
        let ev = tokio::select! {
            _ = wait_for_termination(&mut termination_rx) => {
                warn!("shared live hub terminated; releasing subscriber");
                break;
            }
            recv = rx.recv() => match recv {
                Ok(ev) => ev,
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    // A lagging subscriber lost `skipped` events. Dropping them
                    // silently would leave the consumer believing it saw every
                    // change; count the loss and hand it a resync marker so it
                    // can refetch authoritatively.
                    lagged.fetch_add(skipped, std::sync::atomic::Ordering::Relaxed);
                    warn!(skipped, "shared live hub subscriber lagged; signalling resync");
                    let resync = LiveRecordEvent::resync(&table, skipped, "broadcast lag");
                    tokio::select! {
                        _ = wait_for_termination(&mut termination_rx) => break,
                        sent = tx.send(resync) => if sent.is_err() {
                            break;
                        },
                    }
                    continue 'forward;
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        };
        if ev.is_resync() || filter.matches(&ev.record) {
            tokio::select! {
                _ = wait_for_termination(&mut termination_rx) => break,
                sent = tx.send(ev) => if sent.is_err() {
                    break;
                },
            }
        }
    }
}

impl SharedTableLiveHub {
    /// Start a hub over every row of `table` (global tables).
    pub async fn start(
        engine: &SurrealEngine,
        table: impl Into<String>,
        channel_capacity: usize,
    ) -> SurrealResult<Self> {
        Self::start_scoped(engine, table, None, channel_capacity).await
    }

    /// Start a hub whose server-side subscription only streams rows owned by
    /// `owner_id`. `LiveScopeFilter` stays defense in depth on top of this,
    /// never the isolation boundary.
    pub async fn start_for_owner(
        engine: &SurrealEngine,
        table: impl Into<String>,
        owner_id: impl Into<String>,
        channel_capacity: usize,
    ) -> SurrealResult<Self> {
        Self::start_scoped(engine, table, Some(owner_id.into()), channel_capacity).await
    }

    async fn start_scoped(
        engine: &SurrealEngine,
        table: impl Into<String>,
        owner_id: Option<String>,
        channel_capacity: usize,
    ) -> SurrealResult<Self> {
        let table = table.into();
        let table_for_task = table.clone();
        let tuning = engine.connection_tuning();
        let engine = engine.clone();

        let (sender, _) = broadcast::channel(channel_capacity.max(16));
        let tx = sender.clone();
        let termination = Arc::new(LiveTermination::new());
        let termination_task = termination.clone();
        let live_query_id = Arc::new(std::sync::Mutex::new(None));
        let live_query_id_task = live_query_id.clone();
        let lagged = Arc::new(std::sync::atomic::AtomicU64::new(0));

        let task = tokio::spawn(async move {
            let mut attempt: u32 = 0;
            loop {
                let opened = await_live_open(
                    &table_for_task,
                    Duration::from_millis(tuning.live_open_timeout_ms),
                    open_live_query(&engine, &table_for_task, owner_id.as_deref()),
                )
                .await;
                let (guard, mut notifications) = match opened {
                    Ok(opened) => opened,
                    Err(error) => {
                        attempt += 1;
                        if attempt >= tuning.live_reconnect_attempts {
                            let reason = format!(
                                "live select on `{table_for_task}` could not be re-opened \
                                 after {attempt} attempt(s): {error}"
                            );
                            error!(
                                table = %table_for_task,
                                reason = %reason,
                                "shared live hub upstream terminated; subscribers will be released"
                            );
                            termination_task.terminate(reason);
                            return;
                        }
                        warn!(
                            table = %table_for_task,
                            attempt,
                            retry_in_ms = reconnect_delay(attempt, &tuning).as_millis() as u64,
                            error = %error,
                            "shared live hub reconnect failed; retrying"
                        );
                        tokio::time::sleep(reconnect_delay(attempt, &tuning)).await;
                        continue;
                    }
                };
                if let Ok(mut slot) = live_query_id_task.lock() {
                    *slot = Some(guard.uuid);
                }
                // A re-opened stream starts after an unknown gap: every
                // subscriber must refetch authoritatively before trusting the
                // next event. The first open (attempt == 0) has no gap.
                if attempt > 0
                    && tx
                        .send(LiveRecordEvent::resync(
                            &table_for_task,
                            0,
                            "live stream reconnected after a gap",
                        ))
                        .is_err()
                {
                    debug!(
                        table = %table_for_task,
                        "no shared live hub subscribers to signal after reconnect"
                    );
                }
                let mut exit_reason: Option<String> = None;
                while let Some(item) = notifications.next().await {
                    match item {
                        Ok(notification) => {
                            attempt = 0;
                            let action = match notification.action {
                                Action::Create => LiveAction::Create,
                                Action::Update => LiveAction::Update,
                                Action::Delete => LiveAction::Delete,
                                Action::Killed => {
                                    exit_reason = Some(
                                        "live select stream killed by the datastore".to_string(),
                                    );
                                    break;
                                }
                                _ => continue,
                            };
                            let record = notification.data.into_json_value();
                            if tx
                                .send(LiveRecordEvent {
                                    table: table_for_task.clone(),
                                    action,
                                    record,
                                })
                                .is_err()
                            {
                                debug!(
                                    table = %table_for_task,
                                    "no shared live hub subscribers for a live event"
                                );
                            }
                        }
                        Err(error) => {
                            exit_reason = Some(format!("live select stream error: {error}"));
                            break;
                        }
                    }
                }
                drop(guard);
                attempt += 1;
                if attempt >= tuning.live_reconnect_attempts {
                    let reason = format!(
                        "live select on `{table_for_task}` ended and could not reconnect: {}",
                        exit_reason.unwrap_or_else(|| "stream ended".to_string())
                    );
                    error!(
                        table = %table_for_task,
                        reason = %reason,
                        "shared live hub upstream terminated; subscribers will be released"
                    );
                    termination_task.terminate(reason);
                    return;
                }
                warn!(
                    table = %table_for_task,
                    attempt,
                    retry_in_ms = reconnect_delay(attempt, &tuning).as_millis() as u64,
                    reason = %exit_reason.unwrap_or_else(|| "stream ended".to_string()),
                    "shared live hub stream ended; reconnecting"
                );
                tokio::time::sleep(reconnect_delay(attempt, &tuning)).await;
            }
        });

        Ok(Self {
            table,
            sender,
            task,
            termination,
            live_query_id,
            lagged,
        })
    }

    pub fn subscribe(&self, filter: LiveScopeFilter) -> mpsc::Receiver<LiveRecordEvent> {
        let rx = self.sender.subscribe();
        let (tx, out) = mpsc::channel(128);
        tokio::spawn(forward_shared_events(
            self.table.clone(),
            rx,
            tx,
            filter,
            self.termination.clone(),
            self.lagged.clone(),
        ));
        out
    }

    /// Events dropped by this hub because a subscriber fell behind its
    /// broadcast buffer. Every drop also delivers a `Resync` control event to
    /// that subscriber.
    pub fn lagged_events(&self) -> u64 {
        self.lagged.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether the upstream live stream has terminated. Subscribers are
    /// released through their channels; this lets owners poll hub health
    /// instead of awaiting a subscriber channel that may never close.
    pub fn is_terminated(&self) -> bool {
        self.termination.is_terminated()
    }

    /// The current server-side LIVE SELECT id, when a subscription is open.
    /// Diagnostic and test surface: it changes when the stream reconnects.
    pub fn live_query_id(&self) -> Option<surrealdb::types::Uuid> {
        self.live_query_id.lock().ok().and_then(|slot| *slot)
    }

    /// The recorded cause when `is_terminated` is true.
    pub fn terminal_error(&self) -> Option<String> {
        self.termination.terminal_error()
    }
}

pub async fn subscribe_table_live(
    engine: &SurrealEngine,
    table: impl Into<String>,
    filter: LiveScopeFilter,
    buffer: usize,
) -> SurrealResult<LiveSubscription> {
    let table = table.into();
    let table_for_task = table.clone();
    let tuning = engine.connection_tuning();
    let engine = engine.clone();

    let (tx, events) = mpsc::channel(buffer.max(16));
    let termination = Arc::new(LiveTermination::new());
    let termination_task = termination.clone();
    let live_query_id = Arc::new(std::sync::Mutex::new(None));
    let live_query_id_task = live_query_id.clone();

    // The first subscription is opened eagerly so a caller gets the error
    // instead of a silently dead channel; later reconnects happen in the task.
    let (first_guard, mut notifications) = await_live_open(
        &table_for_task,
        Duration::from_millis(tuning.live_open_timeout_ms),
        open_live_query(&engine, &table_for_task, None),
    )
    .await?;
    if let Ok(mut slot) = live_query_id_task.lock() {
        *slot = Some(first_guard.uuid);
    }

    let task = tokio::spawn(async move {
        let mut current = Some((first_guard, notifications));
        let mut attempt: u32 = 0;
        loop {
            let (guard, stream) = match current.take() {
                Some(opened) => opened,
                None => {
                    let opened = await_live_open(
                        &table_for_task,
                        Duration::from_millis(tuning.live_open_timeout_ms),
                        open_live_query(&engine, &table_for_task, None),
                    )
                    .await;
                    match opened {
                        Ok(opened) => {
                            if let Ok(mut slot) = live_query_id_task.lock() {
                                *slot = Some(opened.0.uuid);
                            }
                            // A re-opened stream starts after an unknown gap.
                            // Signal it before forwarding anything from the
                            // new stream so the consumer can refetch
                            // authoritatively instead of trusting a partial
                            // view. The first open never takes this branch.
                            if tx
                                .send(LiveRecordEvent::resync(
                                    &table_for_task,
                                    0,
                                    "live stream reconnected after a gap",
                                ))
                                .await
                                .is_err()
                            {
                                return;
                            }
                            opened
                        }
                        Err(error) => {
                            attempt += 1;
                            if attempt >= tuning.live_reconnect_attempts {
                                let reason = format!(
                                    "live subscription for `{table_for_task}` could not be \
                                     re-opened after {attempt} attempt(s): {error}"
                                );
                                error!(
                                    table = %table_for_task,
                                    reason = %reason,
                                    "live subscription terminated; event channel will close"
                                );
                                termination_task.terminate(reason);
                                return;
                            }
                            warn!(
                                table = %table_for_task,
                                attempt,
                                retry_in_ms = reconnect_delay(attempt, &tuning).as_millis() as u64,
                                error = %error,
                                "live subscription reconnect failed; retrying"
                            );
                            tokio::time::sleep(reconnect_delay(attempt, &tuning)).await;
                            continue;
                        }
                    }
                }
            };
            notifications = stream;

            let mut exit_reason: Option<String> = None;
            let mut consumer_closed = false;
            while let Some(item) = notifications.next().await {
                match item {
                    Ok(notification) => {
                        attempt = 0;
                        let action = match notification.action {
                            Action::Create => LiveAction::Create,
                            Action::Update => LiveAction::Update,
                            Action::Delete => LiveAction::Delete,
                            Action::Killed => {
                                exit_reason =
                                    Some("live select stream killed by the datastore".to_string());
                                break;
                            }
                            _ => continue,
                        };
                        let record = notification.data.into_json_value();
                        if !filter.matches(&record) {
                            continue;
                        }
                        if tx
                            .send(LiveRecordEvent {
                                table: table_for_task.clone(),
                                action,
                                record,
                            })
                            .await
                            .is_err()
                        {
                            consumer_closed = true;
                            break;
                        }
                    }
                    Err(error) => {
                        exit_reason = Some(format!("live select stream error: {error}"));
                        break;
                    }
                }
            }
            drop(guard);
            if consumer_closed {
                debug!(table = %table_for_task, "live subscription closed by consumer");
                return;
            }
            if tx.is_closed() {
                return;
            }
            attempt += 1;
            if attempt >= tuning.live_reconnect_attempts {
                let reason = format!(
                    "live subscription for `{table_for_task}` ended and could not reconnect: {}",
                    exit_reason.unwrap_or_else(|| "stream ended".to_string())
                );
                error!(
                    table = %table_for_task,
                    reason = %reason,
                    "live subscription terminated; event channel will close"
                );
                termination_task.terminate(reason);
                return;
            }
            warn!(
                table = %table_for_task,
                attempt,
                retry_in_ms = reconnect_delay(attempt, &tuning).as_millis() as u64,
                reason = %exit_reason.unwrap_or_else(|| "stream ended".to_string()),
                "live subscription stream ended; reconnecting"
            );
            tokio::time::sleep(reconnect_delay(attempt, &tuning)).await;
        }
    });

    Ok(LiveSubscription {
        table,
        events,
        task,
        termination,
        live_query_id,
    })
}

async fn forward_collab_events(
    table: &'static str,
    mut rx: mpsc::Receiver<LiveRecordEvent>,
    tx: mpsc::Sender<LiveRecordEvent>,
    termination: Arc<LiveTermination>,
) {
    let mut termination_rx = termination.subscribe();
    'forward: loop {
        let ev = tokio::select! {
            _ = wait_for_termination(&mut termination_rx) => break,
            recv = rx.recv() => match recv {
                Some(ev) => ev,
                None => {
                    let reason = format!(
                        "live subscription for `{table}` ended (stream error, killed, or closed)"
                    );
                    error!(
                        table = %table,
                        component = "BotCollaborationWatcher",
                        reason = %reason,
                        "terminating collaboration watcher so the supervisor restarts it"
                    );
                    termination.terminate(reason);
                    break;
                }
            },
        };
        tokio::select! {
            _ = wait_for_termination(&mut termination_rx) => break 'forward,
            sent = tx.send(ev) => if sent.is_err() {
                warn!(
                    table = %table,
                    "collaboration event consumer closed; terminating watcher"
                );
                termination.terminate(format!(
                    "collaboration event consumer closed while forwarding `{table}`"
                ));
                break 'forward;
            },
        }
    }
}

pub struct BotCollaborationWatcher {
    pub events: mpsc::Receiver<LiveRecordEvent>,
    _subs: Vec<LiveSubscription>,
    _forwarders: Vec<JoinHandle<()>>,
    termination: Arc<LiveTermination>,
}

impl Drop for BotCollaborationWatcher {
    fn drop(&mut self) {
        for handle in &self._forwarders {
            handle.abort();
        }
    }
}

impl BotCollaborationWatcher {
    pub const DEFAULT_TABLES: &'static [&'static str] = &[
        "project_handoff",
        "project_lock",
        "project_conflict",
        "memory_blackboard",
        "swarm_member",
    ];

    pub async fn start(
        engine: &SurrealEngine,
        filter: LiveScopeFilter,
        buffer: usize,
    ) -> SurrealResult<Self> {
        let (tx, events) = mpsc::channel(buffer.max(32));
        let mut subs = Vec::with_capacity(Self::DEFAULT_TABLES.len());
        let mut forwarders: Vec<JoinHandle<()>> = Vec::with_capacity(Self::DEFAULT_TABLES.len());
        let termination = Arc::new(LiveTermination::new());

        for &table in Self::DEFAULT_TABLES {
            let mut sub = match subscribe_table_live(engine, table, filter.clone(), 64).await {
                Ok(sub) => sub,
                Err(error) => {
                    termination.terminate(format!("cannot subscribe to `{table}`: {error}"));
                    for handle in &forwarders {
                        handle.abort();
                    }
                    return Err(error);
                }
            };
            let tx_clone = tx.clone();
            let rx = {
                let (_dummy_tx, dummy_rx) = mpsc::channel(1);
                std::mem::replace(&mut sub.events, dummy_rx)
            };
            subs.push(sub);
            forwarders.push(tokio::spawn(forward_collab_events(
                table,
                rx,
                tx_clone,
                termination.clone(),
            )));
        }

        Ok(Self {
            events,
            _subs: subs,
            _forwarders: forwarders,
            termination,
        })
    }

    /// Whether any underlying table subscription has terminated. On
    /// termination the aggregator channel closes, so the supervising
    /// loop's `events.recv()` returns and the restart can proceed; this
    /// lets owners poll instead of awaiting `events` forever.
    pub fn is_terminated(&self) -> bool {
        self.termination.is_terminated()
    }

    /// The recorded cause when `is_terminated` is true.
    pub fn terminal_error(&self) -> Option<String> {
        self.termination.terminal_error()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{value, SurrealEngine};
    use std::time::Duration;

    #[tokio::test]
    async fn live_subscription_delivers_filtered_project_handoff_events() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let mut sub = subscribe_table_live(
            &engine,
            "project_handoff",
            LiveScopeFilter::for_owner("alice"),
            32,
        )
        .await
        .unwrap();

        engine
            .execute_with(
                "CREATE project:p1 CONTENT { record_id: 'p1', owner_id: 'alice', name: 'Alpha', state: 'active', constitution: '{}', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        engine
            .execute_with(
                "CREATE project_handoff:h_bob CONTENT { record_id: 'h_bob', owner_id: 'bob', project_id: project:p1, from_agent: 'bot1', to_agent: 'bot2', summary: 'ignore me', context: '{}', state: 'offered', created_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();
        engine
            .execute_with(
                "CREATE project_handoff:h_alice CONTENT { record_id: 'h_alice', owner_id: 'alice', project_id: project:p1, from_agent: 'bot1', to_agent: 'bot2', summary: $summary, context: '{}', state: 'offered', created_at: time::now() };",
                vec![("summary", value("implement diskann"))],
            )
            .await
            .unwrap();

        let ev = tokio::time::timeout(Duration::from_secs(3), sub.events.recv())
            .await
            .expect("timed out waiting for live event")
            .expect("live channel closed");

        assert_eq!(ev.table, "project_handoff");
        assert_eq!(ev.action, LiveAction::Create);
        assert_eq!(
            ev.record.get("record_id").and_then(|v| v.as_str()),
            Some("h_alice")
        );
    }

    #[tokio::test]
    async fn an_owner_scoped_hub_never_delivers_another_owners_rows() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let hub = SharedTableLiveHub::start_for_owner(&engine, "project_handoff", "alice", 32)
            .await
            .unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while hub.live_query_id().is_none() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the hub never opened its live subscription"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        // Observe the hub's upstream unfiltered: a client-side filter must
        // not be what hides another owner's row.
        let mut events = hub.subscribe(LiveScopeFilter::default());

        engine
            .execute_with(
                "CREATE project_handoff:h_bob CONTENT { record_id: 'h_bob', owner_id: 'bob', project_id: project:p1, from_agent: 'bot1', to_agent: 'bot2', summary: 'not alice', context: '{}', state: 'offered', created_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();
        engine
            .execute_with(
                "CREATE project_handoff:h_alice CONTENT { record_id: 'h_alice', owner_id: 'alice', project_id: project:p1, from_agent: 'bot1', to_agent: 'bot2', summary: 'for alice', context: '{}', state: 'offered', created_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let event = tokio::time::timeout(Duration::from_secs(3), events.recv())
            .await
            .expect("timed out waiting for the owner's live event")
            .expect("live channel closed");
        assert_eq!(
            event
                .record
                .get("record_id")
                .and_then(|value| value.as_str()),
            Some("h_alice"),
            "an owner-scoped hub delivered another owner's row: {event:?}"
        );
        let stray = tokio::time::timeout(Duration::from_millis(250), events.recv()).await;
        assert!(
            stray.is_err(),
            "an owner-scoped hub delivered another owner's row after the owner's: {stray:?}"
        );
    }

    #[tokio::test]
    async fn a_reconnected_shared_hub_signals_resync_to_its_subscribers() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let hub = SharedTableLiveHub::start(&engine, "project_handoff", 32)
            .await
            .unwrap();
        let mut events = hub.subscribe(LiveScopeFilter::default());
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while hub.live_query_id().is_none() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the hub never opened its live subscription"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let first = hub.live_query_id().expect("an open hub has an id");
        engine
            .execute_with(
                "KILL $uuid;",
                vec![("uuid", surrealdb::types::Value::Uuid(first))],
            )
            .await
            .expect("the test kills the hub's live subscription");

        let event = tokio::time::timeout(Duration::from_secs(8), events.recv())
            .await
            .expect("timed out waiting for the post-reconnect resync marker")
            .expect("hub event channel closed");
        assert!(
            event.is_resync(),
            "a reconnected hub must signal resync instead of silently resuming: {event:?}"
        );
    }

    #[tokio::test]
    async fn live_open_timeout_returns_error_instead_of_hanging() {
        let result = await_live_open::<surrealdb::Stream<Vec<SdkValue>>, surrealdb::Error>(
            "project_handoff",
            Duration::from_millis(20),
            std::future::pending(),
        )
        .await;
        match result {
            Ok(_) => panic!("a never-completing live open must not succeed"),
            Err(error) => assert!(
                error.to_string().contains("timed out after"),
                "unexpected error: {error}"
            ),
        }
    }

    #[tokio::test]
    async fn dropping_a_subscription_kills_the_live_query() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let sub = subscribe_table_live(
            &engine,
            "project_handoff",
            LiveScopeFilter::for_owner("alice"),
            32,
        )
        .await
        .unwrap();
        let uuid = sub
            .live_query_id()
            .expect("an open subscription has a server-side id");

        drop(sub);
        // The KILL is spawned from Drop, so give the task time to run. A
        // still-registered subscription makes the probe below succeed.
        tokio::time::sleep(Duration::from_millis(500)).await;

        let error = engine
            .execute_with(
                "KILL $uuid;",
                vec![("uuid", surrealdb::types::Value::Uuid(uuid))],
            )
            .await
            .expect_err("a dropped subscription must no longer be registered server-side");
        assert!(
            error.to_string().to_ascii_uppercase().contains("KILL"),
            "unexpected probe error: {error}"
        );
    }

    #[tokio::test]
    async fn a_killed_live_stream_reconnects_with_backoff() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let mut sub = subscribe_table_live(
            &engine,
            "project_handoff",
            LiveScopeFilter::for_owner("alice"),
            32,
        )
        .await
        .unwrap();
        let first = sub
            .live_query_id()
            .expect("an open subscription has a server-side id");
        engine
            .execute_with(
                "KILL $uuid;",
                vec![("uuid", surrealdb::types::Value::Uuid(first))],
            )
            .await
            .expect("the test kills the first subscription");

        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        let mut reconnected = None;
        while tokio::time::Instant::now() < deadline {
            match sub.live_query_id() {
                Some(current) if current != first => {
                    reconnected = Some(current);
                    break;
                }
                _ => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
        let second = reconnected.expect("the killed live stream did not reconnect");
        assert_ne!(second, first, "reconnect opens a new subscription");

        // A reconnect hides an unknown gap: it must be signalled before any
        // later record so the consumer can refetch authoritatively.
        let resync = tokio::time::timeout(Duration::from_secs(3), sub.events.recv())
            .await
            .expect("timed out waiting for a resync marker after reconnect")
            .expect("live channel closed");
        assert!(
            resync.is_resync(),
            "the first event after a reconnect must be a resync marker: {resync:?}"
        );

        engine
            .execute_with(
                "CREATE project_handoff:h_after SET record_id = 'h_after', owner_id = 'alice', \
                 project_id = project:p1, from_agent = 'bot1', to_agent = 'bot2', \
                 summary = 'after reconnect', context = '{}', state = 'offered', \
                 created_at = time::now();",
                vec![],
            )
            .await
            .unwrap();
        let event = tokio::time::timeout(Duration::from_secs(3), sub.events.recv())
            .await
            .expect("timed out waiting for an event after reconnect")
            .expect("live channel closed");
        assert_eq!(
            event
                .record
                .get("record_id")
                .and_then(|value| value.as_str()),
            Some("h_after")
        );
    }

    #[test]
    fn reconnect_delay_is_exponential_and_bounded() {
        let tuning = crate::config::ConnectionTuning::default();
        assert_eq!(reconnect_delay(0, &tuning), reconnect_delay(1, &tuning));
        assert_eq!(
            reconnect_delay(1, &tuning),
            Duration::from_millis(tuning.connect_retry_base_ms)
        );
        assert!(reconnect_delay(2, &tuning) > reconnect_delay(1, &tuning));
        assert!(reconnect_delay(3, &tuning) > reconnect_delay(2, &tuning));
        for attempt in 0..=64 {
            assert!(
                reconnect_delay(attempt, &tuning)
                    <= Duration::from_millis(tuning.connect_retry_max_ms)
            );
        }
        assert_eq!(
            reconnect_delay(64, &tuning),
            Duration::from_millis(tuning.connect_retry_max_ms)
        );
    }

    #[tokio::test]
    async fn termination_signal_releases_waiter_instead_of_blocking_forever() {
        let termination = Arc::new(LiveTermination::new());
        let mut rx = termination.subscribe();
        let task_termination = termination.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            task_termination.terminate("stream died");
        });
        tokio::time::timeout(Duration::from_secs(2), wait_for_termination(&mut rx))
            .await
            .expect("waiter was not released by termination");
        assert!(termination.is_terminated());
        assert_eq!(termination.terminal_error().as_deref(), Some("stream died"));
    }

    #[tokio::test]
    async fn shared_hub_subscriber_is_released_when_upstream_terminates() {
        let termination = Arc::new(LiveTermination::new());
        let (btx, brx) = broadcast::channel::<LiveRecordEvent>(16);
        let (tx, mut out) = mpsc::channel::<LiveRecordEvent>(8);
        let forwarder = tokio::spawn(forward_shared_events(
            "project_handoff".to_string(),
            brx,
            tx,
            LiveScopeFilter::default(),
            termination.clone(),
            Arc::new(std::sync::atomic::AtomicU64::new(0)),
        ));
        // The broadcast sender stays alive, mirroring a hub whose struct
        // outlives its dead upstream task: the subscriber must still be
        // released by the termination signal, not parked on recv forever.
        let _keep_sender_alive = btx;
        termination.terminate("upstream died");
        let released = tokio::time::timeout(Duration::from_secs(2), out.recv())
            .await
            .expect("subscriber blocked forever after hub termination");
        assert!(released.is_none(), "expected released subscriber channel");
        tokio::time::timeout(Duration::from_secs(2), forwarder)
            .await
            .expect("shared hub forwarder did not exit")
            .expect("shared hub forwarder panicked");
    }

    #[tokio::test]
    async fn a_lagging_subscriber_gets_a_resync_marker_and_the_hub_counts_the_loss() {
        let termination = Arc::new(LiveTermination::new());
        let (btx, brx) = broadcast::channel::<LiveRecordEvent>(16);
        // A one-slot consumer channel: the forwarder parks on send once it is
        // full, stops draining the broadcast, and the broadcast buffer
        // overflows deterministically.
        let (tx, mut out) = mpsc::channel::<LiveRecordEvent>(1);
        let lagged = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let forwarder = tokio::spawn(forward_shared_events(
            "project_handoff".to_string(),
            brx,
            tx,
            LiveScopeFilter::default(),
            termination.clone(),
            lagged.clone(),
        ));
        let event = |n: u64| LiveRecordEvent {
            table: "project_handoff".to_string(),
            action: LiveAction::Create,
            record: serde_json::json!({ "record_id": format!("h{n}") }),
        };
        for n in 0..40 {
            btx.send(event(n)).expect("receiver is alive");
        }

        let mut saw_resync = false;
        let mut delivered = 0;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(1), out.recv()).await
            else {
                break;
            };
            delivered += 1;
            if ev.is_resync() {
                saw_resync = true;
                break;
            }
            if delivered > 40 {
                break;
            }
        }
        assert!(
            saw_resync,
            "a lagging subscriber must receive a resync control event, not just silence"
        );
        assert!(
            lagged.load(std::sync::atomic::Ordering::Relaxed) > 0,
            "the hub must count the dropped events"
        );
        termination.terminate("test done");
        tokio::time::timeout(Duration::from_secs(2), forwarder)
            .await
            .expect("forwarder did not exit")
            .expect("forwarder panicked");
    }

    #[tokio::test]
    async fn collab_forwarder_passes_events_through_while_healthy() {
        let termination = Arc::new(LiveTermination::new());
        let (agg_tx, mut agg_rx) = mpsc::channel::<LiveRecordEvent>(8);
        let (live_tx, live_rx) = mpsc::channel::<LiveRecordEvent>(8);
        let forwarder = tokio::spawn(forward_collab_events(
            "project_lock",
            live_rx,
            agg_tx,
            termination.clone(),
        ));

        live_tx
            .send(LiveRecordEvent {
                table: "project_lock".to_string(),
                action: LiveAction::Create,
                record: serde_json::json!({"record_id": "l1"}),
            })
            .await
            .unwrap();
        let ev = tokio::time::timeout(Duration::from_secs(2), agg_rx.recv())
            .await
            .expect("healthy event was not forwarded")
            .expect("aggregator closed while healthy");
        assert_eq!(ev.table, "project_lock");
        assert!(!termination.is_terminated());

        termination.terminate("test done");
        tokio::time::timeout(Duration::from_secs(2), forwarder)
            .await
            .expect("healthy forwarder did not exit on termination")
            .expect("healthy forwarder panicked");
    }

    #[tokio::test]
    async fn collab_forwarder_closes_aggregator_when_one_subscription_dies() {
        let termination = Arc::new(LiveTermination::new());
        let (agg_tx, mut agg_rx) = mpsc::channel::<LiveRecordEvent>(8);
        let (dead_tx, dead_rx) = mpsc::channel::<LiveRecordEvent>(8);
        let dying = tokio::spawn(forward_collab_events(
            "project_handoff",
            dead_rx,
            agg_tx.clone(),
            termination.clone(),
        ));
        let (live_tx, live_rx) = mpsc::channel::<LiveRecordEvent>(8);
        let sibling = tokio::spawn(forward_collab_events(
            "project_lock",
            live_rx,
            agg_tx.clone(),
            termination.clone(),
        ));
        drop(agg_tx);

        // The underlying subscription task dies: its sender drops with no
        // further event, exactly as a reset live stream presents.
        drop(dead_tx);

        // The aggregator must close promptly: the dying forwarder records
        // termination, the healthy sibling is released by it, and every
        // sender clone is dropped instead of the watcher silently losing
        // one table while appearing alive.
        let closed = tokio::time::timeout(Duration::from_secs(2), async {
            while agg_rx.recv().await.is_some() {}
        })
        .await;
        assert!(
            closed.is_ok(),
            "aggregator channel hung after a subscription died"
        );
        assert!(termination.is_terminated());
        assert!(
            termination
                .terminal_error()
                .is_some_and(|reason| reason.contains("project_handoff")),
            "termination must name the dead table"
        );
        tokio::time::timeout(Duration::from_secs(2), dying)
            .await
            .expect("dying forwarder did not exit")
            .expect("dying forwarder panicked");
        tokio::time::timeout(Duration::from_secs(2), sibling)
            .await
            .expect("sibling forwarder was not released")
            .expect("sibling forwarder panicked");
        drop(live_tx);
    }
}
