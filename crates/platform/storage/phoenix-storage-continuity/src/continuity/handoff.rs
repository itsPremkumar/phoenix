use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// Default number of session snapshots kept at once.
const DEFAULT_MAX_ENTRIES: usize = 128;

/// Default heap budget for the retained snapshots. A snapshot carries a
/// scratchpad, so the byte cap matters as much as the entry count.
const DEFAULT_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Default lifetime of a snapshot: a handoff older than this is stale and is
/// dropped even if nothing else is captured.
const DEFAULT_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// A source of monotonic time, injected so tests never sleep.
type HandoffClock = Arc<dyn Fn() -> Instant + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub session_id: String,
    pub user_id: String,
    pub workspace_id: String,
    pub active_project_id: Option<String>,
    pub thought_scratchpad: String,
    pub active_subagent_ids: Vec<String>,
    pub pending_approval_ids: Vec<String>,
    pub client_device_info: String,
    pub captured_at: DateTime<Utc>,
}

/// Retention limits for [`SessionHandoffManager`].
#[derive(Debug, Clone, Copy)]
struct HandoffLimits {
    max_entries: usize,
    max_bytes: usize,
    ttl: Duration,
}

impl Default for HandoffLimits {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_ENTRIES,
            max_bytes: DEFAULT_MAX_BYTES,
            ttl: DEFAULT_TTL,
        }
    }
}

struct StoredSnapshot {
    snapshot: SessionSnapshot,
    stored_at: Instant,
    /// Monotonic capture order; the eviction victim is the smallest value.
    sequence: u64,
    /// Approximate heap footprint, counted against `max_bytes`.
    bytes: usize,
}

#[derive(Default)]
struct HandoffState {
    entries: HashMap<String, StoredSnapshot>,
    total_bytes: usize,
    sequence: u64,
}

impl HandoffState {
    /// Drop every snapshot older than `ttl` and return how many were removed.
    fn remove_expired(&mut self, now: Instant, ttl: Duration) -> usize {
        let expired: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| now.saturating_duration_since(entry.stored_at) >= ttl)
            .map(|(session_id, _)| session_id.clone())
            .collect();
        for session_id in &expired {
            if let Some(removed) = self.entries.remove(session_id) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }
        expired.len()
    }

    /// Evict the oldest snapshots until the entry and byte budgets hold. A
    /// single snapshot larger than `max_bytes` is kept: rejecting it outright
    /// would lose the handoff the caller just captured.
    fn enforce_limits(&mut self, limits: HandoffLimits) {
        while self.entries.len() > limits.max_entries
            || (self.total_bytes > limits.max_bytes && self.entries.len() > 1)
        {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.sequence)
                .map(|(session_id, _)| session_id.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }
    }

    fn remove(&mut self, session_id: &str) -> Option<StoredSnapshot> {
        let removed = self.entries.remove(session_id)?;
        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        Some(removed)
    }
}

/// Keeps the latest handoff snapshot per session under a bounded, expiring
/// store. A snapshot is dropped when it is restored, when its session closes,
/// when it expires, or when the entry/byte budget forces out the oldest one.
#[derive(Clone)]
pub struct SessionHandoffManager {
    state: Arc<RwLock<HandoffState>>,
    limits: HandoffLimits,
    clock: HandoffClock,
}

impl fmt::Debug for SessionHandoffManager {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionHandoffManager")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl Default for SessionHandoffManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionHandoffManager {
    pub fn new() -> Self {
        Self::with_limits_and_clock(HandoffLimits::default(), Arc::new(Instant::now))
    }

    fn with_limits_and_clock(limits: HandoffLimits, clock: HandoffClock) -> Self {
        Self {
            state: Arc::new(RwLock::new(HandoffState::default())),
            limits,
            clock,
        }
    }

    pub async fn capture_snapshot(&self, snapshot: SessionSnapshot) {
        let bytes = snapshot_size(&snapshot);
        let now = (self.clock)();
        let mut state = self.state.write().await;
        state.remove_expired(now, self.limits.ttl);
        drop(state.remove(&snapshot.session_id));
        state.sequence = state.sequence.wrapping_add(1);
        let sequence = state.sequence;
        state.total_bytes = state.total_bytes.saturating_add(bytes);
        state.entries.insert(
            snapshot.session_id.clone(),
            StoredSnapshot {
                snapshot,
                stored_at: now,
                sequence,
                bytes,
            },
        );
        state.enforce_limits(self.limits);
    }

    /// Return the snapshot for `session_id` and forget it: a handoff is
    /// consumed once it has been restored.
    pub async fn restore_session(&self, session_id: &str) -> Option<SessionSnapshot> {
        let now = (self.clock)();
        let mut state = self.state.write().await;
        state.remove_expired(now, self.limits.ttl);
        state.remove(session_id).map(|entry| entry.snapshot)
    }

    pub async fn list_user_sessions(&self, user_id: &str) -> Vec<SessionSnapshot> {
        let now = (self.clock)();
        let mut state = self.state.write().await;
        state.remove_expired(now, self.limits.ttl);
        state
            .entries
            .values()
            .filter(|entry| entry.snapshot.user_id == user_id)
            .map(|entry| entry.snapshot.clone())
            .collect()
    }

    /// Forget the snapshot of a session that has closed. Returns whether one
    /// was retained.
    pub async fn remove_session(&self, session_id: &str) -> bool {
        let mut state = self.state.write().await;
        state.remove(session_id).is_some()
    }

    #[cfg(test)]
    async fn len(&self) -> usize {
        self.state.read().await.entries.len()
    }

    #[cfg(test)]
    async fn total_bytes(&self) -> usize {
        self.state.read().await.total_bytes
    }
}

/// Approximate heap footprint of a snapshot: the fixed struct plus the
/// contents of every owned string and vector element.
fn snapshot_size(snapshot: &SessionSnapshot) -> usize {
    let strings = snapshot.session_id.len()
        + snapshot.user_id.len()
        + snapshot.workspace_id.len()
        + snapshot.active_project_id.as_deref().map_or(0, str::len)
        + snapshot.thought_scratchpad.len()
        + snapshot.client_device_info.len();
    let elements = snapshot
        .active_subagent_ids
        .iter()
        .map(String::len)
        .sum::<usize>()
        + snapshot
            .pending_approval_ids
            .iter()
            .map(String::len)
            .sum::<usize>();
    std::mem::size_of::<SessionSnapshot>() + strings + elements
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    struct FakeClock {
        base: Instant,
        offset_ms: AtomicU64,
    }

    impl FakeClock {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                base: Instant::now(),
                offset_ms: AtomicU64::new(0),
            })
        }

        fn advance(&self, duration: Duration) {
            self.offset_ms
                .fetch_add(duration.as_millis() as u64, Ordering::SeqCst);
        }

        fn now(&self) -> Instant {
            self.base + Duration::from_millis(self.offset_ms.load(Ordering::SeqCst))
        }
    }

    fn manager(limits: HandoffLimits) -> (SessionHandoffManager, Arc<FakeClock>) {
        let clock = FakeClock::new();
        let handle: HandoffClock = {
            let clock = Arc::clone(&clock);
            Arc::new(move || clock.now())
        };
        (
            SessionHandoffManager::with_limits_and_clock(limits, handle),
            clock,
        )
    }

    fn snapshot(session_id: &str, scratchpad: &str) -> SessionSnapshot {
        SessionSnapshot {
            session_id: session_id.into(),
            user_id: "user-1".into(),
            workspace_id: "workspace-1".into(),
            active_project_id: Some("project-1".into()),
            thought_scratchpad: scratchpad.into(),
            active_subagent_ids: vec!["subagent-1".into()],
            pending_approval_ids: vec!["approval-1".into()],
            client_device_info: "device-1".into(),
            captured_at: Utc::now(),
        }
    }

    fn limits(max_entries: usize, max_bytes: usize, ttl: Duration) -> HandoffLimits {
        HandoffLimits {
            max_entries,
            max_bytes,
            ttl,
        }
    }

    #[tokio::test]
    async fn restoring_a_snapshot_removes_it() {
        let (manager, _) = manager(HandoffLimits::default());
        manager.capture_snapshot(snapshot("s1", "notes")).await;

        let restored = manager.restore_session("s1").await;
        assert_eq!(
            restored
                .as_ref()
                .map(|snapshot| snapshot.session_id.as_str()),
            Some("s1")
        );
        assert!(
            manager.restore_session("s1").await.is_none(),
            "a restored handoff is consumed, not kept forever"
        );
        assert_eq!(manager.len().await, 0);
        assert_eq!(manager.total_bytes().await, 0);
    }

    #[tokio::test]
    async fn the_entry_cap_evicts_the_oldest_snapshot() {
        let (manager, _) = manager(limits(2, usize::MAX, Duration::from_secs(60)));
        for session_id in ["s1", "s2", "s3"] {
            manager
                .capture_snapshot(snapshot(session_id, "notes"))
                .await;
        }

        assert_eq!(manager.len().await, 2);
        assert!(
            manager.restore_session("s1").await.is_none(),
            "the oldest snapshot is evicted first"
        );
        assert!(manager.restore_session("s2").await.is_some());
        assert!(manager.restore_session("s3").await.is_some());
    }

    #[tokio::test]
    async fn the_byte_cap_evicts_until_the_budget_holds() {
        let first = snapshot("s1", &"a".repeat(400));
        let second = snapshot("s2", &"b".repeat(400));
        let budget = snapshot_size(&first) + 100;
        let (manager, _) = manager(limits(10, budget, Duration::from_secs(60)));

        manager.capture_snapshot(first).await;
        manager.capture_snapshot(second).await;

        assert_eq!(manager.len().await, 1);
        assert!(manager.restore_session("s1").await.is_none());
        assert!(manager.restore_session("s2").await.is_some());
        assert_eq!(manager.total_bytes().await, 0);
    }

    #[tokio::test]
    async fn a_snapshot_larger_than_the_byte_budget_is_still_kept() {
        let big = snapshot("big", &"a".repeat(400));
        let (manager, _) = manager(limits(10, 1, Duration::from_secs(60)));

        manager.capture_snapshot(big).await;

        assert_eq!(manager.len().await, 1);
        assert!(manager.restore_session("big").await.is_some());
    }

    #[tokio::test]
    async fn expired_snapshots_are_not_restored_or_listed() {
        let (manager, clock) = manager(limits(10, usize::MAX, Duration::from_secs(30)));
        manager.capture_snapshot(snapshot("s1", "notes")).await;

        clock.advance(Duration::from_secs(30));

        assert!(manager.restore_session("s1").await.is_none());
        assert_eq!(manager.len().await, 0);

        manager.capture_snapshot(snapshot("s2", "notes")).await;
        clock.advance(Duration::from_secs(31));
        assert!(manager.list_user_sessions("user-1").await.is_empty());
        assert_eq!(manager.len().await, 0);
        assert_eq!(manager.total_bytes().await, 0);
    }

    #[tokio::test]
    async fn capturing_purges_expired_snapshots() {
        let (manager, clock) = manager(limits(10, usize::MAX, Duration::from_secs(30)));
        manager.capture_snapshot(snapshot("s1", "notes")).await;
        clock.advance(Duration::from_secs(31));
        manager.capture_snapshot(snapshot("s2", "notes")).await;

        assert_eq!(manager.len().await, 1);
        assert!(manager.restore_session("s1").await.is_none());
        assert!(manager.restore_session("s2").await.is_some());
    }

    #[tokio::test]
    async fn closing_a_session_removes_its_snapshot() {
        let (manager, _) = manager(HandoffLimits::default());
        manager.capture_snapshot(snapshot("s1", "notes")).await;

        assert!(manager.remove_session("s1").await);
        assert!(!manager.remove_session("s1").await);
        assert!(manager.restore_session("s1").await.is_none());
        assert_eq!(manager.len().await, 0);
    }
}
