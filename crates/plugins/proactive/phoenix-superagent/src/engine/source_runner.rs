//! Lifecycle-owned WorkSource polling over the existing durable source cursor.
//! No listener, credentials, or parallel database are owned here. A failed
//! poll's triggers are ignored, and a failed intake never advances the cursor.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde_json::{json, Value};

use crate::domain::model::{Source, SourceKind};
use crate::engine::SuperagentCoordinator;
use crate::sources::{PollCtx, WorkSource};

#[derive(Clone)]
pub struct SourceRegistration {
    pub source: Arc<dyn WorkSource>,
    pub kind: SourceKind,
    pub config: Value,
    pub poll_seconds: u64,
}

impl SourceRegistration {
    pub fn new(
        source: Arc<dyn WorkSource>,
        kind: SourceKind,
        config: Value,
        poll_seconds: u64,
    ) -> Result<Self, String> {
        let id = source.id();
        if id.is_empty()
            || id.len() > 256
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
        {
            return Err("invalid source instance id".into());
        }
        if !config.is_object() || !source.scope(&config).listened {
            return Err("source configuration is disabled or invalid".into());
        }
        Ok(Self {
            source,
            kind,
            config,
            poll_seconds: poll_seconds.clamp(1, 3600),
        })
    }

    pub async fn initialize(&self, coordinator: &SuperagentCoordinator) -> Result<(), String> {
        let previous = coordinator.repo().get_source(self.source.id()).await?;
        let scope = self.source.scope(&self.config);
        let part = self.source.policy_part().unwrap_or_default();
        let mut config = self.config.clone();
        config["scope_observes_all"] = json!(scope.observes_all);
        config["admission_cells"] = json!(part.cells);
        // Allowed-user proposals are not automatically merged into host policy.
        let source = Source {
            id: self.source.id().into(),
            kind: self.kind.clone(),
            name: self.source.id().into(),
            enabled: previous.as_ref().map(|s| s.enabled).unwrap_or(true),
            config,
            bot_identities: part.bots,
            read_cursor: previous.as_ref().and_then(|s| s.read_cursor.clone()),
            created_at: previous.map(|s| s.created_at).unwrap_or_else(Utc::now),
            updated_at: Utc::now(),
        };
        coordinator.repo().upsert_source(&source).await
    }

    /// One bounded real poll -> gate -> eval/worker-input -> cursor pass.
    /// Return the number of source triggers processed, not a delivery claim.
    pub async fn run_once(&self, coordinator: &SuperagentCoordinator) -> Result<usize, String> {
        let Some(source) = coordinator.repo().get_source(self.source.id()).await? else {
            return Err("source was not initialized".into());
        };
        if !source.enabled {
            return Ok(0);
        }
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            self.source.poll(&PollCtx {
                cursor: source.read_cursor.clone(),
            }),
        )
        .await
        .map_err(|_| "source poll exceeded its five-second budget".to_string())?;
        if let Some(error) = result.poll_error {
            return Err(error);
        }
        if result.triggers.len() > 500 {
            return Err("source poll exceeded the trigger bound".into());
        }
        let count = result.triggers.len();
        for trigger in result.triggers {
            if trigger.source_id != self.source.id()
                || trigger.native_id.is_empty()
                || trigger.text.chars().count() > 4_000
            {
                return Err("source emitted an invalid trigger envelope".into());
            }
            let thread = self.source.thread_of(&trigger);
            if thread.as_str().is_empty() {
                return Err("source emitted an empty thread key".into());
            }
            let title = trigger
                .meta
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string);
            coordinator.process_event(self.source.id(), thread.as_str(), &trigger.native_id, &trigger.actor, &trigger.actor,
                trigger.actor_is_bot || trigger.trust == crate::sources::Trust::Machine,
                trigger.addressed != crate::gate::Addressing::None,
                json!({"text":trigger.text,"meta":trigger.meta,"trust":trigger.trust,"kind":trigger.kind}), title).await?;
        }
        if let Some(next) = result.next_cursor {
            if !coordinator
                .repo()
                .advance_source_cursor(self.source.id(), source.read_cursor.as_deref(), &next)
                .await?
            {
                return Err(
                    "source cursor changed during the poll; retry with its new position".into(),
                );
            }
        }
        Ok(count)
    }
}
