use std::io::{self, Write};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use phoenix_core::RunId;
use serde_json::{json, Value};

use super::{WorkerOutcome, WorkerReport, WorkerTicket};

pub(crate) const MAX_VERIFIED_SUMMARY_BYTES: usize = 16 * 1024;
pub(crate) const MAX_VERIFIED_EVIDENCE_BYTES: usize = 64 * 1024;
pub(crate) const MAX_VERIFICATION_CRITERIA: usize = 64;
const VERIFICATION_TIMEOUT: Duration = Duration::from_secs(30);

/// Number of independent checks the durable-receipt verifier performs.
const DURABLE_RECEIPT_CHECKS: usize = 4;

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
    async fn preflight(&self, ticket: &WorkerTicket) -> Result<(), String>;

    async fn verify(
        &self,
        ticket: &WorkerTicket,
        draft: &WorkerReport,
    ) -> Result<VerifiedTicketReport, String>;
}

/// The minimal, owner-scoped view of a durable run receipt needed to attest
/// that a ticket execution really happened. The host implements this from its
/// run repository; the worker never fabricates a receipt itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableRunReceipt {
    pub run_id: RunId,
    pub state: String,
    pub terminal: bool,
    pub prompt_digest: String,
    pub assistant_steps: u32,
}

#[async_trait]
pub trait DurableRunReceiptStore: Send + Sync {
    /// Load a receipt keyed by `(owner_id, run_id)`. `Ok(None)` means no such
    /// durable run exists and must never be treated as successful execution.
    async fn load_receipt(
        &self,
        owner_id: &str,
        run_id: &RunId,
    ) -> Result<Option<DurableRunReceipt>, String>;
}

/// Verifies ticket execution against a durable `run`/`run_event` receipt.
///
/// Preflight succeeds when a receipt provider is configured so the executor is
/// actually invoked; verification then fails closed unless the receipt exists,
/// is terminal, carries an assistant step and matches the ticket's prompt
/// digest. Model prose alone can never supply this evidence.
pub struct DurableReceiptTicketReportVerifier {
    owner_id: String,
    receipts: Arc<dyn DurableRunReceiptStore>,
}

impl DurableReceiptTicketReportVerifier {
    pub fn new(owner_id: impl Into<String>, receipts: Arc<dyn DurableRunReceiptStore>) -> Self {
        Self {
            owner_id: owner_id.into(),
            receipts,
        }
    }
}

#[async_trait]
impl TicketReportVerifier for DurableReceiptTicketReportVerifier {
    async fn preflight(&self, _ticket: &WorkerTicket) -> Result<(), String> {
        // A receipt provider is configured; allow the agent turn to run so a
        // real receipt can be produced. Verification happens after execution.
        Ok(())
    }

    async fn verify(
        &self,
        ticket: &WorkerTicket,
        draft: &WorkerReport,
    ) -> Result<VerifiedTicketReport, String> {
        let raw_run_id = draft
            .evidence
            .as_deref()
            .and_then(|evidence| serde_json::from_str::<Value>(evidence).ok())
            .and_then(|value| {
                value
                    .get("run_id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .ok_or_else(|| "the executor did not report a durable run id".to_string())?;
        let run_id = raw_run_id
            .parse::<RunId>()
            .map_err(|_| "the executor reported an invalid run id".to_string())?;
        let receipt = self
            .receipts
            .load_receipt(&self.owner_id, &run_id)
            .await?
            .ok_or_else(|| "no durable run receipt exists for the claimed execution".to_string())?;
        if receipt.run_id != run_id {
            return Err("the run receipt belongs to a different run".into());
        }
        if !receipt.terminal {
            return Err("the run receipt is not in a terminal state".into());
        }
        let expected_digest = prompt_digest(&ticket_execution_prompt(ticket));
        if receipt.prompt_digest != expected_digest {
            return Err("the run receipt prompt digest does not match the ticket task".into());
        }
        if receipt.assistant_steps == 0 {
            return Err("the run receipt carries no assistant step".into());
        }
        if receipt.state != "completed" {
            return Err(format!(
                "the run ended in `{}`; only a completed run verifies work",
                receipt.state
            ));
        }
        let mut summary = draft.summary.clone();
        if summary.len() > MAX_VERIFIED_SUMMARY_BYTES {
            let mut end = MAX_VERIFIED_SUMMARY_BYTES;
            while end > 0 && !summary.is_char_boundary(end) {
                end -= 1;
            }
            summary.truncate(end);
        }
        if summary.trim().is_empty() {
            return Err("the verified run produced no textual result".into());
        }
        Ok(VerifiedTicketReport {
            board_id: ticket.board_id.clone(),
            card_id: ticket.card_id.clone(),
            run_id,
            checked_criteria: DURABLE_RECEIPT_CHECKS,
            summary,
            evidence: json!({
                "passed": true,
                "verified_by": "durable_run_receipt",
                "run_id": run_id.to_string(),
                "state": receipt.state,
                "assistant_steps": receipt.assistant_steps,
                "prompt_digest": receipt.prompt_digest,
            }),
            progress: None,
        })
    }
}

/// Canonical prompt for a ticket execution turn. The host executor and the
/// verifier must use the same builder so the receipt's prompt digest matches.
pub fn ticket_execution_prompt(ticket: &WorkerTicket) -> String {
    format!(
        "You are Phoenix Autonomous Superagent Worker executing Kanban ticket '{}' ({}).\nDescription:\n{}\n\nExecute any needed analysis and produce a concise resolution summary and verification steps.",
        ticket.title,
        ticket.card_id,
        ticket.description.as_deref().unwrap_or("(no description)")
    )
}

/// Deterministic, dependency-free digest used to bind a durable run receipt to
/// the exact ticket task that was executed. This is an integrity check, not a
/// signature: it detects a mismatched or tampered receipt.
pub fn prompt_digest(text: &str) -> String {
    const OFFSET: u64 = 1469598103934665603;
    const PRIME: u64 = 1099511628211;
    let mut hash = OFFSET;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    format!("{:016x}:{:x}", hash, text.len())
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
        // A real failure/blocked/failed outcome is preserved; never promote it.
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
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeReceiptStore {
        receipt: Mutex<Option<DurableRunReceipt>>,
        loads: AtomicUsize,
    }

    use std::sync::atomic::{AtomicUsize, Ordering};

    #[async_trait]
    impl DurableRunReceiptStore for FakeReceiptStore {
        async fn load_receipt(
            &self,
            _owner_id: &str,
            _run_id: &RunId,
        ) -> Result<Option<DurableRunReceipt>, String> {
            self.loads.fetch_add(1, Ordering::Relaxed);
            Ok(self.receipt.lock().unwrap().clone())
        }
    }

    fn verifier(store: &Arc<FakeReceiptStore>) -> DurableReceiptTicketReportVerifier {
        DurableReceiptTicketReportVerifier::new("local", store.clone())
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

    fn receipt(run_id: RunId) -> DurableRunReceipt {
        DurableRunReceipt {
            run_id,
            state: "completed".into(),
            terminal: true,
            prompt_digest: prompt_digest(&ticket_execution_prompt(&ticket())),
            assistant_steps: 2,
        }
    }

    fn draft() -> WorkerReport {
        WorkerReport {
            outcome: WorkerOutcome::Ready,
            summary: "I completed everything".into(),
            evidence: Some(json!({"passed":true,"run_id":RunId::new().to_string()}).to_string()),
            progress: Some(1.0),
        }
    }

    #[tokio::test]
    async fn a_real_durable_receipt_verifies_the_executor_output() {
        let store = Arc::new(FakeReceiptStore::default());
        let run_id = RunId::new();
        *store.receipt.lock().unwrap() = Some(receipt(run_id));
        let mut draft = draft();
        draft.evidence = Some(json!({"run_id": run_id.to_string()}).to_string());

        let report = verify_report(&verifier(&store), &ticket(), draft).await;
        assert_eq!(report.outcome, WorkerOutcome::Ready);
        assert_eq!(report.progress, None);
        let evidence: Value = serde_json::from_str(report.evidence.as_deref().unwrap()).unwrap();
        assert_eq!(evidence["ticket_execution"]["run_id"], run_id.to_string());
        assert_eq!(
            evidence["ticket_execution"]["checked_criteria"].as_u64(),
            Some(DURABLE_RECEIPT_CHECKS as u64)
        );
        assert_eq!(
            evidence["ticket_execution"]["evidence"]["verified_by"],
            "durable_run_receipt"
        );
        assert_eq!(evidence["signal_kind"], "run_failed");
        assert_eq!(store.loads.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn model_prose_cannot_supply_a_missing_receipt() {
        let store = Arc::new(FakeReceiptStore::default());
        let report = verify_report(&verifier(&store), &ticket(), draft()).await;
        assert_eq!(report.outcome, WorkerOutcome::Blocked);
        assert_eq!(report.progress, None);
        assert_eq!(report.evidence, ticket().evidence);
        assert!(report.summary.contains("no durable run receipt"));
        assert!(!report.summary.contains("I completed everything"));
    }

    fn tampered_digest(mut receipt: DurableRunReceipt) -> DurableRunReceipt {
        receipt.prompt_digest = "tampered".into();
        receipt
    }

    fn non_terminal(mut receipt: DurableRunReceipt) -> DurableRunReceipt {
        receipt.terminal = false;
        receipt
    }

    fn no_assistant_step(mut receipt: DurableRunReceipt) -> DurableRunReceipt {
        receipt.assistant_steps = 0;
        receipt
    }

    fn failed_state(mut receipt: DurableRunReceipt) -> DurableRunReceipt {
        receipt.state = "failed".into();
        receipt
    }

    #[tokio::test]
    async fn tampered_digest_non_terminal_and_missing_assistant_step_fail_closed() {
        type ReceiptMutator = fn(DurableRunReceipt) -> DurableRunReceipt;
        let cases: [(&str, ReceiptMutator); 4] = [
            ("does not match the ticket task", tampered_digest),
            ("not in a terminal state", non_terminal),
            ("no assistant step", no_assistant_step),
            ("only a completed run", failed_state),
        ];
        for (expected, mutate) in cases {
            let store = Arc::new(FakeReceiptStore::default());
            let run_id = RunId::new();
            *store.receipt.lock().unwrap() = Some(mutate(receipt(run_id)));
            let mut draft = draft();
            draft.evidence = Some(json!({"run_id": run_id.to_string()}).to_string());
            let report = verify_report(&verifier(&store), &ticket(), draft).await;
            assert_eq!(report.outcome, WorkerOutcome::Blocked, "{expected}");
            assert!(report.summary.contains(expected), "{}", report.summary);
        }
    }

    struct RefusingVerifier;

    #[async_trait]
    impl TicketReportVerifier for RefusingVerifier {
        async fn preflight(&self, _ticket: &WorkerTicket) -> Result<(), String> {
            Ok(())
        }
        async fn verify(
            &self,
            _ticket: &WorkerTicket,
            _draft: &WorkerReport,
        ) -> Result<VerifiedTicketReport, String> {
            Err("evidence provider unavailable".into())
        }
    }

    #[tokio::test]
    async fn a_failed_model_outcome_is_never_promoted_to_ready() {
        let mut draft = draft();
        draft.outcome = WorkerOutcome::Failed;
        draft.summary = "compiler error E0308".into();
        let report = verify_report(&RefusingVerifier, &ticket(), draft.clone()).await;
        assert_eq!(report.outcome, WorkerOutcome::Failed);
        assert_eq!(report.summary, "compiler error E0308");
    }

    #[tokio::test]
    async fn preflight_allows_execution_when_a_receipt_provider_is_configured() {
        let store = Arc::new(FakeReceiptStore::default());
        assert!(preflight_ticket(&verifier(&store), &ticket())
            .await
            .is_none());
        assert_eq!(store.loads.load(Ordering::Relaxed), 0);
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

    #[test]
    fn prompt_digest_is_stable_and_task_specific() {
        let first = prompt_digest(&ticket_execution_prompt(&ticket()));
        assert_eq!(first, prompt_digest(&ticket_execution_prompt(&ticket())));
        let mut other = ticket();
        other.title = "A different task".into();
        assert_ne!(first, prompt_digest(&ticket_execution_prompt(&other)));
    }
}
