use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::PhoenixError;
use phoenix_kanban::{CardDraft, CardPatch, CardPriority, CardScope, CardStatus, KanbanService};
use phoenix_proactive::dispatch::{CardDispatcher, DispatchContext};
use phoenix_proactive::SuggestionCard;
use serde_json::{json, Value};

/// Stable board-card identity for a proactive signature.
///
/// One logical suggestion always addresses the same Kanban card, so a retry
/// after a crash between card creation and the dispatch marker cannot create
/// a second card. FNV-1a is used because the identity must be reproducible
/// across processes and restarts, not merely within one run.
#[must_use]
pub fn deterministic_card_id(signature: &str) -> String {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = FNV_OFFSET_BASIS;
    for byte in signature.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("pcard_{hash:016x}")
}

pub struct KanbanCardDispatcher {
    kanban: Arc<KanbanService>,
    board_id: String,
    actor: String,
    default_assignee: Option<String>,
}

impl KanbanCardDispatcher {
    pub fn new(
        kanban: Arc<KanbanService>,
        board_id: impl Into<String>,
        actor: impl Into<String>,
    ) -> Self {
        Self {
            kanban,
            board_id: board_id.into(),
            actor: actor.into(),
            default_assignee: None,
        }
    }

    pub fn with_default_assignee(mut self, assignee: impl Into<String>) -> Self {
        self.default_assignee = Some(assignee.into());
        self
    }

    fn map_priority(priority: f64) -> CardPriority {
        if priority >= 75.0 {
            CardPriority::Urgent
        } else if priority >= 55.0 {
            CardPriority::High
        } else if priority >= 35.0 {
            CardPriority::Medium
        } else {
            CardPriority::Low
        }
    }

    fn map_status(verdict: &str) -> CardStatus {
        match verdict {
            "ask" => CardStatus::Approval,
            "suggest" => CardStatus::Ready,
            "act" => CardStatus::InProgress,
            _ => CardStatus::Backlog,
        }
    }

    fn has_dispatch_marker(card: &phoenix_kanban::KanbanCard, signature: &str) -> bool {
        let metadata_signature = card
            .metadata
            .get("phoenix_proactive")
            .and_then(|metadata| metadata.get("signature"))
            .and_then(Value::as_str);
        if metadata_signature == Some(signature) {
            return true;
        }

        card.evidence.as_deref().is_some_and(|evidence| {
            match serde_json::from_str::<Value>(evidence) {
                Ok(metadata) => {
                    metadata.get("signature").and_then(Value::as_str) == Some(signature)
                }
                Err(_) => false,
            }
        })
    }
}

#[async_trait]
impl CardDispatcher for KanbanCardDispatcher {
    async fn dispatch(&self, card: &SuggestionCard, ctx: &DispatchContext) -> Result<(), String> {
        if card.shadow || ctx.shadow {
            return Err("shadow card must not be dispatched".to_string());
        }

        let card_id = deterministic_card_id(&ctx.signature);
        // A replay after a crash between card creation and the dispatch
        // marker must reuse the card it already created - but only that card.
        // Anything else at this id (a hash collision, or a card we did not
        // create) is left untouched instead of being overwritten.
        match self.kanban.get_card(&card_id).await {
            Ok(existing) => {
                if Self::has_dispatch_marker(&existing, &ctx.signature) {
                    return Ok(());
                }
                return Err(format!(
                    "board card {card_id} already exists without this proactive signature; refusing to overwrite it"
                ));
            }
            Err(PhoenixError::NotFound { .. }) => {}
            Err(error) => return Err(error.to_string()),
        }
        let title: String = card.title.chars().take(120).collect();
        let priority = Self::map_priority(ctx.priority);
        let status = Self::map_status(&ctx.verdict);
        let evidence_metadata = json!({
            "proactive_card_id": card.id,
            "signature": ctx.signature,
            "signal_kind": ctx.signal_kind,
            "verdict": ctx.verdict,
            "policy_version": ctx.policy_version,
            "priority": ctx.priority,
        });

        let mut description = card.description.clone();
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        description.push_str(&format!(
            "[proactive] card={} signature={} kind={} verdict={} policy_version={}",
            card.id, ctx.signature, ctx.signal_kind, ctx.verdict, ctx.policy_version
        ));
        if !card.evidence.is_empty() {
            description.push_str("\nEvidence:");
            for item in card.evidence.iter().take(10) {
                description.push_str(&format!(
                    "\n- [{}] {}: {} (w={:.2})",
                    item.source, item.reference, item.note, item.weight
                ));
            }
        }

        let created = match self
            .kanban
            .create_card_scoped(
                &self.board_id,
                &title,
                CardDraft {
                    id: Some(card_id.clone()),
                    description: Some(description),
                    status: Some(status),
                    assignee: self.default_assignee.clone(),
                    priority: Some(priority),
                    metadata: json!({ "phoenix_proactive": evidence_metadata.clone() }),
                    ..CardDraft::default()
                },
                CardScope {
                    project_id: card.project_id.clone(),
                    ..CardScope::default()
                },
                &self.actor,
            )
            .await
        {
            Ok(created) => created,
            Err(error) => {
                // The signature is written into card metadata atomically with
                // creation. Evidence remains a backwards-compatible marker
                // for cards created by earlier versions.
                return match self.kanban.get_card(&card_id).await {
                    Ok(existing) if Self::has_dispatch_marker(&existing, &ctx.signature) => Ok(()),
                    _ => Err(error.to_string()),
                };
            }
        };

        self.kanban
            .update_card(
                &self.board_id,
                &created.id,
                CardPatch {
                    evidence: Some(evidence_metadata.to_string()),
                    ..Default::default()
                },
                &self.actor,
            )
            .await
            .map_err(|error| error.to_string())?;

        Ok(())
    }

    fn board_card_id(&self, signature: &str) -> String {
        deterministic_card_id(signature)
    }

    fn name(&self) -> &'static str {
        "kanban"
    }
}
