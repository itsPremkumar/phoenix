//! Verification: the independent gate between "the executor returned" and "the
//! result is promoted to `completed`".
//!
//! The platform document's rule is explicit: *independent, evidence-based
//! review; no unverified completion promotion*. A verifier sees the request, the
//! resolved spec and the raw result, and either approves or refuses with named
//! reasons. Verification never rewrites the result — it only promotes or
//! refuses.
//!
//! Three reusable verifiers ship here: [`EvidenceVerifier`] (the answer exists,
//! is not a bare refusal, and respects the preset's citation guidelines),
//! [`OutputSchemaVerifier`] (the structured output satisfies the run's schema),
//! and [`VerifierChain`] (all verifiers must approve). A run with no verifier
//! configured promotes directly.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::SubagentResult;
use crate::spawn::{ChildContext, ChildResult};

/// What a verifier concluded about one result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verdict {
    /// Whether the result may be promoted to `completed`.
    pub approved: bool,
    /// A 0.0–1.0 confidence score the verifier assigns; advisory, never a gate
    /// by itself (relevance is not truth).
    pub score: f64,
    /// The named reasons behind the verdict, human-readable.
    pub reasons: Vec<String>,
}

impl Verdict {
    /// An approving verdict with reasons.
    pub fn approve(reasons: Vec<String>) -> Self {
        Self {
            approved: true,
            score: 1.0,
            reasons,
        }
    }

    /// A refusing verdict with reasons.
    pub fn refuse(reasons: Vec<String>) -> Self {
        Self {
            approved: false,
            score: 0.0,
            reasons,
        }
    }
}

/// The input one verifier receives: everything the run knows, read-only.
#[derive(Debug, Clone)]
pub struct VerifyInput<'a> {
    pub ctx: &'a ChildContext,
    pub result: &'a ChildResult,
}

/// The verifier port. Implementations must be deterministic and side-effect
/// free: verification judges, it never mutates.
#[async_trait]
pub trait SubagentVerifier: Send + Sync {
    async fn verify(&self, input: &VerifyInput<'_>) -> SubagentResult<Verdict>;

    /// The verifier's stable short name.
    fn verifier_name(&self) -> &str {
        "verifier"
    }
}

/// The baseline evidence check: the answer is non-empty, is not a bare
/// apology/refusal, and — when the preset contributes citation guidelines —
/// the answer either cites sources or says plainly that none were found.
pub struct EvidenceVerifier {
    require_citations: bool,
}

impl EvidenceVerifier {
    /// The strict form: citation guidelines are enforced when present.
    pub fn strict() -> Self {
        Self {
            require_citations: true,
        }
    }

    /// The lenient form: only the baseline checks run.
    pub fn lenient() -> Self {
        Self {
            require_citations: false,
        }
    }
}

#[async_trait]
impl SubagentVerifier for EvidenceVerifier {
    async fn verify(&self, input: &VerifyInput<'_>) -> SubagentResult<Verdict> {
        let mut reasons = Vec::new();
        let answer = input.result.answer.trim();
        if answer.is_empty() {
            return Ok(Verdict::refuse(vec![
                "the answer is empty; an empty answer is not evidence".into(),
            ]));
        }
        if answer.chars().count() < 8 {
            reasons.push("the answer is suspiciously short".into());
        }

        let lowered = answer.to_ascii_lowercase();
        let bare_refusal = ["i cannot", "i can't", "i was unable", "no answer"]
            .iter()
            .any(|phrase| lowered.starts_with(phrase) || lowered == *phrase)
            && answer.chars().count() < 200;
        if bare_refusal {
            reasons.push("the answer is a bare refusal without a follow-up".into());
        }

        let cites =
            lowered.contains("[s1]") || lowered.contains("[s2]") || lowered.contains("[s3]");
        let says_unverified = lowered.contains("unverified") || lowered.contains("could not find");
        if self.require_citations
            && input
                .ctx
                .spec
                .guidelines
                .iter()
                .any(|guideline| guideline.contains("source"))
        {
            if !(cites || says_unverified) {
                reasons.push(
                    "the preset requires citations and the answer neither cites nor marks claims unverified"
                        .into(),
                );
            }
        }

        if reasons.is_empty() {
            Ok(Verdict::approve(vec!["the answer carries evidence".into()]))
        } else {
            Ok(Verdict {
                approved: false,
                score: 0.0,
                reasons,
            })
        }
    }

    fn verifier_name(&self) -> &str {
        "evidence"
    }
}

/// The structured-output check: when the run declared an `output_schema`, the
/// child's structured result must satisfy its `type`, `required` and `enum`
/// constraints. This is a deliberately small JSON-Schema subset — the one the
/// platform's tool schemas already use — not a full validator.
pub struct OutputSchemaVerifier;

impl OutputSchemaVerifier {
    /// Validate one value against the small schema subset. `path` names the
    /// position for the refusal message.
    pub fn validate(schema: &Value, value: &Value, path: &str, reasons: &mut Vec<String>) {
        let schema_type = schema.get("type").and_then(Value::as_str);
        let matches_type = match schema_type {
            Some("object") => value.is_object(),
            Some("array") => value.is_array(),
            Some("string") => value.is_string(),
            Some("number") => value.is_number(),
            Some("boolean") => value.is_boolean(),
            Some("null") => value.is_null(),
            _ => true,
        };
        if let Some(schema_type) = schema_type {
            if !matches_type {
                reasons.push(format!("{path} must be of type {schema_type}"));
                return;
            }
        }
        if let Some(options) = schema.get("enum").and_then(Value::as_array) {
            if !options.contains(value) {
                reasons.push(format!("{path} is not one of the enumerated options"));
                return;
            }
        }
        if let Some(object) = value.as_object() {
            for required in schema
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !object.contains_key(required) {
                    reasons.push(format!("{path} is missing the required key '{required}'"));
                }
            }
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                for (key, property_schema) in properties {
                    if let Some(property_value) = object.get(key) {
                        Self::validate(
                            property_schema,
                            property_value,
                            &format!("{path}.{key}"),
                            reasons,
                        );
                    }
                }
            }
        }
        if let Some(items) = schema.get("items") {
            if let Some(array) = value.as_array() {
                for (index, item) in array.iter().enumerate() {
                    Self::validate(items, item, &format!("{path}[{index}]"), reasons);
                }
            }
        }
    }
}

#[async_trait]
impl SubagentVerifier for OutputSchemaVerifier {
    async fn verify(&self, input: &VerifyInput<'_>) -> SubagentResult<Verdict> {
        let Some(schema) = &input.ctx.spec.output_schema else {
            return Ok(Verdict::approve(vec![
                "no output schema was declared; nothing to validate".into(),
            ]));
        };
        let Some(structured) = &input.result.structured else {
            return Ok(Verdict::refuse(vec![
                "the run declared an output schema but produced no structured result".into(),
            ]));
        };
        let mut reasons = Vec::new();
        Self::validate(schema, structured, "structured", &mut reasons);
        if reasons.is_empty() {
            Ok(Verdict::approve(vec![
                "the structured result satisfies the declared schema".into(),
            ]))
        } else {
            Ok(Verdict::refuse(reasons))
        }
    }

    fn verifier_name(&self) -> &str {
        "output_schema"
    }
}

/// The chain: every verifier in order must approve; the first refusal ends the
/// gate and carries all reasons collected so far.
#[derive(Clone)]
pub struct VerifierChain {
    verifiers: Vec<std::sync::Arc<dyn SubagentVerifier>>,
}

impl VerifierChain {
    /// An empty chain: nothing is verified, every result promotes.
    pub fn empty() -> Self {
        Self {
            verifiers: Vec::new(),
        }
    }

    /// Whether the chain holds any verifier.
    pub fn is_empty(&self) -> bool {
        self.verifiers.is_empty()
    }

    /// Stable verifier IDs in evaluation order, used for diagnostics and
    /// plugin inventory without exposing mutable chain internals.
    pub fn verifier_names(&self) -> Vec<&str> {
        self.verifiers
            .iter()
            .map(|verifier| verifier.verifier_name())
            .collect()
    }

    /// Append a verifier.
    pub fn push(&mut self, verifier: Box<dyn SubagentVerifier>) {
        self.verifiers.push(std::sync::Arc::from(verifier));
    }

    /// Return a chain that runs this chain first, followed by one contributed
    /// verifier. Shared verifier instances remain alive for in-flight runs.
    pub fn with_appended(&self, verifier: Box<dyn SubagentVerifier>) -> Self {
        let mut chain = self.clone();
        chain.verifiers.push(std::sync::Arc::from(verifier));
        chain
    }

    /// Shared-instance form used by lifecycle-managed plugins.
    pub fn with_appended_shared(&self, verifier: std::sync::Arc<dyn SubagentVerifier>) -> Self {
        let mut chain = self.clone();
        chain.verifiers.push(verifier);
        chain
    }
}

#[async_trait]
impl SubagentVerifier for VerifierChain {
    async fn verify(&self, input: &VerifyInput<'_>) -> SubagentResult<Verdict> {
        let mut reasons = Vec::new();
        for verifier in &self.verifiers {
            let verdict = verifier.verify(input).await?;
            reasons.extend(verdict.reasons);
            if !verdict.approved {
                return Ok(Verdict {
                    approved: false,
                    score: 0.0,
                    reasons,
                });
            }
        }
        Ok(Verdict::approve(reasons))
    }

    fn verifier_name(&self) -> &str {
        "chain"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::Budget;
    use crate::events::NullEventSink;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ProgressReporter, ResolvedSpec};
    use phoenix_core::RunId;
    use std::sync::Arc;

    fn context(schema: Option<Value>, guidelines: Vec<String>) -> ChildContext {
        let run_id = RunId::new();
        ChildContext {
            run_id: run_id.clone(),
            request: crate::spawn::SpawnRequest::new("verify me"),
            spec: ResolvedSpec {
                preset_id: None,
                role_id: None,
                soul: String::new(),
                guidelines,
                toolsets: Vec::new(),
                output_schema: schema,
            },
            budget: Budget::default(),
            lineage: Lineage::root(&run_id),
            cancel: CancelFlag::new(),
            progress: ProgressReporter::new(run_id.to_string(), Arc::new(NullEventSink)),
        }
    }

    async fn check(
        verifier: &dyn SubagentVerifier,
        ctx: &ChildContext,
        answer: &str,
        structured: Option<Value>,
    ) -> Verdict {
        let result = ChildResult {
            run_id: ctx.run_id.to_string(),
            answer: answer.into(),
            structured,
            route_report: None,
            worktree: None,
            usage: Default::default(),
            group: None,
            truncated: false,
        };
        verifier
            .verify(&VerifyInput {
                ctx,
                result: &result,
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_evidence_gate_refuses_empty_and_bare_refusals() {
        let verifier = EvidenceVerifier::lenient();
        let ctx = context(None, vec![]);

        let verdict = check(&verifier, &ctx, "", None).await;
        assert!(!verdict.approved);
        assert!(verdict.reasons[0].contains("empty"));

        let verdict = check(&verifier, &ctx, "I cannot help with that.", None).await;
        assert!(!verdict.approved);
        assert!(verdict.reasons.iter().any(|r| r.contains("bare refusal")));

        let verdict = check(
            &verifier,
            &ctx,
            "The leak is in parser.rs line 40, proven by the failing test.",
            None,
        )
        .await;
        assert!(verdict.approved, "{:?}", verdict.reasons);
    }

    #[tokio::test]
    async fn strict_citation_rules_apply_only_when_the_preset_requires_them() {
        let strict = EvidenceVerifier::strict();
        let citing_ctx = context(
            None,
            vec![
                "Every claim is followed by the source that supports it, in the form [S1], [S2]."
                    .into(),
            ],
        );
        let plain_ctx = context(None, vec![]);

        let verdict = check(
            &strict,
            &citing_ctx,
            "The answer, with no citations at all.",
            None,
        )
        .await;
        assert!(!verdict.approved);

        let verdict = check(
            &strict,
            &plain_ctx,
            "The answer, with no citations at all.",
            None,
        )
        .await;
        assert!(verdict.approved, "no citation guideline, no citation check");

        let verdict = check(
            &strict,
            &citing_ctx,
            "The claim [S1] holds; the rest is unverified.",
            None,
        )
        .await;
        assert!(verdict.approved, "explicit unverified marking passes");
    }

    #[tokio::test]
    async fn the_schema_gate_checks_type_required_enum_and_nesting() {
        let schema = serde_json::json!({
            "type": "object",
            "required": ["answer", "confidence"],
            "properties": {
                "answer": {"type": "string"},
                "confidence": {"type": "number", "enum": [0, 1]},
            }
        });
        let verifier = OutputSchemaVerifier;
        let ctx = context(Some(schema), vec![]);

        let good = serde_json::json!({"answer": "leak in parser.rs", "confidence": 1});
        assert!(
            check(&verifier, &ctx, "see structured", Some(good))
                .await
                .approved
        );

        let missing = serde_json::json!({"answer": "x"});
        let verdict = check(&verifier, &ctx, "see structured", Some(missing)).await;
        assert!(!verdict.approved);
        assert!(verdict.reasons.iter().any(|r| r.contains("'confidence'")));

        let wrong_type = serde_json::json!({"answer": 4, "confidence": 1});
        let verdict = check(&verifier, &ctx, "see structured", Some(wrong_type)).await;
        assert!(verdict
            .reasons
            .iter()
            .any(|r| r.contains("must be of type string")));

        let bad_enum = serde_json::json!({"answer": "x", "confidence": 5});
        let verdict = check(&verifier, &ctx, "see structured", Some(bad_enum)).await;
        assert!(verdict.reasons.iter().any(|r| r.contains("enumerated")));

        let verdict = check(&verifier, &ctx, "see structured", None).await;
        assert!(!verdict.approved);
        assert!(verdict.reasons[0].contains("no structured result"));

        let no_schema_ctx = context(None, vec![]);
        assert!(
            check(&verifier, &no_schema_ctx, "anything", None)
                .await
                .approved
        );
    }

    #[tokio::test]
    async fn the_chain_requires_every_verifier_and_collects_reasons() {
        let mut chain = VerifierChain::empty();
        assert!(chain.is_empty());
        chain.push(Box::new(EvidenceVerifier::lenient()));
        chain.push(Box::new(OutputSchemaVerifier));
        assert!(!chain.is_empty());

        let schema = serde_json::json!({"type": "object", "required": ["a"]});
        let ctx = context(Some(schema), vec![]);
        let verdict = check(&chain, &ctx, "", None).await;
        assert!(!verdict.approved);
        assert!(
            verdict.reasons.iter().any(|r| r.contains("empty")),
            "the first refusal's reasons are carried"
        );
    }
}
