//! A host evidence boundary: a model's report cannot certify its own execution.

use std::io::{self, Write};
use std::time::Duration;

use async_trait::async_trait;
use phoenix_core::RunId;
use serde_json::{json, Value};

use super::{WorkerOutcome, WorkerReport, WorkerTicket};

pub(crate) const MAX_VERIFIED_SUMMARY_BYTES: usize = 16 * 1024;
pub(crate) const MAX_VERIFIED_EVIDENCE_BYTES: usize = 64 * 1024;
pub(crate) const MAX_VERIFICATION_CRITERIA: usize = 64;
const VERIFICATION_TIMEOUT: Duration = Duration::from_secs(30);

/// Produced by a trusted host verifier, never deserialized from model prose.
/// Persistence and acceptance collectors remain owned by their existing layers.
pub struct VerifiedTicketReport {
    pub board_id: String,
    pub card_id: String,
    pub run_id: RunId,
    pub checked_criteria: usize,
    pub summary: String,
    pub evidence: Value,
    pub progress: Option<f64>,
}

#[async_trait]
pub trait TicketReportVerifier: Send + Sync {
    /// Require an authorized assignment and supported, configured acceptance
    /// measurements before invoking an executor or spending provider budget.
    async fn preflight(&self, ticket: &WorkerTicket) -> Result<(), String>;

    /// Validate durable, owner-scoped execution and independent acceptance.
    /// Report metadata is a reference to inspect, not trusted proof by itself.
    async fn verify(
        &self,
        ticket: &WorkerTicket,
        draft: &WorkerReport,
    ) -> Result<VerifiedTicketReport, String>;
}

/// Fail closed until a lifecycle-managed host evidence provider is selected.
/// Unlike a permissive default, this cannot promote a model answer to `Ready`.
pub struct RequiredTicketReportVerifier;

#[async_trait]
impl TicketReportVerifier for RequiredTicketReportVerifier {
    async fn preflight(&self, _ticket: &WorkerTicket) -> Result<(), String> {
        Err("no trusted durable ticket-execution evidence provider is configured".into())
    }

    async fn verify(
        &self,
        _ticket: &WorkerTicket,
        _draft: &WorkerReport,
    ) -> Result<VerifiedTicketReport, String> {
        Err("no trusted durable ticket-execution evidence provider is configured".into())
    }
}

fn blocked(ticket: &WorkerTicket, reason: &str) -> WorkerReport {
    const PREFIX: &str = "Execution result not verified: ";
    let mut end = reason.len().min(MAX_VERIFIED_SUMMARY_BYTES - PREFIX.len());
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    let summary = format!("{PREFIX}{}", &reason[..end]);
    WorkerReport {
        outcome: WorkerOutcome::Blocked,
        summary,
        evidence: ticket
            .evidence
            .as_ref()
            .filter(|evidence| evidence.len() <= MAX_VERIFIED_EVIDENCE_BYTES)
            .cloned(),
        progress: None,
    }
}

#[derive(Default)]
struct BoundedEvidence(Vec<u8>);

impl Write for BoundedEvidence {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_VERIFIED_EVIDENCE_BYTES.saturating_sub(self.0.len()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "verified evidence exceeds its 64 KiB bound",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) async fn preflight_ticket(
    verifier: &dyn TicketReportVerifier,
    ticket: &WorkerTicket,
) -> Option<WorkerReport> {
    if ticket
        .evidence
        .as_ref()
        .is_some_and(|evidence| evidence.len() > MAX_VERIFIED_EVIDENCE_BYTES)
    {
        return Some(blocked(ticket, "ticket evidence exceeds its 64 KiB bound"));
    }
    match tokio::time::timeout(VERIFICATION_TIMEOUT, verifier.preflight(ticket)).await {
        Ok(Ok(())) => None,
        Ok(Err(reason)) => Some(blocked(ticket, &reason)),
        Err(_) => Some(blocked(ticket, "the host execution preflight timed out")),
    }
}

pub(crate) async fn verify_report(
    verifier: &dyn TicketReportVerifier,
    ticket: &WorkerTicket,
    draft: WorkerReport,
) -> WorkerReport {
    verify_report_with_timeout(verifier, ticket, draft, VERIFICATION_TIMEOUT).await
}

async fn verify_report_with_timeout(
    verifier: &dyn TicketReportVerifier,
    ticket: &WorkerTicket,
    draft: WorkerReport,
    timeout: Duration,
) -> WorkerReport {
    if draft.outcome != WorkerOutcome::Ready {
        return draft;
    }
    if ticket
        .evidence
        .as_ref()
        .is_some_and(|evidence| evidence.len() > MAX_VERIFIED_EVIDENCE_BYTES)
    {
        return blocked(ticket, "ticket evidence exceeds its 64 KiB bound");
    }
    let verified = match tokio::time::timeout(timeout, verifier.verify(ticket, &draft)).await {
        Ok(Ok(verified)) => verified,
        Ok(Err(reason)) => return blocked(ticket, &reason),
        Err(_) => return blocked(ticket, "the host evidence verifier timed out"),
    };
    if verified.board_id != ticket.board_id || verified.card_id != ticket.card_id {
        return blocked(
            ticket,
            "verification belongs to a different board or ticket",
        );
    }
    if verified.checked_criteria == 0
        || verified.checked_criteria > MAX_VERIFICATION_CRITERIA
        || verified.summary.trim().is_empty()
        || verified.summary.len() > MAX_VERIFIED_SUMMARY_BYTES
        || !verified.evidence.is_object()
        || verified
            .evidence
            .as_object()
            .is_some_and(|object| object.is_empty())
        || verified.evidence.get("passed").and_then(Value::as_bool) != Some(true)
        || verified
            .progress
            .is_some_and(|progress| !progress.is_finite() || !(0.0..=1.0).contains(&progress))
    {
        return blocked(
            ticket,
            "the host did not return bounded, positive acceptance evidence",
        );
    }
    let mut evidence = ticket
        .evidence
        .as_deref()
        .and_then(|source| serde_json::from_str::<Value>(source).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    evidence.as_object_mut().expect("object was validated").insert("ticket_execution".into(), json!({
        "board_id": verified.board_id, "card_id": verified.card_id,
        "run_id": verified.run_id.to_string(), "checked_criteria": verified.checked_criteria,
        "evidence": verified.evidence,
    }));
    let mut writer = BoundedEvidence::default();
    if serde_json::to_writer(&mut writer, &evidence).is_err() {
        return blocked(ticket, "verified evidence exceeds its 64 KiB bound");
    }
    let evidence = String::from_utf8(writer.0).expect("JSON serialization always produces UTF-8");
    WorkerReport {
        outcome: WorkerOutcome::Ready,
        summary: verified.summary,
        evidence: Some(evidence),
        progress: verified.progress,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct HostVerifier {
        wrong_ticket: bool,
        criteria: usize,
        progress: Option<f64>,
    }

    #[async_trait]
    impl TicketReportVerifier for HostVerifier {
        async fn preflight(&self, _ticket: &WorkerTicket) -> Result<(), String> {
            Ok(())
        }
        async fn verify(
            &self,
            ticket: &WorkerTicket,
            _draft: &WorkerReport,
        ) -> Result<VerifiedTicketReport, String> {
            Ok(VerifiedTicketReport {
                board_id: ticket.board_id.clone(),
                card_id: if self.wrong_ticket {
                    "another-ticket".into()
                } else {
                    ticket.card_id.clone()
                },
                run_id: RunId::new(),
                checked_criteria: self.criteria,
                summary: "Host-verified work".into(),
                evidence: json!({"criterion":"fixture receipt", "passed":true}),
                progress: self.progress,
            })
        }
    }

    fn ticket() -> WorkerTicket {
        WorkerTicket {
            card_id: "card-one".into(),
            board_id: "board-one".into(),
            title: "Task".into(),
            description: None,
            evidence: Some(json!({"signal_kind":"run_failed"}).to_string()),
        }
    }

    fn draft() -> WorkerReport {
        WorkerReport {
            outcome: WorkerOutcome::Ready,
            summary: "I completed everything".into(),
            evidence: Some(json!({"passed":true,"model_claim":"all tests passed"}).to_string()),
            progress: Some(1.0),
        }
    }

    #[tokio::test]
    async fn model_prose_and_source_metadata_cannot_supply_missing_host_evidence() {
        let ticket = ticket();
        let report = verify_report(&RequiredTicketReportVerifier, &ticket, draft()).await;
        assert_eq!(report.outcome, WorkerOutcome::Blocked);
        assert_eq!(report.progress, None);
        assert_eq!(report.evidence, ticket.evidence);
        assert!(report.summary.contains("no trusted durable"));
        assert!(!report.summary.contains("I completed everything"));
    }

    #[tokio::test]
    async fn trusted_verification_replaces_model_claims_and_retains_unknown_progress() {
        let report = verify_report(
            &HostVerifier {
                wrong_ticket: false,
                criteria: 1,
                progress: None,
            },
            &ticket(),
            draft(),
        )
        .await;
        assert_eq!(report.outcome, WorkerOutcome::Ready);
        assert_eq!(report.summary, "Host-verified work");
        assert_eq!(report.progress, None);
        let evidence: Value = serde_json::from_str(report.evidence.as_deref().unwrap()).unwrap();
        assert_eq!(evidence["ticket_execution"]["card_id"], "card-one");
        assert_eq!(evidence["ticket_execution"]["checked_criteria"], 1);
        assert_eq!(evidence["signal_kind"], "run_failed");
        assert!(evidence.get("model_claim").is_none());
    }

    #[tokio::test]
    async fn wrong_ticket_empty_criteria_and_invalid_progress_fail_closed() {
        for verifier in [
            HostVerifier {
                wrong_ticket: true,
                criteria: 1,
                progress: Some(1.0),
            },
            HostVerifier {
                wrong_ticket: false,
                criteria: 0,
                progress: Some(1.0),
            },
            HostVerifier {
                wrong_ticket: false,
                criteria: 65,
                progress: Some(1.0),
            },
            HostVerifier {
                wrong_ticket: false,
                criteria: 1,
                progress: Some(f64::NAN),
            },
            HostVerifier {
                wrong_ticket: false,
                criteria: 1,
                progress: Some(1.1),
            },
        ] {
            let report = verify_report(&verifier, &ticket(), draft()).await;
            assert_eq!(report.outcome, WorkerOutcome::Blocked);
            assert_eq!(report.progress, None);
        }
    }

    #[tokio::test]
    async fn missing_host_provider_refuses_execution_before_an_executor_is_called() {
        let refusal = preflight_ticket(&RequiredTicketReportVerifier, &ticket())
            .await
            .unwrap();
        assert_eq!(refusal.outcome, WorkerOutcome::Blocked);
        assert_eq!(refusal.progress, None);
        assert!(preflight_ticket(
            &HostVerifier {
                wrong_ticket: false,
                criteria: 1,
                progress: None
            },
            &ticket()
        )
        .await
        .is_none());
    }

    struct InvalidEvidenceVerifier {
        evidence: Value,
    }

    #[async_trait]
    impl TicketReportVerifier for InvalidEvidenceVerifier {
        async fn preflight(&self, _ticket: &WorkerTicket) -> Result<(), String> {
            Ok(())
        }
        async fn verify(
            &self,
            ticket: &WorkerTicket,
            _draft: &WorkerReport,
        ) -> Result<VerifiedTicketReport, String> {
            Ok(VerifiedTicketReport {
                board_id: ticket.board_id.clone(),
                card_id: ticket.card_id.clone(),
                run_id: RunId::new(),
                checked_criteria: 1,
                summary: "Untrusted verification shape".into(),
                evidence: self.evidence.clone(),
                progress: Some(1.0),
            })
        }
    }

    #[tokio::test]
    async fn negative_unknown_and_oversized_measurements_are_not_positive_verification() {
        for evidence in [
            json!({"passed":false}),
            json!({"measured":true}),
            json!({"passed":true,"detail":"x".repeat(MAX_VERIFIED_EVIDENCE_BYTES)}),
        ] {
            let report =
                verify_report(&InvalidEvidenceVerifier { evidence }, &ticket(), draft()).await;
            assert_eq!(report.outcome, WorkerOutcome::Blocked);
            assert_eq!(report.progress, None);
        }
        let mut ticket = ticket();
        ticket.evidence = Some("x".repeat(MAX_VERIFIED_EVIDENCE_BYTES + 1));
        let report = preflight_ticket(&RequiredTicketReportVerifier, &ticket)
            .await
            .unwrap();
        assert_eq!(report.outcome, WorkerOutcome::Blocked);
        assert_eq!(report.evidence, None);
    }

    struct StalledVerifier;

    #[async_trait]
    impl TicketReportVerifier for StalledVerifier {
        async fn preflight(&self, _ticket: &WorkerTicket) -> Result<(), String> {
            Ok(())
        }
        async fn verify(
            &self,
            _ticket: &WorkerTicket,
            _draft: &WorkerReport,
        ) -> Result<VerifiedTicketReport, String> {
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn a_stalled_verifier_has_a_bounded_fail_closed_outcome() {
        let report = verify_report_with_timeout(
            &StalledVerifier,
            &ticket(),
            draft(),
            Duration::from_millis(1),
        )
        .await;
        assert_eq!(report.outcome, WorkerOutcome::Blocked);
        assert_eq!(report.progress, None);
        assert!(report.summary.contains("timed out"));
    }

    #[test]
    fn failure_text_is_bounded_without_splitting_multibyte_characters() {
        let report = blocked(&ticket(), &"界".repeat(MAX_VERIFIED_SUMMARY_BYTES));
        assert!(report.summary.len() <= MAX_VERIFIED_SUMMARY_BYTES);
        assert!(report.summary.is_char_boundary(report.summary.len()));
        let mut writer = BoundedEvidence::default();
        assert!(writer
            .write_all(&vec![0; MAX_VERIFIED_EVIDENCE_BYTES + 1])
            .is_err());
        assert!(
            writer.0.is_empty(),
            "oversized writes must be refused before allocation"
        );
    }
}
