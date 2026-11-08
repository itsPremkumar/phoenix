//! Multi-Source Trigger Intake, Idempotent Deduplication, Gate Admission, and
//! Subscription Fan-out.
//!
//! Wave-2 (plan §5.A A1+A2): the deterministic gate (`crate::gate`) sits at
//! the **front door**. On ingest, intake builds a [`GateInput`] from what the
//! trigger, the stored source row, and the active policy provide, runs
//! [`gate::admit`], and records the disposition on the trigger's flow:
//!
//! * [`Admission::Explicit`] → the routing path (subscription fan-out if the
//!   thread has subscribed tickets, otherwise onward to the EvalEngine with
//!   the admission attached);
//! * [`Admission::Inferred`] → onward to the EvalEngine (candidate for
//!   assessment; never auto-accepted outside `auto`);
//! * [`Admission::NotAdmitted`] → filtered with its stable [`GateCode`] —
//!   no fan-out, no eval.
//!
//! **Trigger ids** are deterministic (`crate::ids::key`): the incoming trigger
//! has no id of its own, so one is derived as
//! `key(["trigger", source_id, external_event_id])`. Live-event, history
//! backfill, and topic poll of the same native message therefore produce **one**
//! trigger id, and re-ingest of the same native id is a no-op (`DuplicateDropped`)
//! — checked both by the legacy `(thread, external_event_id)` lookup and by the
//! deterministic record id itself.
//!
//! The immutable trigger stream keeps every ingested trigger; the admission
//! disposition travels with the trigger on the outcome (and into the logs).
//! Persisting the disposition as a `superagent_trigger` column needs a schema
//! field on the SCHEMAFULL table (centralized in `storage/schema.rs`, outside
//! this wave's file scope), so it is carried structurally instead.

use chrono::Utc;
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};
use tracing::info;

use crate::domain::model::{Thread, Trigger};
use crate::gate::{self, ActorRef, Addressing, Admission, AdmissionCells, GateCode, GateInput};
use crate::ids;
use crate::storage::SuperagentRepository;

/// What intake did with one incoming trigger.
#[derive(Debug)]
pub enum IntakeOutcome {
    /// Fan-out delivered directly to subscribed tickets as context (bypasses
    /// eval; B2 — subscriptions are context, not authority).
    DeliveredToSubscribedTickets(Vec<String>),
    /// Legacy pre-gate outcome, kept for backward compatibility: ready for
    /// evaluation by the EvalEngine without a recorded admission. The current
    /// `ingest` produces [`IntakeOutcome::Admitted`] instead.
    ReadyForEval { trigger: Trigger, thread: Thread },
    /// Duplicate event, dropped idempotently (re-ingest of the same native id).
    DuplicateDropped,
    /// The deterministic gate admitted the trigger; the admission strength
    /// rides with it to the two-layer eval (§5.A A1+A2).
    Admitted {
        trigger: Trigger,
        thread: Thread,
        admission: Admission,
    },
    /// Refused by the deterministic gate and filtered: no fan-out, no eval.
    NotAdmitted {
        trigger_id: String,
        thread_id: String,
        code: GateCode,
    },
}

/// The source-side inputs the gate needs that the raw trigger cannot provide.
///
/// Defaults preserve the pre-gate behavior of the crate's default admission
/// matrix (chat-style scope observing all messages, unlisted mentions are
/// candidates). Hosts with richer source configuration override via
/// [`TriggerIntake::with_gate_settings`].
#[derive(Debug, Clone)]
pub struct GateSettings {
    /// Whether the source scope observes all messages (chat-style scopes do;
    /// issue-style scopes only see addressed messages). Unaddressed messages
    /// in a narrow scope are refused with [`GateCode::NoMention`].
    pub scope_observes_all: bool,
    /// The source's 3-cell admission table. Defaults mirror the domain
    /// admission matrix: `listed_unaddressed = inferred`,
    /// `unlisted_addressed = inferred`, `unlisted_unaddressed = ignore`.
    pub cells: AdmissionCells,
    /// The current trigger model carries a single `addresses_agent` boolean;
    /// when true an addressed message maps to [`Addressing::Mention`],
    /// otherwise to [`Addressing::Direct`].
    pub addressed_maps_to_mention: bool,
    /// The `source_enabled` gate input when the host has no stored source row
    /// for the id (a stored row's `enabled` flag always wins).
    pub assume_source_enabled: bool,
}

impl Default for GateSettings {
    fn default() -> Self {
        Self {
            scope_observes_all: true,
            cells: AdmissionCells {
                listed_unaddressed: crate::gate::Cell::Inferred,
                unlisted_addressed: crate::gate::Cell::Inferred,
                unlisted_unaddressed: crate::gate::Cell::Ignore,
            },
            addressed_maps_to_mention: true,
            assume_source_enabled: true,
        }
    }
}

pub struct TriggerIntake {
    repo: SuperagentRepository,
    gate_settings: GateSettings,
    reuse: OnceLock<Arc<dyn AdmissionReuse>>,
}

/// Optional exact reuse of a pure gate decision. Implementations receive every
/// input and the current policy seal; model verdicts and mutations are excluded.
pub trait AdmissionReuse: Send + Sync {
    fn admission(
        &self,
        scope: &crate::engine::runtime::RuntimeScope,
        source: &str,
        thread: &str,
        policy_version: &str,
        input: &GateInput<'_>,
    ) -> Result<Admission, String>;
}

impl TriggerIntake {
    pub fn new(repo: SuperagentRepository) -> Self {
        Self {
            repo,
            gate_settings: GateSettings::default(),
            reuse: OnceLock::new(),
        }
    }

    pub fn attach_reuse(&self, provider: Arc<dyn AdmissionReuse>) -> Result<(), String> {
        self.reuse
            .set(provider)
            .map_err(|_| "admission reuse provider is already attached".into())
    }

    /// Override the source-side gate inputs (allowed list / cells / visibility
    /// come from the stored policy and source row where they exist). Additive
    /// builder; construction sites stay unchanged.
    pub fn with_gate_settings(mut self, settings: GateSettings) -> Self {
        self.gate_settings = settings;
        self
    }

    /// Ingests an incoming raw trigger, deduplicates, gates, assigns to
    /// thread, and fans out.
    ///
    /// The signature is unchanged from the pre-gate version; the gate inputs
    /// the caller does not provide are derived from the stored source row, the
    /// active policy, and [`GateSettings`].
    #[allow(clippy::too_many_arguments)]
    pub async fn ingest(
        &self,
        source_id: &str,
        external_thread_id: &str,
        external_event_id: &str,
        sender_id: &str,
        sender_name: &str,
        is_bot: bool,
        addresses_agent: bool,
        payload: serde_json::Value,
        thread_title: Option<String>,
    ) -> Result<IntakeOutcome, String> {
        // 1. Resolve or create Thread
        let thread = self
            .repo
            .get_or_create_thread(source_id, external_thread_id, thread_title)
            .await?;

        // 2. Check Deduplication (legacy thread+event lookup)
        if self
            .repo
            .trigger_exists(&thread.id, external_event_id)
            .await?
        {
            info!(
                source = %source_id,
                thread = %thread.id,
                event = %external_event_id,
                "trigger already exists, dropping duplicate idempotently"
            );
            return Ok(IntakeOutcome::DuplicateDropped);
        }

        // 3. Deterministic trigger id (C3): live event, history backfill, and
        //    topic poll of the same native message all derive one id, so a
        //    re-ingest of the same native id is a no-op even across threads.
        let trigger_id = ids::key(&["trigger", source_id, external_event_id]);
        if self.trigger_id_exists(&trigger_id).await? {
            info!(
                source = %source_id,
                event = %external_event_id,
                trigger_id = %trigger_id,
                "deterministic trigger id already exists, dropping duplicate idempotently"
            );
            return Ok(IntakeOutcome::DuplicateDropped);
        }

        let policy = self.repo.get_active_policy().await?.unwrap_or_default();
        let source = self.repo.get_source(source_id).await?;
        let is_bot = is_bot
            || policy.is_whitelisted_bot(source_id, sender_id)
            || source
                .as_ref()
                .is_some_and(|s| s.bot_identities.iter().any(|bot| bot == sender_id));

        // 4. Compute cryptographic payload digest
        let mut hasher = Sha256::new();
        hasher.update(payload.to_string().as_bytes());
        let payload_hash = format!("{:x}", hasher.finalize());

        // 5. Deterministic gate admission (§5.A A1+A2) — decided by code,
        //    never by a model, before any fan-out or evaluation.
        let admission = self
            .admit(
                source_id,
                sender_id,
                sender_name,
                is_bot,
                addresses_agent,
                &thread.id,
            )
            .await?;

        let trigger = Trigger {
            id: trigger_id,
            thread_id: thread.id.clone(),
            external_event_id: external_event_id.to_string(),
            sender_id: sender_id.to_string(),
            sender_name: sender_name.to_string(),
            is_bot,
            addresses_agent,
            payload,
            payload_hash,
            received_at: Utc::now(),
        };

        // Persist trigger in immutable stream (admitted or not: the audit
        // stream keeps everything).
        self.repo.insert_trigger(&trigger).await?;

        match &admission {
            Admission::NotAdmitted { code } => {
                info!(
                    trigger_id = %trigger.id,
                    source = %source_id,
                    sender = %sender_id,
                    code = %code,
                    "trigger not admitted by the deterministic gate"
                );
                return Ok(IntakeOutcome::NotAdmitted {
                    trigger_id: trigger.id.clone(),
                    thread_id: thread.id.clone(),
                    code: *code,
                });
            }
            Admission::Explicit { basis } => {
                info!(
                    trigger_id = %trigger.id,
                    source = %source_id,
                    sender = %sender_id,
                    basis = ?basis,
                    "trigger admitted EXPLICITLY by the deterministic gate"
                );
            }
            Admission::Inferred { basis, .. } => {
                info!(
                    trigger_id = %trigger.id,
                    source = %source_id,
                    sender = %sender_id,
                    basis = ?basis,
                    "trigger admitted as an INFERRED candidate for assessment"
                );
            }
        }

        // 6. Check Thread Subscriptions for direct Context Fan-Out (B2:
        //    subscriptions are context, not authority — no new eval).
        let subscribed = self
            .repo
            .get_subscribed_tickets_for_thread(&thread.id)
            .await?;
        let mut subscribed_tickets = Vec::new();
        for ticket_id in subscribed {
            if self
                .repo
                .get_ticket(&ticket_id)
                .await?
                .is_some_and(|t| t.is_open())
            {
                subscribed_tickets.push(ticket_id);
            }
        }

        if !subscribed_tickets.is_empty() {
            info!(
                trigger_id = %trigger.id,
                subscribed_count = subscribed_tickets.len(),
                "fanning out trigger directly to subscribed tickets as context"
            );
            return Ok(IntakeOutcome::DeliveredToSubscribedTickets(
                subscribed_tickets,
            ));
        }

        // 7. Unsubscribed: onward to the two-layer eval with the admission.
        Ok(IntakeOutcome::Admitted {
            trigger,
            thread,
            admission,
        })
    }

    /// Build the [`GateInput`] for one incoming trigger and run
    /// [`gate::admit`]. Takes what the trigger provides (actor, bot flag,
    /// addressing) and what the repo provides (stored source row, active
    /// policy, live tickets on the thread); the rest comes from
    /// [`GateSettings`].
    async fn admit(
        &self,
        source_id: &str,
        sender_id: &str,
        sender_name: &str,
        is_bot: bool,
        addresses_agent: bool,
        thread_id: &str,
    ) -> Result<Admission, String> {
        let policy = self.repo.get_active_policy().await?.unwrap_or_default();

        let source = self.repo.get_source(source_id).await?;
        let source_enabled = match source.as_ref() {
            Some(source) => source.enabled,
            // Hosts that never created a source row keep admitting: the
            // off-switch is opt-in through the stored row.
            None => self.gate_settings.assume_source_enabled,
        };

        let listed = if is_bot {
            policy.is_whitelisted_bot(source_id, sender_id)
                || source
                    .as_ref()
                    .is_some_and(|s| s.bot_identities.iter().any(|bot| bot == sender_id))
        } else {
            policy.is_allowed_member(source_id, sender_id)
        };

        let addressed = if addresses_agent {
            if self.gate_settings.addressed_maps_to_mention {
                Addressing::Mention
            } else {
                Addressing::Direct
            }
        } else {
            Addressing::None
        };

        let thread_has_live_tickets = self.thread_has_live_tickets(thread_id).await?;

        // The pure legacy gate models visibility; the source boundary also
        // requires an explicitly configured bot identity. A bot cannot turn
        // itself into an admitted actor by saying it is human in its body.
        if is_bot && !listed && source_enabled {
            return Ok(Admission::NotAdmitted {
                code: GateCode::NotHuman,
            });
        }

        let scope_observes_all = source
            .as_ref()
            .and_then(|s| s.config.get("scope_observes_all"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(self.gate_settings.scope_observes_all);
        let cells = source
            .as_ref()
            .and_then(|s| s.config.get("admission_cells"))
            .and_then(|c| serde_json::from_value(c.clone()).ok())
            .unwrap_or_else(|| {
                if self.gate_settings.cells != GateSettings::default().cells {
                    self.gate_settings.cells
                } else {
                    crate::engine::eval::cells_from_matrix(&policy, source_id)
                }
            });

        let input = GateInput {
            actor: ActorRef {
                id: sender_id,
                display_name: Some(sender_name),
            },
            actor_is_bot: is_bot,
            addressed,
            listed,
            scope_observes_all,
            thread_has_live_tickets,
            cells,
            accept_mode_active: policy.accept_mode == crate::domain::policy::AcceptMode::Auto,
            source_enabled,
        };

        match self.reuse.get() {
            Some(reuse) => reuse.admission(
                self.repo.scope(),
                source_id,
                thread_id,
                crate::engine::eval::policy_snapshot_from_domain(&policy)
                    .version
                    .as_str(),
                &input,
            ),
            None => Ok(gate::admit(&input)),
        }
    }

    /// Revalidate a stored trigger at the router's authority boundary. Tool
    /// calls cannot invent explicit strength or skip a disabled source.
    pub async fn admission_for_trigger(
        &self,
        trigger: &Trigger,
        source_id: &str,
    ) -> Result<Admission, String> {
        self.admit(
            source_id,
            &trigger.sender_id,
            &trigger.sender_name,
            trigger.is_bot,
            trigger.addresses_agent,
            &trigger.thread_id,
        )
        .await
    }

    /// Whether the thread already has live (open) tickets — the follow-up
    /// override input (gate rule 4). A thread has live tickets when any ticket
    /// subscribed to it has not ended.
    async fn thread_has_live_tickets(&self, thread_id: &str) -> Result<bool, String> {
        let subscribed = self
            .repo
            .get_subscribed_tickets_for_thread(thread_id)
            .await?;
        for ticket_id in subscribed {
            if let Some(ticket) = self.repo.get_ticket(&ticket_id).await? {
                if ticket.is_open() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Whether a trigger record already exists under a deterministic id.
    /// Backs the "re-ingest of the same native id is a no-op" rule: the
    /// legacy `(thread, external_event_id)` lookup cannot see a duplicate
    /// arriving on a different thread.
    async fn trigger_id_exists(&self, trigger_id: &str) -> Result<bool, String> {
        Ok(self.repo.get_trigger(trigger_id).await?.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::policy::Policy;
    use phoenix_storage_surrealdb::SurrealEngine;
    use serde_json::json;
    use std::sync::Arc;

    async fn intake() -> TriggerIntake {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("schema");
        TriggerIntake::new(repo)
    }

    async fn intake_with_policy(policy: Policy) -> TriggerIntake {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("schema");
        repo.save_policy(&policy).await.expect("save policy");
        // save_policy leaves `is_active` to the schema default; activate
        // explicitly so the gate input under test is deterministic.
        let _ = repo
            .engine()
            .execute("UPDATE superagent_policy SET is_active = true;")
            .await;
        TriggerIntake::new(repo)
    }

    fn ingest_args(
        source: &str,
        thread: &str,
        event: &str,
        sender: &str,
        is_bot: bool,
        addresses: bool,
    ) -> (
        String,
        String,
        String,
        String,
        String,
        bool,
        bool,
        serde_json::Value,
        Option<String>,
    ) {
        (
            source.to_string(),
            thread.to_string(),
            event.to_string(),
            sender.to_string(),
            format!("{sender} Display"),
            is_bot,
            addresses,
            json!({ "comment": "please fix this" }),
            Some("thread title".into()),
        )
    }

    /// The front-door gate matrix pinned at intake: listed+addressed is
    /// Explicit, unlisted+addressed is an Inferred candidate, unaddressed
    /// unlisted messages are refused, bots only infer, and a disabled source
    /// admits nothing.
    #[tokio::test]
    async fn gate_dispositions_are_pinned_at_intake() {
        // Listed sender addressing the agent → Explicit, routed onward.
        let mut policy = Policy::default();
        policy
            .allowed_members
            .insert("github".into(), ["alice".to_string()].into());
        let intake = intake_with_policy(policy).await;
        let (s, t, e, sender, name, bot, addr, payload, title) =
            ingest_args("github", "issue:1", "evt:1", "alice", false, true);
        let outcome = intake
            .ingest(&s, &t, &e, &sender, &name, bot, addr, payload, title)
            .await;
        match outcome.expect("ingest") {
            IntakeOutcome::Admitted {
                trigger, admission, ..
            } => {
                assert!(admission.is_explicit(), "listed+addressed must be explicit");
                assert_eq!(
                    trigger.id,
                    ids::key(&["trigger", "github", "evt:1"]),
                    "trigger ids are deterministic"
                );
            }
            other => panic!("expected Admitted, got {other:?}"),
        }

        // Unlisted sender addressing the agent → Inferred candidate (the
        // mirrored default cell for unlisted+addressed is inferred).
        let intake2 = self::intake().await;
        let (s, t, e, sender, name, bot, addr, payload, title) =
            ingest_args("github", "issue:2", "evt:2", "stranger", false, true);
        match intake2
            .ingest(&s, &t, &e, &sender, &name, bot, addr, payload, title)
            .await
            .expect("ingest")
        {
            IntakeOutcome::Admitted { admission, .. } => assert!(
                admission.is_inferred(),
                "unlisted+addressed defaults to an inferred candidate"
            ),
            other => panic!("expected Admitted, got {other:?}"),
        }

        // Unlisted sender, unaddressed, observing scope → cell ignore →
        // NotAdmitted with the stable code.
        let intake3 = self::intake().await;
        let (s, t, e, sender, name, bot, addr, payload, title) =
            ingest_args("github", "issue:3", "evt:3", "stranger", false, false);
        match intake3
            .ingest(&s, &t, &e, &sender, &name, bot, addr, payload, title)
            .await
            .expect("ingest")
        {
            IntakeOutcome::NotAdmitted {
                code, trigger_id, ..
            } => {
                assert_eq!(code, GateCode::NotAMember);
                assert_eq!(trigger_id, ids::key(&["trigger", "github", "evt:3"]));
            }
            other => panic!("expected NotAdmitted, got {other:?}"),
        }

        // A bot addressing the agent → Inferred with the Bot basis (never
        // explicit), while an unaddressed bot in an observing scope is still
        // an inferred candidate.
        let mut bot_policy = Policy::default();
        bot_policy
            .bot_whitelist
            .insert("github".into(), ["ci-bot".to_string()].into());
        let intake4 = intake_with_policy(bot_policy).await;
        let (s, t, e, sender, name, bot, addr, payload, title) =
            ingest_args("github", "issue:4", "evt:4", "ci-bot", true, true);
        match intake4
            .ingest(&s, &t, &e, &sender, &name, bot, addr, payload, title)
            .await
            .expect("ingest")
        {
            IntakeOutcome::Admitted { admission, .. } => assert!(admission.is_inferred()),
            other => panic!("expected Admitted for bot, got {other:?}"),
        }

        // Disabled stored source → SourceOff, nothing is admitted.
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("schema");
        repo.upsert_source(&crate::domain::model::Source {
            id: "github".into(),
            kind: crate::domain::model::SourceKind::GitHub,
            name: "GitHub".into(),
            enabled: false,
            config: json!({}),
            bot_identities: vec![],
            read_cursor: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        })
        .await
        .expect("upsert source");
        let intake = TriggerIntake::new(repo);
        let (s, t, e, sender, name, bot, addr, payload, title) =
            ingest_args("github", "issue:5", "evt:5", "alice", false, true);
        match intake
            .ingest(&s, &t, &e, &sender, &name, bot, addr, payload, title)
            .await
            .expect("ingest")
        {
            IntakeOutcome::NotAdmitted { code, .. } => assert_eq!(code, GateCode::SourceOff),
            other => panic!("expected SourceOff, got {other:?}"),
        }
    }

    /// Re-ingest of the same native id is a no-op — via the legacy
    /// thread+event lookup and via the deterministic id across threads.
    #[tokio::test]
    async fn reingest_of_the_same_native_id_is_a_noop() {
        let intake = intake().await;
        let (s, t, e, sender, name, bot, addr, payload, title) =
            ingest_args("github", "issue:9", "evt:dup", "alice", false, true);

        let first = intake
            .ingest(
                &s,
                &t,
                &e,
                &sender,
                &name,
                bot,
                addr.clone(),
                payload.clone(),
                title.clone(),
            )
            .await
            .expect("first ingest");
        assert!(matches!(first, IntakeOutcome::Admitted { .. }));

        // Same thread+event: legacy dedupe.
        let second = intake
            .ingest(
                &s,
                &t,
                &e,
                &sender,
                &name,
                bot,
                addr.clone(),
                payload.clone(),
                title.clone(),
            )
            .await
            .expect("second ingest");
        assert!(matches!(second, IntakeOutcome::DuplicateDropped));

        // Same native event on a different thread: the deterministic id
        // dedupes (one trigger per native message, C3).
        let third = intake
            .ingest(
                &s,
                "issue:other",
                &e,
                &sender,
                &name,
                bot,
                addr,
                payload,
                title,
            )
            .await
            .expect("third ingest");
        assert!(matches!(third, IntakeOutcome::DuplicateDropped));
    }

    /// The follow-up override: a human message on a thread with live tickets
    /// continues the conversation without re-mentioning (gate rule 4).
    #[tokio::test]
    async fn follow_up_on_a_live_thread_is_admitted_without_rementioning() {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("schema");

        // Create the thread and a live (open) ticket subscribed to it.
        let thread = repo
            .get_or_create_thread("github", "issue:77", Some("live".into()))
            .await
            .expect("thread");
        repo.add_subscription("ticket-1", &thread.id, false)
            .await
            .expect("subscription");
        repo.create_ticket(&crate::domain::model::Ticket {
            id: "ticket-1".into(),
            short_slug: "alice-0001".into(),
            title: "Live work".into(),
            domain_kind: crate::domain::model::TicketDomain::Coding,
            stage: crate::domain::stage::TicketStage::Working,
            mandate: crate::domain::policy::Mandate {
                policy_version: "v1".into(),
                strength: crate::domain::policy::AdmissionStrength::Explicit,
                authorized_scope: "explicit_request".into(),
                matched_rule_ids: vec![],
                requester_id: "alice".into(),
                source_id: "github".into(),
            },
            origin_trigger_id: "trigger-0".into(),
            work_directory: "/tmp/ticket-1".into(),
            channels: vec![thread.id.clone()],
            active_attention: None,
            latest_report: None,
            ended_at: None,
            end_reason: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        })
        .await
        .expect("ticket");

        let intake = TriggerIntake::new(repo);
        // Unaddressed from a sender nobody listed — only the follow-up
        // override makes this visible, and it does (inferred follow-up), so
        // the message fans out to the live ticket as context.
        let (s, t, e, sender, name, bot, addr, payload, title) = ingest_args(
            "github",
            "issue:77",
            "evt:followup",
            "stranger",
            false,
            false,
        );
        match intake
            .ingest(&s, &t, &e, &sender, &name, bot, addr, payload, title)
            .await
            .expect("ingest")
        {
            IntakeOutcome::DeliveredToSubscribedTickets(tickets) => {
                assert_eq!(tickets, vec!["ticket-1".to_string()]);
            }
            other => panic!("expected fan-out to the live ticket, got {other:?}"),
        }

        // Without a live ticket the same unaddressed message is refused.
        let intake2 = self::intake().await;
        let (s, t, e, sender, name, bot, addr, payload, title) = ingest_args(
            "github",
            "issue:78",
            "evt:no-live",
            "stranger",
            false,
            false,
        );
        match intake2
            .ingest(&s, &t, &e, &sender, &name, bot, addr, payload, title)
            .await
            .expect("ingest")
        {
            IntakeOutcome::NotAdmitted { code, .. } => {
                assert_eq!(code, GateCode::NotAMember)
            }
            other => panic!("expected refusal without a live ticket, got {other:?}"),
        }
    }

    #[test]
    fn gate_settings_default_to_the_plan_matrix_mirror() {
        let settings = GateSettings::default();
        assert!(settings.scope_observes_all);
        assert!(settings.addressed_maps_to_mention);
        assert!(settings.assume_source_enabled);
        assert_eq!(
            settings.cells.listed_unaddressed,
            crate::gate::Cell::Inferred
        );
        assert_eq!(
            settings.cells.unlisted_addressed,
            crate::gate::Cell::Inferred
        );
        assert_eq!(
            settings.cells.unlisted_unaddressed,
            crate::gate::Cell::Ignore
        );
    }
}
