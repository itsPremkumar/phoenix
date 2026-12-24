use chrono::Utc;
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};
use tracing::info;

use crate::domain::model::{Thread, Trigger};
use crate::gate::{self, ActorRef, Addressing, Admission, AdmissionCells, GateCode, GateInput};
use crate::ids;
use crate::storage::SuperagentRepository;

#[derive(Debug)]
pub enum IntakeOutcome {
    DeliveredToSubscribedTickets(Vec<String>),
    ReadyForEval {
        trigger: Trigger,
        thread: Thread,
    },
    DuplicateDropped,
    Admitted {
        trigger: Trigger,
        thread: Thread,
        admission: Admission,
    },
    NotAdmitted {
        trigger_id: String,
        thread_id: String,
        code: GateCode,
    },
}

#[derive(Debug, Clone)]
pub struct GateSettings {
    pub scope_observes_all: bool,
    pub cells: AdmissionCells,
    pub addressed_maps_to_mention: bool,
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

    pub fn with_gate_settings(mut self, settings: GateSettings) -> Self {
        self.gate_settings = settings;
        self
    }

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
        let thread = self
            .repo
            .get_or_create_thread(source_id, external_thread_id, thread_title)
            .await?;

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

        let mut hasher = Sha256::new();
        hasher.update(payload.to_string().as_bytes());
        let payload_hash = hex::encode(hasher.finalize());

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

        Ok(IntakeOutcome::Admitted {
            trigger,
            thread,
            admission,
        })
    }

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
            SurrealEngine::open_isolated()
                .await
                .expect("isolated surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("schema");
        TriggerIntake::new(repo)
    }

    async fn intake_with_policy(policy: Policy) -> TriggerIntake {
        let engine = Arc::new(
            SurrealEngine::open_isolated()
                .await
                .expect("isolated surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("schema");
        repo.save_policy(&policy).await.expect("save policy");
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

    #[tokio::test]
    async fn gate_dispositions_are_pinned_at_intake() {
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

        let engine = Arc::new(
            SurrealEngine::open_isolated()
                .await
                .expect("isolated surreal open failed"),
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

    #[tokio::test]
    async fn follow_up_on_a_live_thread_is_admitted_without_rementioning() {
        let engine = Arc::new(
            SurrealEngine::open_isolated()
                .await
                .expect("isolated surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("schema");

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
