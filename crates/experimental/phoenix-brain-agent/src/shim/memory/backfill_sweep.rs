use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::db::Store;

static SWEEPING: AtomicBool = AtomicBool::new(false);

pub(crate) fn interval_for(cfg: &crate::config::MemoryConfig) -> Option<Duration> {
    if !cfg.vector_enabled || cfg.backfill_interval_secs == 0 {
        return None;
    }
    Some(Duration::from_secs(cfg.backfill_interval_secs))
}

fn sweep_interval() -> Option<Duration> {
    interval_for(&super::read_memory_config())
}

pub fn spawn(store: &'static Mutex<Store>) {
    tokio::spawn(async move {
        loop {
            let Some(period) = sweep_interval() else {
                tracing::debug!("Memory backfill sweep: disabled by config, stopping");
                return;
            };
            tokio::time::sleep(period).await;
            run_once(store).await;
        }
    });
}

pub(crate) async fn run_once(store: &'static Mutex<Store>) {
    if !try_enter() {
        tracing::debug!("Memory backfill sweep: already in flight, skipping");
        return;
    }

    sweep_inner(store).await;
    leave();
}

pub(crate) fn try_enter() -> bool {
    SWEEPING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

pub(crate) fn leave() {
    SWEEPING.store(false, Ordering::Release);
}

async fn sweep_inner(store: &'static Mutex<Store>) {
    if super::embedding_api_configured() {
        let (stored, needing) = super::embedding::run_api_backfill(store).await;
        if needing > 0 {
            tracing::info!("Memory backfill sweep: embedded {stored}/{needing} documents");
        }
        return;
    }

    if !super::vector_enabled() {
        return;
    }

    if let Err(e) =
        tokio::task::spawn_blocking(move || super::embedding::backfill_embeddings(store)).await
    {
        tracing::warn!("Memory backfill sweep: local backfill task failed: {e}");
    }
}
