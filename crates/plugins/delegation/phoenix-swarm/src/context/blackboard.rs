use std::sync::Arc;

use crate::config::SwarmConfig;
use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

use super::retrieve::suggest_trust;

pub struct Blackboard {
    pub store: Arc<dyn SwarmStore>,
    pub config: Arc<SwarmConfig>,
}

impl Blackboard {
    pub fn new(store: Arc<dyn SwarmStore>, config: Arc<SwarmConfig>) -> Self {
        Blackboard { store, config }
    }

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

    pub async fn retrieve(&self, swarm_id: &str, scope: &str) -> Result<Vec<BlackboardNote>> {
        self.store.notes(swarm_id, scope).await
    }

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

    pub async fn conflicts(&self, swarm_id: &str) -> Result<Vec<(NoteId, Vec<NoteId>)>> {
        self.store.note_conflicts(swarm_id).await
    }
}
