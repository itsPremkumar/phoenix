use std::time::{Duration, Instant};

pub(crate) const STICKY_FALLBACK_WINDOW: Duration = Duration::from_secs(15 * 60);

fn cutoff(now: Instant, window: Duration) -> Option<Instant> {
    now.checked_sub(window)
}

pub(crate) fn record(failures: &mut Vec<Instant>, now: Instant, window: Duration) -> u32 {
    if let Some(cutoff) = cutoff(now, window) {
        failures.retain(|&at| at >= cutoff);
    }
    failures.push(now);
    failures.len() as u32
}

pub(crate) fn count(failures: &[Instant], now: Instant, window: Duration) -> u32 {
    match cutoff(now, window) {
        Some(cutoff) => failures.iter().filter(|&&at| at >= cutoff).count() as u32,
        None => failures.len() as u32,
    }
}
