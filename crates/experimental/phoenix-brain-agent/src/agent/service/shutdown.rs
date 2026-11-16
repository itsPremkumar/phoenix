use std::sync::atomic::{AtomicBool, Ordering};

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

pub(crate) fn mark_shutting_down() {
    SHUTTING_DOWN.store(true, Ordering::SeqCst);
}

pub(crate) fn is_shutting_down() -> bool {
    SHUTTING_DOWN.load(Ordering::SeqCst)
}

pub(crate) fn keeps_recovery_row<T>(
    result: &Result<T, crate::agent::error::AgentError>,
) -> bool {
    matches!(
        result,
        Err(crate::agent::error::AgentError::Cancelled)
    ) && is_shutting_down()
}

#[cfg(test)]
pub(crate) fn reset_for_test() {
    SHUTTING_DOWN.store(false, Ordering::SeqCst);
}
