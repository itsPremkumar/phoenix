use phoenix_core::{PhoenixError, Result};

use crate::confidence::{self, ScoredConfidence};
use crate::{
    HybridHit, HybridRetriever, MemoryItem, MemoryService, MemoryType, MemoryWrite, Provenance,
    ProvenanceSource, RetrievalOptions,
};

const MAX_OPERATION_BYTES: usize = 256;
const MAX_SUMMARY_BYTES: usize = 4_096;
const MAX_RUN_REFERENCE_BYTES: usize = 512;

#[derive(Clone)]
pub struct FailureRecoveryService {
    memory: MemoryService,
    retriever: HybridRetriever,
}

impl FailureRecoveryService {
    pub fn new(memory: MemoryService) -> Self {
        let retriever = HybridRetriever::new(memory.clone());
        Self { memory, retriever }
    }

    pub fn bind_memory(&self, memory: MemoryService) -> Self {
        Self {
            retriever: self.retriever.bind_memory(memory.clone()),
            memory,
        }
    }

    pub async fn record_outcome(
        &self,
        scope: &str,
        run_ref: &str,
        operation: &str,
        failure_summary: &str,
        recovery_summary: Option<&str>,
        recovered: bool,
    ) -> Result<MemoryItem> {
        validate_text("scope", scope, 256)?;
        validate_text("run reference", run_ref, MAX_RUN_REFERENCE_BYTES)?;
        validate_text("operation", operation, MAX_OPERATION_BYTES)?;
        validate_text("failure summary", failure_summary, MAX_SUMMARY_BYTES)?;
        if let Some(summary) = recovery_summary {
            validate_text("recovery summary", summary, MAX_SUMMARY_BYTES)?;
        }

        let recovery = recovery_summary
            .filter(|summary| !summary.trim().is_empty())
            .unwrap_or("no recovery steps recorded");
        // DL-05: recovery status is an outcome label, not a measured
        // confidence. The old 0.8/0.55 numbers invented evidence; keep the
        // value unknown and disclose its basis in the stored record itself.
        let honest = ScoredConfidence::unmeasured();
        let content = outcome_content(
            run_ref.trim(),
            operation.trim(),
            recovered,
            failure_summary.trim(),
            recovery.trim(),
            honest,
        );
        let mut write = MemoryWrite::new(MemoryType::Event, content)
            .in_scope(scope.trim())
            .with_summary(format!(
                "{}: {}",
                operation.trim(),
                if recovered { "recovered" } else { "unresolved" }
            ));
        write.source_kind = Some("execution_failure".into());
        write.source_ref = Some(run_ref.trim().into());
        write.tags = vec![
            "failure".into(),
            "recovery".into(),
            if recovered { "recovered" } else { "unresolved" }.into(),
        ];
        write.confidence = honest.value;
        write.importance = Some(0.85);
        write.provenance =
            Provenance::single(ProvenanceSource::new("run").with_reference(run_ref.trim()));
        self.memory.write(write).await
    }

    pub async fn recall(&self, query: &str, scope: &str, limit: usize) -> Result<Vec<HybridHit>> {
        validate_text("query", query, 512)?;
        validate_text("scope", scope, 256)?;
        let options = RetrievalOptions {
            limit: limit.clamp(1, 50),
            candidate_limit: limit.clamp(1, 50).saturating_mul(4).min(200),
            types: vec![MemoryType::Event],
            ..RetrievalOptions::default()
        };
        let hits = self
            .retriever
            .retrieve(query.trim(), Some(scope.trim()), &options)
            .await?;
        Ok(hits
            .into_iter()
            .filter(|hit| hit.item.tags.iter().any(|tag| tag == "failure"))
            .take(limit.clamp(1, 50))
            .collect())
    }

    pub fn memory_service(&self) -> &MemoryService {
        &self.memory
    }
}

/// The stored narrative always discloses the confidence basis so a recovery
/// outcome is never mistaken for a measured confidence score (DL-05).
fn outcome_content(
    run_ref: &str,
    operation: &str,
    recovered: bool,
    failure_summary: &str,
    recovery: &str,
    honest: ScoredConfidence,
) -> String {
    format!(
        "Run: {}\nOperation: {}\nOutcome: {}\nFailure: {}\nRecovery: {}\nConfidence basis: {} (not measured evidence)",
        run_ref,
        operation,
        if recovered { "recovered" } else { "unresolved" },
        failure_summary,
        recovery,
        honest.basis,
    )
}

fn validate_text(field: &str, value: &str, max_bytes: usize) -> Result<()> {
    let value = value.trim();
    if value.is_empty() {
        return Err(PhoenixError::Invalid(format!(
            "failure memory {field} cannot be empty"
        )));
    }
    if value.len() > max_bytes {
        return Err(PhoenixError::Invalid(format!(
            "failure memory {field} exceeds {max_bytes} bytes"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(PhoenixError::Invalid(format!(
            "failure memory {field} contains control characters"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[tokio::test]
    async fn records_and_recalls_a_failure_outcome_in_the_shared_store() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage_surrealdb::Store::new(&directory.path().join("failure-memory.db"))
                .unwrap(),
        );
        let service = FailureRecoveryService::new(MemoryService::new(store));
        let item = service
            .record_outcome(
                "workspace",
                "run-42",
                "git commit",
                "the commit was rejected because the branch was behind",
                Some("fetch and rebase before retrying"),
                true,
            )
            .await
            .unwrap();
        assert_eq!(item.memory_type, MemoryType::Event);
        assert_eq!(item.source_ref.as_deref(), Some("run-42"));
        assert!(item.tags.iter().any(|tag| tag == "recovered"));
        let hits = service
            .recall("branch behind rebase", "workspace", 5)
            .await
            .unwrap();
        assert!(hits.iter().any(|hit| hit.item.id == item.id));
    }

    #[test]
    fn rejects_empty_or_unbounded_inputs() {
        assert!(validate_text("operation", "  ", MAX_OPERATION_BYTES).is_err());
        assert!(validate_text(
            "summary",
            &"x".repeat(MAX_SUMMARY_BYTES + 1),
            MAX_SUMMARY_BYTES
        )
        .is_err());
    }

    /// DL-05 regression: neither a recovered nor an unresolved outcome may
    /// invent a numeric confidence. Both keep the value unknown and disclose
    /// the basis in the stored narrative.
    #[test]
    fn an_outcome_never_invents_a_measured_confidence() {
        let honest = ScoredConfidence::unmeasured();
        assert_eq!(honest.value, None);
        assert_eq!(honest.basis, confidence::basis::UNMEASURED);

        for recovered in [true, false] {
            let content = outcome_content(
                "run-42",
                "git commit",
                recovered,
                "the commit was rejected",
                "fetch and rebase",
                honest,
            );
            assert!(
                content.contains("Confidence basis: unmeasured (not measured evidence)"),
                "the basis must be explicit in the stored record: {content:?}"
            );
            assert!(
                !content.contains("0.8") && !content.contains("0.55"),
                "no fabricated score may appear: {content:?}"
            );
        }
    }
}
