use std::collections::{BTreeMap, VecDeque};
use std::future::{Future, Ready};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::FutureExt;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use surrealdb::types::{Datetime, SurrealValue, Value};

use crate::engine::{record_id, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};

/// Consecutive handler failures after which one versionstamp is quarantined and
/// the cursor moves past it. Small on purpose: a deterministic handler failure
/// must not block every later change, and three attempts still give a
/// transient-looking failure room to recover. Transient failures (connection,
/// health, write conflict) never count towards it.
pub const DEFAULT_POISON_ATTEMPTS: u32 = 3;

/// Upper bound of quarantined payloads kept in memory by one pipeline. The
/// payload of a quarantined versionstamp is kept for inspection, not replayed;
/// evicting the oldest is reported in the error event rather than silently
/// growing without bound.
pub const MAX_QUARANTINED_BATCHES: usize = 32;

/// Default wall-clock budget of one catch-up run. The serve changefeed ticker
/// fires every 15 s, so a run yields after 10 s and resumes from the durable
/// cursor on the next tick instead of overlapping it.
pub const DEFAULT_CATCHUP_TIME_BUDGET: Duration = Duration::from_secs(10);

/// Default page size of one catch-up read. `read_changes_since` clamps to the
/// server's 500 change-set cap, so this is the largest useful page.
pub const DEFAULT_CATCHUP_PAGE_LIMIT: usize = 500;

/// Names of the catch-up metrics. This crate does not depend on
/// `phoenix-observability`, so it cannot register them itself: a host forwards
/// [`super::CatchUpMetricsForwarder`] samples into
/// `phoenix_observability::Metrics` under these names (`Metrics` prefixes
/// `phoenix_` when rendering Prometheus).
pub mod metric_names {
    pub const RUNS: &str = "changefeed_catchup_runs_total";
    pub const PAGES: &str = "changefeed_catchup_pages_total";
    pub const PROCESSED: &str = "changefeed_catchup_processed_total";
    pub const QUARANTINED: &str = "changefeed_catchup_quarantined_total";
    pub const FULL_PASSES: &str = "changefeed_catchup_full_passes_total";
    /// Gauge: age in seconds of the cursor's last advance, or -1 while the
    /// consumer has no cursor row. A missing row is not "age 0".
    pub const CURSOR_AGE_SECONDS: &str = "changefeed_cursor_age_seconds";
    /// Gauge of [`super::DeliveryState::gauge_value`]: 0 caught up, 1 behind,
    /// 2 gap, 3 backfilling.
    pub const DEGRADED: &str = "changefeed_degraded";
    /// Gauge: exact entries left to consume, set by the host from
    /// [`super::BacklogCount`]'s `entries` after an on-demand
    /// [`super::ChangefeedPipeline::backlog_count`]. It is not part of
    /// [`super::CatchUpMetrics`]: one count costs a read page per
    /// [`super::DEFAULT_CATCHUP_PAGE_LIMIT`] backlog entries, so it must not
    /// run on every tick.
    pub const BACKLOG_ENTRIES: &str = "changefeed_backlog_entries";
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ChangefeedCursor {
    pub consumer_id: String,
    pub table_name: String,
    pub last_versionstamp: u64,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangefeedBatch {
    pub versionstamp: u64,
    pub changes: Vec<Json>,
}

/// One versionstamp whose handler kept failing, kept for inspection with the
/// exact payload that could not be applied. It is in-memory only: a durable
/// quarantine needs a migration-ledger table (see the F04 report).
#[derive(Debug, Clone)]
pub struct PoisonedBatch {
    pub consumer_id: String,
    pub table_name: String,
    pub versionstamp: u64,
    pub attempts: u32,
    /// Static classification of the last handler error
    /// ([`SurrealError::kind`]); the message itself is not kept because it may
    /// embed statement text or record contents.
    pub error_kind: &'static str,
    pub batches: Vec<ChangefeedBatch>,
}

/// What one [`ChangefeedPipeline::poll_and_advance`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PollOutcome {
    /// Changefeed entries consumed: handled, or skipped after quarantine.
    pub processed: usize,
    /// The versionstamp skipped in this poll because its handler failed
    /// repeatedly. Its payload is retained in the pipeline quarantine.
    pub quarantined: Option<u64>,
}

/// How a changefeed consumer currently stands relative to the feed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DeliveryState {
    /// The feed was read to its end in the last run: the cursor is at head.
    #[default]
    CaughtUp,
    /// The last run ended before the feed drained (time budget, cancellation,
    /// or a page that was not the last one): the consumer is not proven caught
    /// up. It may still be only one page behind.
    Behind,
    /// The cursor predates the retained window; an authoritative full pass is
    /// required and none has completed yet.
    Gap,
    /// An authoritative full pass is running to recover a retention gap.
    Backfilling,
}

impl DeliveryState {
    /// Whether the consumer is degraded (anything but caught up).
    pub fn is_degraded(self) -> bool {
        !matches!(self, Self::CaughtUp)
    }

    /// Gauge value published under [`metric_names::DEGRADED`].
    pub fn gauge_value(self) -> i64 {
        match self {
            Self::CaughtUp => 0,
            Self::Behind => 1,
            Self::Gap => 2,
            Self::Backfilling => 3,
        }
    }

    fn from_gauge(value: i64) -> Self {
        match value {
            1 => Self::Behind,
            2 => Self::Gap,
            3 => Self::Backfilling,
            _ => Self::CaughtUp,
        }
    }
}

/// Bounds of one catch-up run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatchUpBudget {
    /// Wall-clock budget, measured from the start of the run. Once spent, the
    /// run stops between pages and the next run resumes from the cursor.
    pub time_budget: Duration,
    /// Maximum change sets per page (clamped to 1..=500 by the read).
    pub page_limit: usize,
}

impl Default for CatchUpBudget {
    fn default() -> Self {
        Self {
            time_budget: DEFAULT_CATCHUP_TIME_BUDGET,
            page_limit: DEFAULT_CATCHUP_PAGE_LIMIT,
        }
    }
}

impl CatchUpBudget {
    pub fn new(time_budget: Duration, page_limit: usize) -> Self {
        Self {
            time_budget,
            page_limit,
        }
    }
}

/// What one bounded catch-up run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatchUpOutcome {
    /// Change sets consumed: handled, or skipped after quarantine.
    pub processed: usize,
    /// Pages applied.
    pub pages: usize,
    /// Versionstamps quarantined during this run.
    pub quarantined: Vec<u64>,
    /// The feed was read to its end: the cursor is past the newest change.
    pub drained: bool,
    /// The run stopped because its time budget was spent.
    pub budget_exhausted: bool,
    /// The run stopped because cancellation resolved between pages.
    pub cancelled: bool,
    /// A retention gap was recovered by an authoritative full pass.
    pub full_pass_ran: bool,
    /// The cursor when the run ended.
    pub cursor: u64,
    /// Delivery state when the run ended.
    pub state: DeliveryState,
}

/// Exact backlog of one consumer at one point in time, measured by reading
/// the changefeed forward from its cursor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BacklogCount {
    /// The durable cursor the count started from.
    pub cursor: u64,
    /// Highest versionstamp read, `None` when nothing is pending.
    pub head: Option<u64>,
    /// Changefeed entries not yet consumed.
    pub entries: u64,
    /// Individual record changes inside those entries.
    pub changes: u64,
    /// `SHOW CHANGES` pages read to compute the count.
    pub pages: u64,
}

impl BacklogCount {
    /// Gauge value published under [`metric_names::BACKLOG_ENTRIES`].
    pub fn gauge_value(&self) -> i64 {
        i64::try_from(self.entries).unwrap_or(i64::MAX)
    }
}

/// Snapshot of the catch-up counters and the last delivery state.
///
/// A host forwards it into `phoenix_observability::Metrics` through
/// [`CatchUpMetricsForwarder`], which turns successive snapshots into counter
/// deltas and absolute gauges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CatchUpMetrics {
    pub runs: u64,
    pub pages: u64,
    pub processed: u64,
    pub quarantined: u64,
    pub full_passes: u64,
    /// Age of the cursor's last advance when last observed, in seconds.
    /// Meaningless while `cursor_present` is false.
    pub cursor_age_seconds: u64,
    /// Whether the consumer has a cursor row. A consumer that never consumed
    /// anything has no age to report; the forwarded gauge is -1, not 0.
    pub cursor_present: bool,
    pub state: DeliveryState,
}

/// Kind-tagged value of one forwarded metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricValue {
    /// Monotonic counter: the value is a delta since the previous snapshot.
    Counter(u64),
    /// Point-in-time gauge: the value is absolute.
    Gauge(i64),
}

/// One metric ready to be written into `phoenix_observability::Metrics`:
/// `Counter` samples go through `Metrics::incr`, `Gauge` samples through
/// `Metrics::gauge_set`, both under `name`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetricSample {
    pub name: &'static str,
    pub value: MetricValue,
}

/// Turns successive [`CatchUpMetrics`] snapshots into metric samples.
///
/// `phoenix_observability::Metrics` counters are additive while
/// [`CatchUpMetrics`] carries pipeline totals, so a host owns one forwarder
/// per pipeline and forwards each sample once per observation:
///
/// ```text
/// for sample in forwarder.observe(pipeline.catch_up_metrics()) {
///     match sample.value {
///         MetricValue::Counter(by) => metrics.incr(sample.name, by),
///         MetricValue::Gauge(value) => metrics.gauge_set(sample.name, value),
///     }
/// }
/// ```
///
/// The first observation forwards every counter in full: a forwarder created
/// after the pipeline already ran must not lose those totals.
#[derive(Debug, Default)]
pub struct CatchUpMetricsForwarder {
    previous: Option<CatchUpMetrics>,
}

impl CatchUpMetricsForwarder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Samples for everything observed since the previous call. Counters are
    /// differences (saturating, so a stale snapshot can never underflow) and
    /// gauges are the current absolute values.
    pub fn observe(&mut self, current: CatchUpMetrics) -> Vec<MetricSample> {
        let previous = match self.previous.replace(current) {
            Some(previous) => previous,
            None => CatchUpMetrics::default(),
        };
        let counter = |name: &'static str, now: u64, before: u64| MetricSample {
            name,
            value: MetricValue::Counter(now.saturating_sub(before)),
        };
        let age = if current.cursor_present {
            i64::try_from(current.cursor_age_seconds).unwrap_or(i64::MAX)
        } else {
            -1
        };
        vec![
            counter(metric_names::RUNS, current.runs, previous.runs),
            counter(metric_names::PAGES, current.pages, previous.pages),
            counter(
                metric_names::PROCESSED,
                current.processed,
                previous.processed,
            ),
            counter(
                metric_names::QUARANTINED,
                current.quarantined,
                previous.quarantined,
            ),
            counter(
                metric_names::FULL_PASSES,
                current.full_passes,
                previous.full_passes,
            ),
            MetricSample {
                name: metric_names::CURSOR_AGE_SECONDS,
                value: MetricValue::Gauge(age),
            },
            MetricSample {
                name: metric_names::DEGRADED,
                value: MetricValue::Gauge(current.state.gauge_value()),
            },
        ]
    }
}

#[derive(Default)]
struct CatchUpCounters {
    runs: AtomicU64,
    pages: AtomicU64,
    processed: AtomicU64,
    quarantined: AtomicU64,
    full_passes: AtomicU64,
    cursor_age_seconds: AtomicU64,
    cursor_present: AtomicBool,
    state: AtomicI64,
}

#[derive(Debug, Clone, Copy, Default)]
struct CursorState {
    versionstamp: u64,
    age_seconds: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
struct PageOutcome {
    processed: usize,
    quarantined: Option<u64>,
    next_cursor: u64,
}

/// The full-pass hook a caller without an authoritative pass passes as
/// `None`: it is never constructed or called.
type NoFullPass = fn() -> Ready<SurrealResult<()>>;

#[derive(Default)]
struct PoisonState {
    attempts: BTreeMap<(String, String, u64), u32>,
    quarantine: VecDeque<PoisonedBatch>,
    evicted: u64,
}

#[derive(Clone)]
pub struct ChangefeedPipeline {
    engine: SurrealEngine,
    poison_attempts: u32,
    poison: Arc<Mutex<PoisonState>>,
    catchup: Arc<CatchUpCounters>,
}

impl ChangefeedPipeline {
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine,
            poison_attempts: DEFAULT_POISON_ATTEMPTS,
            poison: Arc::new(Mutex::new(PoisonState::default())),
            catchup: Arc::new(CatchUpCounters::default()),
        }
    }

    /// Override how many consecutive deterministic handler failures quarantine
    /// one versionstamp. Zero is clamped to one: a poison entry is always
    /// attempted at least once.
    pub fn with_poison_attempts(mut self, attempts: u32) -> Self {
        self.poison_attempts = attempts.max(1);
        self
    }

    pub async fn get_cursor(&self, consumer_id: &str, table_name: &str) -> SurrealResult<u64> {
        Ok(self
            .cursor_state(consumer_id, table_name)
            .await?
            .versionstamp)
    }

    /// Cursor position plus the age of its last advance (backlog visibility).
    /// `age_seconds` is `None` when the consumer has no cursor row yet.
    async fn cursor_state(
        &self,
        consumer_id: &str,
        table_name: &str,
    ) -> SurrealResult<CursorState> {
        let rows: Vec<ChangefeedCursor> = self
            .engine
            .query_with(
                "SELECT consumer_id, table_name, last_versionstamp, updated_at \
                 FROM changefeed_cursor \
                 WHERE consumer_id = $consumer AND table_name = $table LIMIT 1;",
                vec![
                    ("consumer", value(consumer_id.to_string())),
                    ("table", value(table_name.to_string())),
                ],
            )
            .await?;
        Ok(rows
            .first()
            .map_or_else(CursorState::default, |row| CursorState {
                versionstamp: row.last_versionstamp,
                age_seconds: Some(cursor_age_seconds(row.updated_at)),
            }))
    }

    /// Move the cursor forward, never backward.
    ///
    /// The write is a single guarded `UPSERT`: the `WHERE last_versionstamp <
    /// $vs` predicate makes a late writer holding an older versionstamp a
    /// no-op instead of a regression (two consumers, or a restarted consumer
    /// racing the old one). A missing row is created with the new value, so
    /// the first advance of a consumer needs no separate insert.
    pub async fn advance_cursor(
        &self,
        consumer_id: &str,
        table_name: &str,
        versionstamp: u64,
    ) -> SurrealResult<()> {
        if versionstamp == 0 {
            // 0 is the implicit "nothing consumed" cursor; writing it cannot
            // advance anything and a fresh row would read back as 0 anyway.
            return Ok(());
        }
        let vs = i64::try_from(versionstamp).map_err(|_| {
            SurrealError::Query(format!(
                "versionstamp {versionstamp} does not fit the integer cursor column"
            ))
        })?;
        let key = format!("{consumer_id}::{table_name}");
        let id = record_id("changefeed_cursor", key);
        self.engine
            .execute_with(
                "UPSERT $id SET \
                    consumer_id = $consumer, \
                    table_name = $table, \
                    last_versionstamp = $vs, \
                    updated_at = time::now() \
                 WHERE last_versionstamp < $vs;",
                vec![
                    ("id", value(id)),
                    ("consumer", value(consumer_id.to_string())),
                    ("table", value(table_name.to_string())),
                    ("vs", value(vs)),
                ],
            )
            .await
    }

    /// Read the changefeed entries at or after `since_versionstamp`.
    ///
    /// `SINCE` is inclusive (pinned by `sinces_are_inclusive_...`), so callers
    /// that already processed entry `V` must pass `V + 1`. A malformed entry is
    /// a typed error: falling back to the cursor would silently re-read (or
    /// worse, skip) entries under a wrong versionstamp.
    pub async fn read_changes_since(
        &self,
        table_name: &str,
        since_versionstamp: u64,
        limit: usize,
    ) -> SurrealResult<Vec<ChangefeedBatch>> {
        let table_name = changefeed_table_identifier(table_name)?;
        let capped = limit.clamp(1, 500);
        let sql = format!(
            "SHOW CHANGES FOR TABLE {table_name} SINCE {since_versionstamp} LIMIT {capped};"
        );
        let raw: Vec<Value> = self.engine.query_with(&sql, vec![]).await?;
        raw.iter()
            .map(|entry| parse_batch(entry, table_name))
            .collect()
    }

    /// The oldest versionstamp still retained for `table_name`, or `None` when
    /// the changefeed holds no entry at all.
    pub async fn oldest_retained(&self, table_name: &str) -> SurrealResult<Option<u64>> {
        let table_name = changefeed_table_identifier(table_name)?;
        let sql = format!("SHOW CHANGES FOR TABLE {table_name} SINCE 0 LIMIT 1;");
        let raw: Vec<Value> = self.engine.query_with(&sql, vec![]).await?;
        match raw.first() {
            Some(entry) => Ok(Some(versionstamp_of(entry, table_name)?)),
            None => Ok(None),
        }
    }

    /// The newest versionstamp still retained for `table_name`, or `None` when
    /// the changefeed holds no entry at all.
    ///
    /// The server only reads the feed forward (`SHOW CHANGES ... SINCE`), so
    /// this scans the retained window page by page. It is used on the
    /// retention-recovery path only, where that window is bounded by retention
    /// and the consumer is about to be reset anyway.
    pub async fn head_versionstamp(&self, table_name: &str) -> SurrealResult<Option<u64>> {
        let mut since = 0u64;
        let mut head = None;
        loop {
            let page = self
                .read_changes_since(table_name, since, DEFAULT_CATCHUP_PAGE_LIMIT)
                .await?;
            let Some(page_max) = page.iter().map(|batch| batch.versionstamp).max() else {
                return Ok(head);
            };
            if page_max < since {
                return Err(SurrealError::Query(format!(
                    "the changefeed for `{table_name}` returned versionstamp {page_max} \
                     below the requested {since}"
                )));
            }
            head = Some(page_max);
            let Some(next) = page_max.checked_add(1) else {
                return Ok(head);
            };
            if page.len() < DEFAULT_CATCHUP_PAGE_LIMIT {
                return Ok(head);
            }
            since = next;
        }
    }

    /// Exact number of changefeed entries the consumer has not consumed yet.
    ///
    /// The datastore only reads the feed forward, so an exact count costs one
    /// `SHOW CHANGES` page per [`DEFAULT_CATCHUP_PAGE_LIMIT`] backlog entries.
    /// Retention bounds the window, so the scan is bounded even for a large
    /// backlog, but it is an on-demand diagnostic (see
    /// [`metric_names::BACKLOG_ENTRIES`]), not a per-tick operation. It reads
    /// until the feed is exhausted, so on a feed under continuous writes it
    /// keeps following the head exactly like [`Self::head_versionstamp`];
    /// wrap it in a caller-side timeout where that matters.
    ///
    /// A cursor that predates retention is a typed
    /// [`SurrealError::RetentionGap`]: the dropped entries cannot be counted,
    /// so reporting a number would be a lie.
    pub async fn backlog_count(
        &self,
        consumer_id: &str,
        table_name: &str,
    ) -> SurrealResult<BacklogCount> {
        let cursor = self.get_cursor(consumer_id, table_name).await?;
        self.ensure_cursor_retained(table_name, cursor).await?;
        let mut count = BacklogCount {
            cursor,
            ..BacklogCount::default()
        };
        let mut since = cursor;
        loop {
            let page = self
                .read_changes_since(table_name, since, DEFAULT_CATCHUP_PAGE_LIMIT)
                .await?;
            let Some(next) = fold_backlog_page(&mut count, &page, since)? else {
                return Ok(count);
            };
            since = next;
        }
    }

    /// Fail with a typed gap error when the cursor predates the retained
    /// changefeed window. Retention has silently dropped the entries between
    /// the cursor and the oldest retained one; returning "no changes" here
    /// would make a lagging consumer look caught up forever.
    pub async fn ensure_cursor_retained(
        &self,
        table_name: &str,
        cursor: u64,
    ) -> SurrealResult<()> {
        if cursor == 0 {
            return Ok(());
        }
        match self.oldest_retained(table_name).await? {
            Some(oldest) if cursor >= oldest => Ok(()),
            Some(oldest) => Err(SurrealError::RetentionGap {
                table: table_name.to_string(),
                cursor,
                oldest_retained: Some(oldest),
            }),
            None => Err(SurrealError::RetentionGap {
                table: table_name.to_string(),
                cursor,
                oldest_retained: None,
            }),
        }
    }

    /// Read one bounded batch, run the handler, then advance the cursor.
    ///
    /// A handler failure leaves the cursor untouched so the batch is replayed;
    /// after [`DEFAULT_POISON_ATTEMPTS`] consecutive deterministic failures the
    /// versionstamp is quarantined (payload kept in memory, error-level event)
    /// and the cursor skips it, so one poison batch cannot block every later
    /// change forever. Connection, health and write-conflict failures are
    /// transient and never count towards quarantine.
    pub async fn poll_and_advance<F, Fut>(
        &self,
        consumer_id: &str,
        table_name: &str,
        limit: usize,
        handler: F,
    ) -> SurrealResult<PollOutcome>
    where
        F: FnOnce(Vec<ChangefeedBatch>) -> Fut,
        Fut: Future<Output = SurrealResult<()>>,
    {
        let cursor = self.get_cursor(consumer_id, table_name).await?;
        self.ensure_cursor_retained(table_name, cursor).await?;
        let batches = self.read_changes_since(table_name, cursor, limit).await?;
        if batches.is_empty() {
            return Ok(PollOutcome::default());
        }
        let handled = handler(batches.clone());
        let page = self
            .apply_page_with(consumer_id, table_name, batches, handled)
            .await?;
        Ok(PollOutcome {
            processed: page.processed,
            quarantined: page.quarantined,
        })
    }

    /// Bounded catch-up: keep reading pages until the feed drains, the budget
    /// is spent or `cancel` resolves, applying every page through `handler`.
    ///
    /// A retention gap is returned as the typed [`SurrealError::RetentionGap`]
    /// and leaves the cursor untouched: without an authoritative full pass the
    /// pipeline must not skip the lost window. Use
    /// [`Self::recover_and_catch_up`] to run one.
    ///
    /// Cancellation is observed between pages, never mid-page: the cursor
    /// moves only after a page's effect was applied, so stopping cannot leave
    /// a half-applied page behind the cursor.
    pub async fn catch_up<F, Fut, C>(
        &self,
        consumer_id: &str,
        table_name: &str,
        budget: CatchUpBudget,
        cancel: C,
        handler: F,
    ) -> SurrealResult<CatchUpOutcome>
    where
        F: Fn(Vec<ChangefeedBatch>) -> Fut,
        Fut: Future<Output = SurrealResult<()>>,
        C: Future<Output = ()>,
    {
        self.catch_up_inner(
            consumer_id,
            table_name,
            budget,
            cancel,
            handler,
            None::<NoFullPass>,
        )
        .await
    }

    /// [`Self::catch_up`] plus retention-gap recovery: when the cursor
    /// predates the retained window, run the consumer's authoritative full
    /// pass, move the cursor past the newest retained change and keep going.
    ///
    /// `full_pass` must rebuild every derived effect from the durable rows
    /// themselves (re-index all documents, recompute the graph): the lost
    /// changefeed window cannot be replayed. It is called at most once per
    /// run, and only on a gap.
    pub async fn recover_and_catch_up<F, Fut, C, R, RFut>(
        &self,
        consumer_id: &str,
        table_name: &str,
        budget: CatchUpBudget,
        cancel: C,
        handler: F,
        full_pass: R,
    ) -> SurrealResult<CatchUpOutcome>
    where
        F: Fn(Vec<ChangefeedBatch>) -> Fut,
        Fut: Future<Output = SurrealResult<()>>,
        C: Future<Output = ()>,
        R: FnOnce() -> RFut,
        RFut: Future<Output = SurrealResult<()>>,
    {
        self.catch_up_inner(
            consumer_id,
            table_name,
            budget,
            cancel,
            handler,
            Some(full_pass),
        )
        .await
    }

    async fn catch_up_inner<F, Fut, C, R, RFut>(
        &self,
        consumer_id: &str,
        table_name: &str,
        budget: CatchUpBudget,
        cancel: C,
        handler: F,
        mut full_pass: Option<R>,
    ) -> SurrealResult<CatchUpOutcome>
    where
        F: Fn(Vec<ChangefeedBatch>) -> Fut,
        Fut: Future<Output = SurrealResult<()>>,
        C: Future<Output = ()>,
        R: FnOnce() -> RFut,
        RFut: Future<Output = SurrealResult<()>>,
    {
        let page_limit = budget.page_limit.clamp(1, 500);
        let started = Instant::now();
        let mut cancel = std::pin::pin!(cancel);
        self.catchup.runs.fetch_add(1, Ordering::Relaxed);
        let mut outcome = CatchUpOutcome::default();

        let mut cursor = self.cursor_state(consumer_id, table_name).await?;
        match self
            .ensure_cursor_retained(table_name, cursor.versionstamp)
            .await
        {
            Ok(()) => {}
            Err(gap @ SurrealError::RetentionGap { .. }) => {
                let Some(pass) = full_pass.take() else {
                    self.set_state(DeliveryState::Gap);
                    return Err(gap);
                };
                tracing::warn!(
                    consumer = %consumer_id,
                    table = %table_name,
                    cursor = cursor.versionstamp,
                    error = %gap,
                    "changefeed cursor predates retention; running the authoritative full pass"
                );
                self.set_state(DeliveryState::Gap);
                // The head is captured before the pass: a change committed
                // while the pass runs has a versionstamp above it, so moving
                // the cursor past head afterwards cannot skip that change.
                let head = self.head_versionstamp(table_name).await?;
                self.set_state(DeliveryState::Backfilling);
                if let Err(error) = pass().await {
                    // The gap is still there: a failed pass must not look like
                    // a completed backfill.
                    self.set_state(DeliveryState::Gap);
                    return Err(error);
                }
                self.catchup.full_passes.fetch_add(1, Ordering::Relaxed);
                match head {
                    Some(head) => {
                        let next = head.checked_add(1).ok_or_else(|| {
                            SurrealError::Query(
                                "the changefeed versionstamp is at its maximum".into(),
                            )
                        })?;
                        self.advance_cursor(consumer_id, table_name, next).await?;
                    }
                    // Nothing is retained, so there is no head to jump to.
                    // Dropping the cursor restarts the consumer at the
                    // beginning of whatever the feed records from now on,
                    // instead of re-detecting the same gap every run.
                    None => self.reset_cursor(consumer_id, table_name).await?,
                }
                outcome.full_pass_ran = true;
                cursor = self.cursor_state(consumer_id, table_name).await?;
            }
            Err(error) => return Err(error),
        }

        let mut since = cursor.versionstamp;
        loop {
            if cancel.as_mut().now_or_never().is_some() {
                outcome.cancelled = true;
                break;
            }
            if started.elapsed() >= budget.time_budget {
                outcome.budget_exhausted = true;
                break;
            }
            let batches = self
                .read_changes_since(table_name, since, page_limit)
                .await?;
            if batches.is_empty() {
                outcome.drained = true;
                break;
            }
            let page_len = batches.len();
            let handled = handler(batches.clone());
            let page = self
                .apply_page_with(consumer_id, table_name, batches, handled)
                .await?;
            outcome.processed += page.processed;
            outcome.pages += 1;
            since = page.next_cursor;
            self.catchup.pages.fetch_add(1, Ordering::Relaxed);
            // usize -> u64 cannot overflow on any supported target.
            self.catchup.processed.fetch_add(
                u64::try_from(page.processed).unwrap_or(u64::MAX),
                Ordering::Relaxed,
            );
            if let Some(versionstamp) = page.quarantined {
                outcome.quarantined.push(versionstamp);
                self.catchup.quarantined.fetch_add(1, Ordering::Relaxed);
            }
            if page_len < page_limit {
                outcome.drained = true;
                break;
            }
        }

        let final_cursor = self.cursor_state(consumer_id, table_name).await?;
        outcome.cursor = final_cursor.versionstamp;
        outcome.state = if outcome.drained {
            DeliveryState::CaughtUp
        } else {
            DeliveryState::Behind
        };
        self.set_state(outcome.state);
        self.catchup
            .cursor_age_seconds
            .store(final_cursor.age_seconds.unwrap_or(0), Ordering::Relaxed);
        self.catchup
            .cursor_present
            .store(final_cursor.age_seconds.is_some(), Ordering::Relaxed);

        if outcome.drained {
            tracing::debug!(
                consumer = %consumer_id,
                table = %table_name,
                processed = outcome.processed,
                pages = outcome.pages,
                "changefeed consumer caught up"
            );
        } else if outcome.cancelled {
            tracing::info!(
                consumer = %consumer_id,
                table = %table_name,
                processed = outcome.processed,
                pages = outcome.pages,
                "changefeed catch-up cancelled with changes possibly pending"
            );
        } else {
            tracing::warn!(
                consumer = %consumer_id,
                table = %table_name,
                processed = outcome.processed,
                pages = outcome.pages,
                budget_exhausted = outcome.budget_exhausted,
                cursor_age_seconds = final_cursor.age_seconds.unwrap_or(0),
                "changefeed consumer is behind: the run ended before the feed drained"
            );
        }
        Ok(outcome)
    }

    /// Snapshot of the catch-up counters and the last delivery state.
    ///
    /// This crate has no `phoenix-observability` dependency, so nothing is
    /// registered here: a host forwards these values through
    /// [`CatchUpMetricsForwarder`].
    pub fn catch_up_metrics(&self) -> CatchUpMetrics {
        CatchUpMetrics {
            runs: self.catchup.runs.load(Ordering::Relaxed),
            pages: self.catchup.pages.load(Ordering::Relaxed),
            processed: self.catchup.processed.load(Ordering::Relaxed),
            quarantined: self.catchup.quarantined.load(Ordering::Relaxed),
            full_passes: self.catchup.full_passes.load(Ordering::Relaxed),
            cursor_age_seconds: self.catchup.cursor_age_seconds.load(Ordering::Relaxed),
            cursor_present: self.catchup.cursor_present.load(Ordering::Relaxed),
            state: DeliveryState::from_gauge(self.catchup.state.load(Ordering::Relaxed)),
        }
    }

    fn set_state(&self, state: DeliveryState) {
        self.catchup
            .state
            .store(state.gauge_value(), Ordering::Relaxed);
    }

    /// Drop the cursor row. Used only by retention recovery when nothing is
    /// retained: there is no head to move to, and keeping the old cursor would
    /// re-detect the same gap on every run.
    async fn reset_cursor(&self, consumer_id: &str, table_name: &str) -> SurrealResult<()> {
        let key = format!("{consumer_id}::{table_name}");
        let id = record_id("changefeed_cursor", key);
        self.engine
            .execute_with("DELETE $id;", vec![("id", value(id))])
            .await
    }

    /// Run one already-read page through the handler and move the cursor past
    /// it (forward only). Quarantine behavior is the one documented on
    /// [`Self::poll_and_advance`].
    async fn apply_page_with<Fut>(
        &self,
        consumer_id: &str,
        table_name: &str,
        batches: Vec<ChangefeedBatch>,
        handled: Fut,
    ) -> SurrealResult<PageOutcome>
    where
        Fut: Future<Output = SurrealResult<()>>,
    {
        let max_vs = batches
            .iter()
            .map(|b| b.versionstamp)
            .max()
            .ok_or_else(|| SurrealError::Query("a non-empty batch has no versionstamp".into()))?;
        let next = max_vs.checked_add(1).ok_or_else(|| {
            SurrealError::Query("the changefeed versionstamp is at its maximum".into())
        })?;
        let count = batches.len();
        let key = (consumer_id.to_string(), table_name.to_string(), max_vs);
        match handled.await {
            Ok(()) => {
                self.advance_cursor(consumer_id, table_name, next).await?;
                self.clear_attempt(&key);
                Ok(PageOutcome {
                    processed: count,
                    quarantined: None,
                    next_cursor: next,
                })
            }
            Err(error) => {
                if is_transient(&error) {
                    return Err(error);
                }
                let attempts = self.record_attempt(&key);
                if attempts < self.poison_attempts {
                    return Err(error);
                }
                self.quarantine(&key, attempts, error.kind(), batches);
                tracing::error!(
                    consumer = %consumer_id,
                    table = %table_name,
                    versionstamp = max_vs,
                    attempts,
                    error_kind = error.kind(),
                    "changefeed batch quarantined after repeated handler failures; \
                     advancing the cursor past it (payload kept in memory)"
                );
                self.advance_cursor(consumer_id, table_name, next).await?;
                self.clear_attempt(&key);
                Ok(PageOutcome {
                    processed: count,
                    quarantined: Some(max_vs),
                    next_cursor: next,
                })
            }
        }
    }

    /// Snapshot of the in-memory quarantine (oldest first).
    pub fn quarantined(&self) -> Vec<PoisonedBatch> {
        self.poison
            .lock()
            .map(|state| state.quarantine.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Whether a batch has been quarantined and not yet inspected: the
    /// pipeline is delivering with a hole in its history.
    pub fn is_degraded(&self) -> bool {
        self.poison
            .lock()
            .map(|state| !state.quarantine.is_empty())
            .unwrap_or(false)
    }

    /// Quarantined payloads evicted because the in-memory bound was reached.
    /// A non-zero value means the kept evidence is incomplete.
    pub fn evicted_quarantined(&self) -> u64 {
        self.poison
            .lock()
            .map(|state| state.evicted)
            .unwrap_or_default()
    }

    fn record_attempt(&self, key: &(String, String, u64)) -> u32 {
        let mut state = self
            .poison
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let attempts = state.attempts.entry(key.clone()).or_insert(0);
        *attempts = attempts.saturating_add(1);
        *attempts
    }

    fn clear_attempt(&self, key: &(String, String, u64)) {
        let mut state = self
            .poison
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.attempts.remove(key);
    }

    fn quarantine(
        &self,
        key: &(String, String, u64),
        attempts: u32,
        error_kind: &'static str,
        batches: Vec<ChangefeedBatch>,
    ) {
        let mut state = self
            .poison
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.quarantine.len() >= MAX_QUARANTINED_BATCHES {
            state.quarantine.pop_front();
            state.evicted = state.evicted.saturating_add(1);
            tracing::warn!(
                evicted = state.evicted,
                bound = MAX_QUARANTINED_BATCHES,
                "changefeed quarantine is full; the oldest kept payload was evicted"
            );
        }
        state.quarantine.push_back(PoisonedBatch {
            consumer_id: key.0.clone(),
            table_name: key.1.clone(),
            versionstamp: key.2,
            attempts,
            error_kind,
            batches,
        });
    }
}

/// Fold one read page into a backlog count. Returns the next `since` to read,
/// or `None` when the feed is exhausted (an empty page, or the maximum
/// versionstamp).
fn fold_backlog_page(
    count: &mut BacklogCount,
    page: &[ChangefeedBatch],
    since: u64,
) -> SurrealResult<Option<u64>> {
    let Some(page_max) = page.iter().map(|batch| batch.versionstamp).max() else {
        return Ok(None);
    };
    if page_max < since {
        return Err(SurrealError::Query(format!(
            "the changefeed returned versionstamp {page_max} below the requested {since}"
        )));
    }
    for batch in page {
        count.entries = count.entries.saturating_add(1);
        count.changes = count
            .changes
            .saturating_add(u64::try_from(batch.changes.len()).unwrap_or(u64::MAX));
    }
    count.pages = count.pages.saturating_add(1);
    count.head = Some(page_max);
    Ok(page_max.checked_add(1))
}

/// Age of a cursor row's last advance in whole seconds. A clock skew that puts
/// the cursor in the future reports 0, never a wrapped huge number.
fn cursor_age_seconds(updated_at: Datetime) -> u64 {
    let updated = updated_at.into_inner().timestamp().max(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    now.saturating_sub(u64::try_from(updated).unwrap_or(0))
}

/// Transient failures preserve the batch and never count towards quarantine:
/// a datastore outage is not a poison payload.
fn is_transient(error: &SurrealError) -> bool {
    error.is_conflict() || matches!(error, SurrealError::Connect(_) | SurrealError::Health(_))
}

/// Tables are interpolated into `SHOW CHANGES FOR TABLE <table>`, so only a
/// plain identifier is accepted; anything else is refused instead of escaped.
fn changefeed_table_identifier(table: &str) -> SurrealResult<&str> {
    if table.is_empty()
        || table.len() > 128
        || !table
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(SurrealError::Query(format!(
            "invalid table name for SHOW CHANGES: `{table}`"
        )));
    }
    Ok(table)
}

/// One `SHOW CHANGES` entry, with the versionstamp required to be a real
/// number. A missing or malformed versionstamp is a typed error: defaulting it
/// to the cursor would replay the same entries forever under a false position.
fn parse_batch(entry: &Value, table_name: &str) -> SurrealResult<ChangefeedBatch> {
    let json = entry.clone().into_json_value();
    let versionstamp = versionstamp_of_json(&json, table_name)?;
    let changes = json
        .get("changes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(ChangefeedBatch {
        versionstamp,
        changes,
    })
}

fn versionstamp_of(entry: &Value, table_name: &str) -> SurrealResult<u64> {
    versionstamp_of_json(&entry.clone().into_json_value(), table_name)
}

fn versionstamp_of_json(entry: &Json, table_name: &str) -> SurrealResult<u64> {
    let raw = entry.get("versionstamp").ok_or_else(|| {
        SurrealError::Query(format!(
            "changefeed entry for `{table_name}` has no versionstamp"
        ))
    })?;
    match raw {
        Json::Number(number) => number
            .as_u64()
            .or_else(|| number.as_i64().and_then(|v| u64::try_from(v).ok()))
            .ok_or_else(|| {
                SurrealError::Query(format!(
                    "changefeed entry for `{table_name}` has an invalid versionstamp: {raw}"
                ))
            }),
        Json::String(text) => text.parse::<u64>().map_err(|_| {
            SurrealError::Query(format!(
                "changefeed entry for `{table_name}` has an invalid versionstamp: `{text}`"
            ))
        }),
        other => Err(SurrealError::Query(format!(
            "changefeed entry for `{table_name}` has an invalid versionstamp: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    use super::*;

    #[tokio::test]
    async fn changefeed_cursor_and_show_changes_advance_incrementally() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:cf1 CONTENT { record_id: 'cf1', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'changefeed test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let outcome = pipeline
            .poll_and_advance("dreamer_v1", "memory_item", 50, |batches| async move {
                assert!(!batches.is_empty());
                Ok(())
            })
            .await
            .unwrap();
        assert!(outcome.processed >= 1);
        assert_eq!(outcome.quarantined, None);

        let cursor_after = pipeline
            .get_cursor("dreamer_v1", "memory_item")
            .await
            .unwrap();
        assert!(cursor_after >= 1);

        let processed_again = pipeline
            .poll_and_advance("dreamer_v1", "memory_item", 50, |_| async move { Ok(()) })
            .await
            .unwrap();
        assert_eq!(processed_again.processed, 0);
    }

    #[tokio::test]
    async fn sinces_are_inclusive_so_the_cursor_advances_past_the_last_processed_entry() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:since1 CONTENT { record_id: 'since1', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'since test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let first = pipeline
            .read_changes_since("memory_item", 0, 500)
            .await
            .unwrap();
        let versionstamp = first.last().expect("a change was written").versionstamp;

        // SINCE is inclusive: re-reading from the consumed versionstamp
        // returns that same entry again, which is exactly why the cursor
        // stores max + 1.
        let inclusive = pipeline
            .read_changes_since("memory_item", versionstamp, 500)
            .await
            .unwrap();
        assert!(
            inclusive.iter().any(|b| b.versionstamp == versionstamp),
            "SINCE must be inclusive; the cursor contract relies on it"
        );

        let past = pipeline
            .read_changes_since("memory_item", versionstamp + 1, 500)
            .await
            .unwrap();
        assert!(
            past.iter().all(|b| b.versionstamp > versionstamp),
            "SINCE max + 1 must not replay the processed entry"
        );
    }

    #[tokio::test]
    async fn a_late_lower_cursor_write_never_regresses_the_cursor() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine);

        pipeline
            .advance_cursor("consumer", "memory_item", 10)
            .await
            .unwrap();
        // A restarted or overlapping consumer still holding an older
        // versionstamp must not move the shared cursor backward.
        pipeline
            .advance_cursor("consumer", "memory_item", 5)
            .await
            .unwrap();

        assert_eq!(
            pipeline.get_cursor("consumer", "memory_item").await.unwrap(),
            10
        );
        pipeline
            .advance_cursor("consumer", "memory_item", 11)
            .await
            .unwrap();
        assert_eq!(
            pipeline.get_cursor("consumer", "memory_item").await.unwrap(),
            11
        );
    }

    #[tokio::test]
    async fn a_poison_batch_is_quarantined_after_bounded_attempts_and_the_cursor_moves_on() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone()).with_poison_attempts(2);

        engine
            .execute_with(
                "CREATE memory_item:poison CONTENT { record_id: 'poison', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'poison test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let failing = |_batches: Vec<ChangefeedBatch>| async {
            Err::<(), _>(SurrealError::Record("deterministic handler failure".into()))
        };

        let first = pipeline
            .poll_and_advance("poison_consumer", "memory_item", 50, failing)
            .await;
        assert!(first.is_err(), "the first attempt is reported, not hidden");
        assert_eq!(
            pipeline
                .get_cursor("poison_consumer", "memory_item")
                .await
                .unwrap(),
            0,
            "a failed handler must not advance the cursor"
        );
        assert!(!pipeline.is_degraded());

        let second = pipeline
            .poll_and_advance("poison_consumer", "memory_item", 50, failing)
            .await
            .unwrap();
        assert!(second.quarantined.is_some());
        assert!(pipeline.is_degraded());
        let quarantined = pipeline.quarantined();
        assert_eq!(quarantined.len(), 1);
        assert_eq!(quarantined[0].attempts, 2);
        assert_eq!(
            quarantined[0].error_kind, "record",
            "the quarantine keeps the static error kind for inspection"
        );
        assert!(
            !quarantined[0].batches.is_empty(),
            "the payload is kept with the quarantine record"
        );
        assert!(
            pipeline
                .get_cursor("poison_consumer", "memory_item")
                .await
                .unwrap()
                > 0,
            "the cursor must skip the quarantined versionstamp"
        );

        // Later entries are no longer blocked behind the poison one.
        let after = pipeline
            .poll_and_advance("poison_consumer", "memory_item", 50, |_| async { Ok(()) })
            .await
            .unwrap();
        assert_eq!(after.processed, 0);
    }

    #[tokio::test]
    async fn a_replayed_batch_is_safe_when_the_consumer_upserts_by_source_id() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:replay CONTENT { record_id: 'replay', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'replay test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        // The effect is idempotent by source id, then the poll "crashes"
        // before the cursor write: the batch is replayed on the next poll.
        let replay = |batches: Vec<ChangefeedBatch>| {
            let engine = engine.clone();
            async move {
                for batch in &batches {
                    engine
                        .execute_with(
                            "UPSERT effect:replay SET source_versionstamp = $vs, applied = true;",
                            vec![("vs", value(batch.versionstamp as i64))],
                        )
                        .await?;
                }
                Err::<(), _>(SurrealError::Record("crash before the cursor write".into()))
            }
        };
        assert!(pipeline
            .poll_and_advance("replay_consumer", "memory_item", 50, replay)
            .await
            .is_err());
        let replay_again = |batches: Vec<ChangefeedBatch>| {
            let engine = engine.clone();
            async move {
                for batch in &batches {
                    engine
                        .execute_with(
                            "UPSERT effect:replay SET source_versionstamp = $vs, applied = true;",
                            vec![("vs", value(batch.versionstamp as i64))],
                        )
                        .await?;
                }
                Ok(())
            }
        };
        pipeline
            .poll_and_advance("replay_consumer", "memory_item", 50, replay_again)
            .await
            .unwrap();

        let effects: Vec<Json> = engine
            .query("SELECT * FROM effect;")
            .await
            .unwrap();
        assert_eq!(
            effects.len(),
            1,
            "an idempotent source-id upsert must not duplicate the effect on replay"
        );
    }

    #[tokio::test]
    async fn a_cursor_older_than_retention_is_a_typed_gap_error() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:gap CONTENT { record_id: 'gap', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'gap test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        // A cursor below the oldest retained entry is exactly the state
        // retention leaves behind; it must never read as "caught up".
        pipeline
            .advance_cursor("gap_consumer", "memory_item", 1)
            .await
            .unwrap();
        let error = pipeline
            .poll_and_advance("gap_consumer", "memory_item", 50, |_| async { Ok(()) })
            .await
            .expect_err("a cursor older than retention must fail");
        match error {
            SurrealError::RetentionGap {
                table,
                cursor,
                oldest_retained,
            } => {
                assert_eq!(table, "memory_item");
                assert_eq!(cursor, 1);
                assert!(oldest_retained.is_some_and(|oldest| oldest > 1));
            }
            other => panic!("expected a retention-gap error, got: {other}"),
        }
    }

    async fn seed_memory_items(engine: &SurrealEngine, count: usize) {
        for index in 0..count {
            let key = format!("catch{index}");
            let id = record_id("memory_item", key.clone());
            engine
                .execute_with(
                    "CREATE $id CONTENT { record_id: $key, owner_id: 'alice', scope: 'global', \
                     memory_type: 'semantic', content: 'catch-up test', \
                     created_at: time::now(), updated_at: time::now() };",
                    vec![("id", value(id)), ("key", value(key))],
                )
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn a_backlog_drains_under_the_time_budget() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());
        seed_memory_items(&engine, 7).await;

        let all = pipeline
            .read_changes_since("memory_item", 0, 500)
            .await
            .unwrap();
        let total = all.len();
        let head = all.iter().map(|batch| batch.versionstamp).max().unwrap();
        assert!(total > 3, "seed enough entries for several pages: {total}");
        assert_eq!(
            pipeline.head_versionstamp("memory_item").await.unwrap(),
            Some(head)
        );

        let handled = Arc::new(AtomicUsize::new(0));
        let counted = handled.clone();
        let outcome = pipeline
            .catch_up(
                "drain_consumer",
                "memory_item",
                CatchUpBudget::new(Duration::from_secs(30), 2),
                std::future::pending(),
                move |batches| {
                    let counted = counted.clone();
                    async move {
                        counted.fetch_add(batches.len(), Ordering::Relaxed);
                        Ok(())
                    }
                },
            )
            .await
            .unwrap();

        assert!(outcome.drained, "the whole backlog must drain: {outcome:?}");
        assert_eq!(outcome.processed, total);
        assert_eq!(handled.load(Ordering::Relaxed), total);
        assert!(outcome.pages > 1, "the run must read several pages");
        assert_eq!(outcome.state, DeliveryState::CaughtUp);
        assert_eq!(outcome.cursor, head + 1);
        assert_eq!(
            pipeline
                .get_cursor("drain_consumer", "memory_item")
                .await
                .unwrap(),
            head + 1
        );
        let metrics = pipeline.catch_up_metrics();
        assert_eq!(metrics.runs, 1);
        assert_eq!(metrics.processed, u64::try_from(total).unwrap());
        assert_eq!(metrics.state, DeliveryState::CaughtUp);
        assert!(pipeline
            .read_changes_since("memory_item", head + 1, 10)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn a_slow_consumer_is_visible_as_behind() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());
        seed_memory_items(&engine, 4).await;

        let outcome = pipeline
            .catch_up(
                "slow_consumer",
                "memory_item",
                CatchUpBudget::new(Duration::from_millis(1), 1),
                std::future::pending(),
                |_batches| async {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    Ok(())
                },
            )
            .await
            .unwrap();

        assert!(!outcome.drained, "a 1 ms budget cannot drain 4 slow pages");
        assert!(outcome.budget_exhausted);
        assert_eq!(outcome.state, DeliveryState::Behind);
        let metrics = pipeline.catch_up_metrics();
        assert_eq!(metrics.state, DeliveryState::Behind);
        assert!(metrics.state.is_degraded());
        // A 1 ms budget can expire before any page is applied, so the age is
        // known only when the durable cursor row exists - it is never
        // fabricated.
        let durable_cursor = pipeline
            .get_cursor("slow_consumer", "memory_item")
            .await
            .unwrap();
        assert_eq!(
            metrics.cursor_present,
            durable_cursor > 0,
            "the age is reported as known exactly when a cursor row exists"
        );
        if metrics.cursor_present {
            assert!(
                metrics.cursor_age_seconds < 60,
                "the age is measured, not fabricated: {}",
                metrics.cursor_age_seconds
            );
        }

        // A later run with a real budget resumes from the durable cursor.
        let second = pipeline
            .catch_up(
                "slow_consumer",
                "memory_item",
                CatchUpBudget::new(Duration::from_secs(30), 50),
                std::future::pending(),
                |_| async { Ok(()) },
            )
            .await
            .unwrap();
        assert!(second.drained);
        assert!(
            pipeline.catch_up_metrics().cursor_present,
            "the drained run left a durable cursor, so its age is known"
        );
    }

    #[tokio::test]
    async fn cancellation_stops_between_pages_without_corrupting_the_cursor() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());
        seed_memory_items(&engine, 5).await;

        let all = pipeline
            .read_changes_since("memory_item", 0, 500)
            .await
            .unwrap();
        let first_page_max = all
            .iter()
            .take(2)
            .map(|batch| batch.versionstamp)
            .max()
            .unwrap();

        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_flag = cancelled.clone();
        let cancel = async move {
            while !cancel_flag.load(Ordering::SeqCst) {
                tokio::task::yield_now().await;
            }
        };
        let stop = cancelled.clone();
        let outcome = pipeline
            .catch_up(
                "cancel_consumer",
                "memory_item",
                CatchUpBudget::new(Duration::from_secs(30), 2),
                cancel,
                move |_batches| {
                    let stop = stop.clone();
                    async move {
                        stop.store(true, Ordering::SeqCst);
                        Ok(())
                    }
                },
            )
            .await
            .unwrap();

        assert!(outcome.cancelled);
        assert!(!outcome.drained);
        assert_eq!(outcome.pages, 1, "the run stops after the page in flight");
        assert_eq!(outcome.state, DeliveryState::Behind);
        let cursor = pipeline
            .get_cursor("cancel_consumer", "memory_item")
            .await
            .unwrap();
        assert_eq!(
            cursor,
            first_page_max + 1,
            "the cursor sits exactly past the applied page"
        );
        let remaining = pipeline
            .read_changes_since("memory_item", cursor, 500)
            .await
            .unwrap();
        assert_eq!(
            remaining.len(),
            all.len() - 2,
            "no entry was skipped by the stop"
        );
    }

    #[tokio::test]
    async fn a_retention_gap_runs_the_full_pass_once_and_ends_at_head() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());
        seed_memory_items(&engine, 3).await;

        let all = pipeline
            .read_changes_since("memory_item", 0, 500)
            .await
            .unwrap();
        let head = all.iter().map(|batch| batch.versionstamp).max().unwrap();
        // A cursor below the oldest retained entry is what retention leaves behind.
        pipeline
            .advance_cursor("gap_recovery", "memory_item", 1)
            .await
            .unwrap();

        let passes = Arc::new(AtomicUsize::new(0));
        let passes_in_hook = passes.clone();
        let pipeline_in_hook = pipeline.clone();
        let outcome = pipeline
            .recover_and_catch_up(
                "gap_recovery",
                "memory_item",
                CatchUpBudget::new(Duration::from_secs(30), 50),
                std::future::pending(),
                |_| async { Ok(()) },
                move || {
                    passes_in_hook.fetch_add(1, Ordering::SeqCst);
                    let pipeline = pipeline_in_hook.clone();
                    async move {
                        assert_eq!(
                            pipeline.catch_up_metrics().state,
                            DeliveryState::Backfilling,
                            "the backfill state is published while the pass runs"
                        );
                        Ok(())
                    }
                },
            )
            .await
            .unwrap();

        assert!(outcome.full_pass_ran);
        assert_eq!(passes.load(Ordering::SeqCst), 1);
        assert!(outcome.drained);
        assert_eq!(outcome.cursor, head + 1);
        assert_eq!(
            pipeline
                .get_cursor("gap_recovery", "memory_item")
                .await
                .unwrap(),
            head + 1
        );
        assert_eq!(pipeline.catch_up_metrics().full_passes, 1);

        let again = pipeline
            .recover_and_catch_up(
                "gap_recovery",
                "memory_item",
                CatchUpBudget::default(),
                std::future::pending(),
                |_| async { Ok(()) },
                || async { Err::<(), _>(SurrealError::Query("a second full pass ran".into())) },
            )
            .await
            .unwrap();
        assert!(!again.full_pass_ran);
        assert_eq!(passes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_retention_gap_without_a_full_pass_stays_a_typed_error() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());
        seed_memory_items(&engine, 2).await;
        pipeline
            .advance_cursor("gap_plain", "memory_item", 1)
            .await
            .unwrap();

        let error = pipeline
            .catch_up(
                "gap_plain",
                "memory_item",
                CatchUpBudget::default(),
                std::future::pending(),
                |_| async { Ok(()) },
            )
            .await
            .expect_err("a gap must not be skipped without an authoritative pass");
        assert!(matches!(error, SurrealError::RetentionGap { .. }));
        assert_eq!(
            pipeline
                .get_cursor("gap_plain", "memory_item")
                .await
                .unwrap(),
            1,
            "the cursor is untouched when no full pass runs"
        );
        assert_eq!(
            pipeline.catch_up_metrics().state,
            DeliveryState::Gap,
            "the gap is published even when it cannot be recovered"
        );
    }

    #[tokio::test]
    async fn a_gap_with_nothing_retained_resets_the_cursor_after_the_full_pass() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());
        // A table without a CHANGEFEED retains nothing: `SHOW CHANGES` is empty
        // even though a cursor row exists. (A migrated table cannot reach this
        // state on the isolated store: its schema statements are themselves
        // changefeed entries.)
        engine
            .execute_with("DEFINE TABLE plain_catchup;", vec![])
            .await
            .unwrap();
        pipeline
            .advance_cursor("gap_empty", "plain_catchup", 5)
            .await
            .unwrap();

        let passes = Arc::new(AtomicUsize::new(0));
        let passes_in_hook = passes.clone();
        let outcome = pipeline
            .recover_and_catch_up(
                "gap_empty",
                "plain_catchup",
                CatchUpBudget::default(),
                std::future::pending(),
                |_| async { Ok(()) },
                move || {
                    passes_in_hook.fetch_add(1, Ordering::SeqCst);
                    async { Ok(()) }
                },
            )
            .await
            .unwrap();

        assert!(outcome.full_pass_ran);
        assert!(outcome.drained);
        assert_eq!(
            outcome.cursor, 0,
            "the cursor row is dropped, not stuck below a head that does not exist"
        );
        assert_eq!(passes.load(Ordering::SeqCst), 1);
        assert_eq!(
            pipeline
                .get_cursor("gap_empty", "plain_catchup")
                .await
                .unwrap(),
            0
        );
        assert_eq!(pipeline.catch_up_metrics().state, DeliveryState::CaughtUp);
    }

    #[test]
    fn malformed_versionstamps_are_errors_never_a_cursor_fallback() {
        let entry = |json: Json| versionstamp_of_json(&json, "memory_item");

        assert_eq!(
            entry(serde_json::json!({"versionstamp": 42})).unwrap(),
            42
        );
        assert_eq!(
            entry(serde_json::json!({"versionstamp": "42"})).unwrap(),
            42
        );
        for malformed in [
            serde_json::json!({}),
            serde_json::json!({"versionstamp": -1}),
            serde_json::json!({"versionstamp": "not-a-number"}),
            serde_json::json!({"versionstamp": null}),
            serde_json::json!({"versionstamp": [1]}),
        ] {
            assert!(
                entry(malformed.clone()).is_err(),
                "must reject {malformed}"
            );
        }
    }

    #[test]
    fn table_identifiers_are_validated_before_interpolation() {
        assert!(changefeed_table_identifier("memory_item").is_ok());
        for invalid in ["", "memory item", "memory; DROP TABLE x", "a-b"] {
            assert!(changefeed_table_identifier(invalid).is_err());
        }
    }

    fn sample_value(samples: &[MetricSample], name: &str) -> Option<MetricValue> {
        samples
            .iter()
            .find(|sample| sample.name == name)
            .map(|sample| sample.value)
    }

    #[test]
    fn the_forwarder_emits_counter_deltas_and_absolute_gauges() {
        let mut forwarder = CatchUpMetricsForwarder::new();
        let first = CatchUpMetrics {
            runs: 2,
            pages: 3,
            processed: 7,
            quarantined: 1,
            full_passes: 1,
            cursor_age_seconds: 12,
            cursor_present: true,
            state: DeliveryState::Behind,
        };
        let samples = forwarder.observe(first);
        assert_eq!(
            sample_value(&samples, metric_names::RUNS),
            Some(MetricValue::Counter(2))
        );
        assert_eq!(
            sample_value(&samples, metric_names::PAGES),
            Some(MetricValue::Counter(3))
        );
        assert_eq!(
            sample_value(&samples, metric_names::PROCESSED),
            Some(MetricValue::Counter(7))
        );
        assert_eq!(
            sample_value(&samples, metric_names::QUARANTINED),
            Some(MetricValue::Counter(1))
        );
        assert_eq!(
            sample_value(&samples, metric_names::FULL_PASSES),
            Some(MetricValue::Counter(1))
        );
        assert_eq!(
            sample_value(&samples, metric_names::CURSOR_AGE_SECONDS),
            Some(MetricValue::Gauge(12))
        );
        assert_eq!(
            sample_value(&samples, metric_names::DEGRADED),
            Some(MetricValue::Gauge(1))
        );

        let second = CatchUpMetrics {
            runs: 5,
            pages: 3,
            processed: 10,
            quarantined: 1,
            full_passes: 2,
            cursor_age_seconds: 4,
            cursor_present: true,
            state: DeliveryState::CaughtUp,
        };
        let samples = forwarder.observe(second);
        assert_eq!(
            sample_value(&samples, metric_names::RUNS),
            Some(MetricValue::Counter(3)),
            "a counter is forwarded as its delta"
        );
        assert_eq!(
            sample_value(&samples, metric_names::PAGES),
            Some(MetricValue::Counter(0)),
            "an unchanged counter forwards a zero delta"
        );
        assert_eq!(
            sample_value(&samples, metric_names::PROCESSED),
            Some(MetricValue::Counter(3))
        );
        assert_eq!(
            sample_value(&samples, metric_names::QUARANTINED),
            Some(MetricValue::Counter(0))
        );
        assert_eq!(
            sample_value(&samples, metric_names::FULL_PASSES),
            Some(MetricValue::Counter(1))
        );
        assert_eq!(
            sample_value(&samples, metric_names::CURSOR_AGE_SECONDS),
            Some(MetricValue::Gauge(4)),
            "a gauge is absolute, not a delta"
        );
        assert_eq!(
            sample_value(&samples, metric_names::DEGRADED),
            Some(MetricValue::Gauge(0))
        );
    }

    #[test]
    fn the_forwarder_reports_an_unknown_cursor_age_as_minus_one() {
        let mut forwarder = CatchUpMetricsForwarder::new();
        let samples = forwarder.observe(CatchUpMetrics::default());
        assert_eq!(
            sample_value(&samples, metric_names::CURSOR_AGE_SECONDS),
            Some(MetricValue::Gauge(-1)),
            "a consumer without a cursor row must not look freshly advanced"
        );
        assert_eq!(
            sample_value(&samples, metric_names::DEGRADED),
            Some(MetricValue::Gauge(0))
        );
    }

    #[test]
    fn the_forwarder_saturates_a_stale_snapshot() {
        let mut forwarder = CatchUpMetricsForwarder::new();
        forwarder.observe(CatchUpMetrics {
            runs: 5,
            ..CatchUpMetrics::default()
        });
        let samples = forwarder.observe(CatchUpMetrics {
            runs: 3,
            ..CatchUpMetrics::default()
        });
        assert_eq!(
            sample_value(&samples, metric_names::RUNS),
            Some(MetricValue::Counter(0)),
            "a stale snapshot must not underflow the counter delta"
        );
    }

    fn batch(versionstamp: u64, changes: usize) -> ChangefeedBatch {
        ChangefeedBatch {
            versionstamp,
            changes: vec![serde_json::json!({ "op": "CREATE" }); changes],
        }
    }

    #[test]
    fn a_backlog_page_counts_entries_and_changes() {
        let page = vec![batch(10, 2), batch(12, 1)];
        let mut count = BacklogCount::default();
        assert_eq!(
            fold_backlog_page(&mut count, &page, 10).map_err(|error| error.kind()),
            Ok(Some(13))
        );
        assert_eq!(count.entries, 2);
        assert_eq!(count.changes, 3);
        assert_eq!(count.head, Some(12));
        assert_eq!(count.pages, 1);
        assert_eq!(count.gauge_value(), 2);
    }

    #[test]
    fn a_backlog_page_below_the_requested_versionstamp_is_an_error() {
        let page = vec![batch(4, 1)];
        let mut count = BacklogCount::default();
        assert_eq!(
            fold_backlog_page(&mut count, &page, 5).map_err(|error| error.kind()),
            Err("query")
        );
        assert_eq!(count.entries, 0, "a rejected page is not counted");
    }

    #[test]
    fn the_backlog_stops_at_the_maximum_versionstamp() {
        let page = vec![batch(u64::MAX, 1)];
        let mut count = BacklogCount::default();
        assert_eq!(
            fold_backlog_page(&mut count, &page, u64::MAX).map_err(|error| error.kind()),
            Ok(None)
        );
        assert_eq!(count.entries, 1);
    }

    #[test]
    fn an_empty_backlog_page_is_exhausted() {
        let mut count = BacklogCount::default();
        assert_eq!(
            fold_backlog_page(&mut count, &[], 7).map_err(|error| error.kind()),
            Ok(None)
        );
        assert_eq!(count.pages, 0);
    }

    #[tokio::test]
    async fn backlog_count_matches_the_entries_a_full_read_returns() -> SurrealResult<()> {
        let engine = SurrealEngine::open_isolated().await?;
        let pipeline = ChangefeedPipeline::new(engine.clone());
        seed_memory_items(&engine, 3).await;

        let expected = pipeline.read_changes_since("memory_item", 0, 500).await?;
        let expected_head = expected.iter().map(|batch| batch.versionstamp).max();
        let expected_changes: u64 = expected
            .iter()
            .map(|batch| u64::try_from(batch.changes.len()).unwrap_or(u64::MAX))
            .sum();
        let count = pipeline
            .backlog_count("backlog_consumer", "memory_item")
            .await?;
        assert_eq!(count.cursor, 0);
        assert_eq!(
            count.entries,
            u64::try_from(expected.len()).unwrap_or(u64::MAX)
        );
        assert_eq!(count.changes, expected_changes);
        assert_eq!(count.head, expected_head);
        Ok(())
    }
}
