use uuid::Uuid;

use super::types::{ProgressCallback, ProgressEvent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CompactionStep {
    AttemptFailed { provider: String, reason: String },
    TryingFallback { provider: String, model: String },
    Failed { detail: String },
}

pub(crate) fn describe(step: &CompactionStep) -> String {
    match step {
        CompactionStep::AttemptFailed { provider, reason } => {
            format!("Compaction: '{provider}' failed ({reason}), walking the fallback chain")
        }
        CompactionStep::TryingFallback { provider, model } => {
            format!("Compaction: trying '{provider}' with model '{model}'")
        }
        CompactionStep::Failed { detail } => format!("Compaction failed: {detail}"),
    }
}

#[derive(Clone)]
pub(crate) struct CompactionNotifier {
    session_id: Uuid,
    callback: ProgressCallback,
    verbose: bool,
}

impl CompactionNotifier {
    pub(crate) fn manual(session_id: Uuid, callback: ProgressCallback) -> Self {
        Self {
            session_id,
            callback,
            verbose: true,
        }
    }

    pub(crate) fn auto(session_id: Uuid, callback: ProgressCallback) -> Self {
        Self {
            session_id,
            callback,
            verbose: false,
        }
    }

    pub(crate) fn manual_from(
        session_id: Uuid,
        callback: Option<&ProgressCallback>,
    ) -> Option<Self> {
        callback.map(|cb| Self::manual(session_id, cb.clone()))
    }

    pub(crate) fn auto_from(session_id: Uuid, callback: Option<&ProgressCallback>) -> Option<Self> {
        callback.map(|cb| Self::auto(session_id, cb.clone()))
    }

    pub(crate) fn reports(&self, step: &CompactionStep) -> bool {
        self.verbose || matches!(step, CompactionStep::Failed { .. })
    }

    pub(crate) fn step(&self, step: CompactionStep) {
        if !self.reports(&step) {
            return;
        }
        let message = if self.verbose && matches!(step, CompactionStep::Failed { .. }) {
            format!("{} {}", describe(&step), super::clear::CLEAR_HINT)
        } else {
            describe(&step)
        };
        (self.callback)(self.session_id, ProgressEvent::SelfHealingAlert { message });
    }
}
