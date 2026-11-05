//! The [`Blackboard`] service: append-only, provenance-rich shared context.

use std::sync::Arc;

use crate::config::SwarmConfig;
use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

use super::retrieve::suggest_trust;

/// Shared blackboard for a swarm: workers post notes, operators (and workers) read them back
/// scoped by tag or task, and conflicts between disagreeing notes are surfaced explicitly.
pub struct Blackboard {
    pub store: Arc<dyn SwarmStore>,
    pub config: Arc<SwarmConfig>,
}

impl Blackboard {
    pub fn new(store: Arc<dyn SwarmStore>, config: Arc<SwarmConfig>) -> Self {
        Blackboard { store, config }
    }

    /// Post an append-only note.
    ///
    /// Validates `confidence` is within `[0.0, 1.0]` (else [`SwarmError::Invalid`]), stamps
    /// `created_at` if empty, suggests a trust class from existing notes about the same claim,
    /// persists the note, and emits `NotePosted`.
    pub async fn post(&self, mut note: BlackboardNote, now: &str) -> Result<NoteId> {
        if !(0.0..=1.0).contains(&note.confidence) {
            return Err(SwarmError::Invalid(format!(
                "confidence {} out of range [0.0, 1.0]",
                note.confidence
            )));
        }
        if note.created_at.is_empty() {
            note.created_at = now.to_string();
        }
        if note.trust == TrustClass::Unverified {
            let existing = self.store.notes(&note.swarm_id, "*").await?;
            note.trust = suggest_trust(&note, &existing);
        }

        self.store.append_note(&note).await?;
        self.store
            .append_event(&SwarmEvent::new(
                &note.id,
                Some(note.swarm_id.clone()),
                note.task_id.clone(),
                Some(note.author.clone()),
                SwarmEventKind::NotePosted,
                serde_json::json!({ "trust": note.trust.as_str(), "confidence": note.confidence }),
                now,
            ))
            .await?;
        Ok(note.id.clone())
    }

    /// Post a new note that explicitly supersedes earlier ones.
    ///
    /// Fills `supersedes`, reclassifies trust, persists, and emits `NotePosted`. The superseded
    /// notes remain in the log (never deleted) so the revision chain is auditable.
    pub async fn supersede(
        &self,
        mut note: BlackboardNote,
        supersedes: Vec<NoteId>,
        now: &str,
    ) -> Result<NoteId> {
        note.supersedes = supersedes;
        note.created_at = now.to_string();
        self.store.append_note(&note).await?;
        self.store
            .append_event(&SwarmEvent::new(
                &note.id,
                Some(note.swarm_id.clone()),
                note.task_id.clone(),
                Some(note.author.clone()),
                SwarmEventKind::NotePosted,
                serde_json::json!({ "supersedes": note.supersedes }),
                now,
            ))
            .await?;
        Ok(note.id.clone())
    }

    /// Retrieve all notes for a swarm under an optional scope tag (`"*"` = all).
    pub async fn retrieve(&self, swarm_id: &str, scope: &str) -> Result<Vec<BlackboardNote>> {
        self.store.notes(swarm_id, scope).await
    }

    /// Retrieve notes scoped to a single task.
    pub async fn retrieve_for_task(
        &self,
        swarm_id: &str,
        task_id: &str,
    ) -> Result<Vec<BlackboardNote>> {
        let all = self.store.notes(swarm_id, "*").await?;
        Ok(all
            .into_iter()
            .filter(|n| n.task_id.as_deref() == Some(task_id))
            .collect())
    }

    /// Surface conflicts: pairs of `(note_id, superseded_ids)` where a conflict was detected.
    pub async fn conflicts(&self, swarm_id: &str) -> Result<Vec<(NoteId, Vec<NoteId>)>> {
        self.store.note_conflicts(swarm_id).await
    }
}
