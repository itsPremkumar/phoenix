//! Poll-based change detection for model configuration files.
//!
//! A dedicated thread samples `(len, mtime)` every 250 ms. A change is applied
//! only after the metadata has been stable across two consecutive polls and a
//! 1 s debounce has elapsed; a SHA-256 equality gate then suppresses no-op
//! rewrites. Cancellation is cooperative via `CancellationToken`, and
//! [`WatchHandle`] joins its thread on drop.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use tokio_util::sync::CancellationToken;

use super::loader::{sha256_hex, ReloadReport, MAX_CONFIG_BYTES};
use super::locator::{unix_millis, SourceSet};

pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(250);
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(1_000);

/// Cheap metadata signature used for the first change gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileMeta {
    pub len: u64,
    pub mtime_ms: u64,
}

/// One sample of every source; `None` means the file was absent.
pub type Signature = BTreeMap<PathBuf, Option<FileMeta>>;

/// The seam between the watcher and the service that installs new snapshots.
pub trait ReloadSink: Send + Sync {
    /// Hashes of the currently applied snapshot, from its provenance.
    fn current_hashes(&self) -> BTreeMap<PathBuf, String>;
    /// Parse off-lock and swap atomically; report the outcome.
    fn reload(&self) -> ReloadReport;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchParams {
    pub poll_interval: Duration,
    pub debounce: Duration,
}

impl Default for WatchParams {
    fn default() -> Self {
        Self {
            poll_interval: DEFAULT_POLL_INTERVAL,
            debounce: DEFAULT_DEBOUNCE,
        }
    }
}

/// Take one metadata sample. I/O failures are reported as absence; the next
/// poll re-samples, so a transient error cannot trigger a reload by itself.
#[must_use]
pub fn signature(paths: &[PathBuf]) -> Signature {
    paths
        .iter()
        .map(|path| {
            let meta = std::fs::metadata(path).ok().map(|metadata| FileMeta {
                len: metadata.len(),
                mtime_ms: unix_millis(metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH)),
            });
            (path.clone(), meta)
        })
        .collect()
}

fn read_bounded(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= MAX_CONFIG_BYTES).then_some(bytes)
}

fn hashes_for(paths: &[PathBuf]) -> BTreeMap<PathBuf, String> {
    paths
        .iter()
        .map(|path| {
            let hash = read_bounded(path)
                .map(|bytes| sha256_hex(&bytes))
                .unwrap_or_default();
            (path.clone(), hash)
        })
        .collect()
}

fn watch_loop(
    paths: &[PathBuf],
    cancel: &CancellationToken,
    sink: &dyn ReloadSink,
    params: WatchParams,
) {
    let mut baseline = signature(paths);
    let mut pending: Option<(Signature, Instant)> = None;

    while !cancel.is_cancelled() {
        thread::sleep(params.poll_interval);
        if cancel.is_cancelled() {
            break;
        }

        let observed = signature(paths);
        if observed == baseline {
            pending = None;
            continue;
        }

        match pending.take() {
            None => pending = Some((observed, Instant::now())),
            Some((previous, since)) => {
                if previous != observed {
                    // Metadata moved again: restart both the stability check
                    // and the debounce window.
                    pending = Some((observed, Instant::now()));
                    continue;
                }
                if since.elapsed() < params.debounce {
                    pending = Some((previous, since));
                    continue;
                }

                pending = None;
                baseline = observed;
                if hashes_for(paths) != sink.current_hashes() {
                    let report = sink.reload();
                    if !report.status.is_applied() {
                        tracing::warn!(
                            status = report.status.as_str(),
                            generation = report.generation,
                            "model configuration reload did not apply"
                        );
                    }
                }
            }
        }
    }
}

/// Owns the polling thread. Dropping it cancels and joins the thread.
#[derive(Debug)]
pub struct WatchHandle {
    cancel: CancellationToken,
    thread: Option<JoinHandle<()>>,
}

impl WatchHandle {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_some_and(JoinHandle::is_finished)
    }

    #[must_use]
    pub fn token(&self) -> &CancellationToken {
        &self.cancel
    }
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.thread.take() {
            if handle.join().is_err() {
                tracing::warn!("model config watcher thread panicked");
            }
        }
    }
}

/// Start a watcher for the given sources. The caller keeps the returned handle
/// alive for as long as watching is desired.
pub fn spawn_watcher(
    sources: SourceSet,
    cancel: CancellationToken,
    sink: Arc<dyn ReloadSink>,
    params: WatchParams,
) -> WatchHandle {
    let SourceSet {
        models,
        providers,
        operator,
        ..
    } = sources;
    let paths = vec![models, providers, operator];
    let thread_cancel = cancel.clone();
    let thread = match thread::Builder::new()
        .name("phoenix-model-config-watch".to_string())
        .spawn(move || watch_loop(&paths, &thread_cancel, sink.as_ref(), params))
    {
        Ok(handle) => Some(handle),
        Err(error) => {
            tracing::error!(%error, "failed to spawn model config watcher thread");
            None
        }
    };
    WatchHandle { cancel, thread }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::RwLock;

    use crate::model_config::loader::LoadStatus;

    struct CountingSink {
        calls: Arc<AtomicUsize>,
        hashes: Arc<RwLock<BTreeMap<PathBuf, String>>>,
    }

    impl ReloadSink for CountingSink {
        fn current_hashes(&self) -> BTreeMap<PathBuf, String> {
            self.hashes
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        }

        fn reload(&self) -> ReloadReport {
            self.calls.fetch_add(1, Ordering::SeqCst);
            ReloadReport::new(
                LoadStatus::Applied { generation: 2 },
                Vec::new(),
                SystemTime::now(),
            )
        }
    }

    fn seed(dir: &Path) -> Vec<PathBuf> {
        std::fs::create_dir_all(dir).expect("create dir");
        let mut paths = Vec::new();
        for name in ["models.toml", "providers.toml", "operator.toml"] {
            let path = dir.join(name);
            std::fs::write(&path, "schema_version = 1\n").expect("write file");
            paths.push(path);
        }
        paths
    }

    fn params() -> WatchParams {
        WatchParams {
            poll_interval: Duration::from_millis(20),
            debounce: Duration::from_millis(120),
        }
    }

    #[test]
    fn change_waits_for_debounce_and_stable_metadata() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let paths = seed(temp.path());
        let calls = Arc::new(AtomicUsize::new(0));
        let sink = Arc::new(CountingSink {
            calls: Arc::clone(&calls),
            hashes: Arc::new(RwLock::new(BTreeMap::new())),
        });
        let handle = spawn_watcher(
            SourceSet {
                models: paths[0].clone(),
                providers: paths[1].clone(),
                operator: paths[2].clone(),
                provenance: BTreeMap::new(),
            },
            CancellationToken::new(),
            sink,
            params(),
        );

        thread::sleep(Duration::from_millis(40));
        std::fs::write(&paths[0], "schema_version = 2\n").expect("change file");
        thread::sleep(Duration::from_millis(60));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "debounce must not be bypassed"
        );
        thread::sleep(Duration::from_millis(350));
        assert!(
            calls.load(Ordering::SeqCst) >= 1,
            "stable change must reload"
        );
        handle.cancel();
    }

    #[test]
    fn identical_hash_suppresses_reload() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let paths = seed(temp.path());
        let contents = std::fs::read(&paths[0]).expect("read file");
        // The applied snapshot records a stamp for every source, so the gate
        // compares complete maps rather than a single path.
        let hashes = paths
            .iter()
            .map(|path| {
                let bytes = std::fs::read(path).expect("read seed file");
                (path.clone(), sha256_hex(&bytes))
            })
            .collect::<BTreeMap<_, _>>();
        let calls = Arc::new(AtomicUsize::new(0));
        let sink = Arc::new(CountingSink {
            calls: Arc::clone(&calls),
            hashes: Arc::new(RwLock::new(hashes)),
        });
        let handle = spawn_watcher(
            SourceSet {
                models: paths[0].clone(),
                providers: paths[1].clone(),
                operator: paths[2].clone(),
                provenance: BTreeMap::new(),
            },
            CancellationToken::new(),
            sink,
            params(),
        );

        thread::sleep(Duration::from_millis(40));
        std::fs::write(&paths[0], &contents).expect("rewrite identical bytes");
        thread::sleep(Duration::from_millis(350));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "hash gate must block no-op rewrite"
        );
        handle.cancel();
    }

    #[test]
    fn cancellation_stops_the_thread() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let paths = seed(temp.path());
        let sink = Arc::new(CountingSink {
            calls: Arc::new(AtomicUsize::new(0)),
            hashes: Arc::new(RwLock::new(BTreeMap::new())),
        });
        let handle = spawn_watcher(
            SourceSet {
                models: paths[0].clone(),
                providers: paths[1].clone(),
                operator: paths[2].clone(),
                provenance: BTreeMap::new(),
            },
            CancellationToken::new(),
            sink,
            params(),
        );
        handle.cancel();
        thread::sleep(Duration::from_millis(80));
        assert!(handle.is_finished());
    }
}
