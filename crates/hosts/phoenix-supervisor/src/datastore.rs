//! The supervisor's datastore handle, opened at most once and only when first
//! needed.
//!
//! `phoenix service run` used to perform a full repository open (connect,
//! migration preflight, owner repair) before it spawned the server child, so a
//! slow or migration-pending datastore delayed every service start by seconds.
//! The supervisor only needs the store for recovery actions and escalation
//! journal writes, so the open is deferred to the first of those uses.
//!
//! A successful open is kept for the life of the handle. A failed sequence is
//! not: it is logged with its context, the current use keeps the documented
//! no-store fallback, and the next use tries again - the failure may be a
//! transient conflict with the server child's own repository open during an
//! upgrade.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use phoenix_storage_surrealdb::Store;

/// Attempts one [`LazyStore::get`] makes before it reports the store as
/// unavailable for that use.
///
/// The first open after a binary upgrade races the server child's own
/// repository open: the migration DDL retries transient metadata conflicts,
/// but the migration ledger write and the owner-repair marker writes have no
/// such retry. A couple of spaced attempts let the child's write land first
/// instead of remembering a lost race for the whole supervisor generation.
const OPEN_ATTEMPTS: u32 = 3;

/// Delay before the next attempt; doubles per attempt.
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(200);

/// A future that opens the datastore, resolving the store or a
/// human-readable failure the caller logs with its context.
pub type StoreOpenFuture = Pin<Box<dyn Future<Output = Result<Arc<Store>, String>> + Send>>;

/// Opens the datastore. The host injects this so the supervisor does not
/// depend on how the store is configured or opened.
pub type StoreOpener = Arc<dyn Fn() -> StoreOpenFuture + Send + Sync>;

/// Every attempt of one open sequence failed. Deliberately not cached: it only
/// ends the sequence, and the next use starts a new one.
struct OpenAttemptsExhausted;

/// A datastore handle that is opened at most once, on first use.
///
/// A successful open is cached; a failed sequence is not, so a later use can
/// recover from a transient failure. While the store is unavailable every
/// recovery action keeps its documented no-store fallback and escalations
/// still land in the journal and service log.
#[derive(Clone)]
pub struct LazyStore {
    inner: Arc<LazyStoreInner>,
}

struct LazyStoreInner {
    cell: tokio::sync::OnceCell<Option<Arc<Store>>>,
    opener: Option<StoreOpener>,
}

impl LazyStore {
    /// A handle over an already-decided store (opened by the host, or `None`).
    #[must_use]
    pub fn ready(store: Option<Arc<Store>>) -> Self {
        Self {
            inner: Arc::new(LazyStoreInner {
                // `new_with(Some(value))` marks the cell initialized to value.
                cell: tokio::sync::OnceCell::new_with(Some(store)),
                opener: None,
            }),
        }
    }

    /// A handle that opens the store on first use.
    #[must_use]
    pub fn lazy(opener: StoreOpener) -> Self {
        Self {
            inner: Arc::new(LazyStoreInner {
                cell: tokio::sync::OnceCell::new(),
                opener: Some(opener),
            }),
        }
    }

    /// The store, opening it on first use.
    ///
    /// Concurrent callers share one attempt sequence. A success is kept for
    /// the life of the handle. When every attempt fails, the failure is logged
    /// and this call resolves to `None` - the documented no-store path - while
    /// the next call starts a fresh sequence.
    pub async fn get(&self) -> Option<Arc<Store>> {
        let opened = self
            .inner
            .cell
            .get_or_try_init(|| async {
                let Some(opener) = &self.inner.opener else {
                    return Ok(None);
                };
                let mut delay = OPEN_RETRY_DELAY;
                for attempt in 1..=OPEN_ATTEMPTS {
                    match opener().await {
                        Ok(store) => return Ok(Some(store)),
                        Err(error) => tracing::warn!(
                            %error,
                            attempt,
                            attempts = OPEN_ATTEMPTS,
                            "the supervisor datastore could not be opened"
                        ),
                    }
                    if attempt < OPEN_ATTEMPTS {
                        tokio::time::sleep(delay).await;
                        delay = delay.saturating_mul(2);
                    }
                }
                tracing::warn!(
                    "the supervisor datastore stays unavailable for this use; recovery actions \
                     keep their no-store fallbacks and escalations stay in the journal and \
                     service log"
                );
                Err(OpenAttemptsExhausted)
            })
            .await;
        match opened {
            Ok(decided) => decided.clone(),
            Err(OpenAttemptsExhausted) => None,
        }
    }

    /// The store only if it is already decided; never opens it and never
    /// waits. For paths that must not delay the server spawn.
    #[must_use]
    pub fn peek(&self) -> Option<Arc<Store>> {
        self.inner.cell.get().cloned().flatten()
    }
}

impl std::fmt::Debug for LazyStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LazyStore")
            .field("opened", &self.inner.cell.get().is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn failing_opener(calls: Arc<AtomicUsize>, message: &'static str) -> StoreOpener {
        Arc::new(move || -> StoreOpenFuture {
            let calls = calls.clone();
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Err(message.to_string())
            })
        })
    }

    #[tokio::test]
    async fn a_failed_open_is_bounded_and_retried_on_the_next_use() {
        let calls = Arc::new(AtomicUsize::new(0));
        let store = LazyStore::lazy(failing_opener(calls.clone(), "no datastore"));
        assert!(store.get().await.is_none());
        assert_eq!(
            calls.load(Ordering::SeqCst),
            OPEN_ATTEMPTS as usize,
            "one use makes the bounded number of attempts"
        );
        assert!(store.get().await.is_none());
        assert_eq!(
            calls.load(Ordering::SeqCst),
            (OPEN_ATTEMPTS * 2) as usize,
            "a failed open is not cached forever: the next use retries"
        );
    }

    #[tokio::test]
    async fn a_cancelled_open_does_not_poison_the_handle() {
        // The first attempt never completes and is cancelled by the timeout,
        // like a recovery pass abandoned by a stop request.
        let calls = Arc::new(AtomicUsize::new(0));
        let opener: StoreOpener = {
            let calls = calls.clone();
            Arc::new(move || -> StoreOpenFuture {
                let attempt = calls.fetch_add(1, Ordering::SeqCst) + 1;
                Box::pin(async move {
                    if attempt == 1 {
                        std::future::pending::<()>().await;
                    }
                    Err("no datastore".to_string())
                })
            })
        };
        let store = LazyStore::lazy(opener);
        let cancelled = tokio::time::timeout(Duration::from_millis(100), store.get()).await;
        assert!(cancelled.is_err(), "the first open never completes");
        assert!(store.get().await.is_none());
        assert!(
            calls.load(Ordering::SeqCst) > 1,
            "the cancelled sequence left the handle usable for another open"
        );
    }

    #[test]
    fn peeking_never_opens_the_store() {
        let calls = Arc::new(AtomicUsize::new(0));
        let store = LazyStore::lazy(failing_opener(calls.clone(), "no datastore"));
        assert!(store.peek().is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_ready_store_needs_no_opener() {
        assert!(LazyStore::ready(None).peek().is_none());
    }

    /// The lazy open races the server child's own open of the same fresh
    /// database (the upgrade case). A lost attempt must be retried, never
    /// cached as "no store" for the rest of the generation.
    ///
    /// DB-backed: run under `powershell/tests/Run-IsolatedDbTests.ps1`.
    #[tokio::test]
    async fn a_lazy_open_racing_the_childs_open_still_yields_a_store(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let config = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()?;
        // The server child opens the same fresh database concurrently.
        let child_config = config.clone();
        let child = tokio::spawn(async move {
            phoenix_storage_surrealdb::SurrealRepositories::open(
                &child_config,
                phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
            )
            .await
        });
        let calls = Arc::new(AtomicUsize::new(0));
        let opener: StoreOpener = {
            let calls = calls.clone();
            let opener_config = config.clone();
            Arc::new(move || {
                let config = opener_config.clone();
                let attempt = calls.fetch_add(1, Ordering::SeqCst) + 1;
                Box::pin(async move {
                    // The first attempt stands in for losing the race.
                    if attempt == 1 {
                        return Err("simulated lost race".to_string());
                    }
                    phoenix_storage_surrealdb::SurrealRepositories::open(
                        &config,
                        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
                    )
                    .await
                    .map(|repositories| {
                        Arc::new(
                            repositories
                                .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
                        )
                    })
                    .map_err(|error| error.to_string())
                })
            })
        };
        let store = LazyStore::lazy(opener);
        assert!(
            store.get().await.is_some(),
            "a racing open must be retried, not cached as unavailable"
        );
        assert!(
            calls.load(Ordering::SeqCst) >= 2,
            "the retry ran after the simulated loss"
        );
        let child_opened = child.await?;
        if let Err(error) = child_opened {
            // The child may lose the same race; in production the supervisor
            // restarts it. The database must stay usable afterwards.
            tracing::debug!(%error, "the racing store child lost the first open attempt");
            phoenix_storage_surrealdb::SurrealRepositories::open(
                &config,
                phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
            )
            .await?;
        }
        Ok(())
    }
}
