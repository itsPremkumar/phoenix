//! Claim grounding: is this statement backed by evidence?
//!
//! An agent that says "the tests pass" should be able to point at something that
//! shows it. Grounding checks the claim against the evidence the run actually
//! produced — the tool outputs, the records it wrote, the files it read — and
//! reports one of three answers:
//!
//! * **supported** — the evidence says the same thing;
//! * **contradicted** — the evidence says something else;
//! * **ungrounded** — the evidence says nothing about it.
//!
//! This is the feature that makes an agent's report *auditable*. A report whose
//! claims are all grounded can be trusted more than one that is not, and a report
//! whose claims are contradicted is worse than no report at all.
//!
//! The check is lexical, and it is honest about being so: it compares the claim
//! with each piece of evidence and says which ones bear on it. It does not decide
//! whether a claim is *true* in the world, only whether the run produced something
//! that speaks to it.

use serde::{Deserialize, Serialize};

use crate::consolidation::relevance;

/// One piece of evidence a claim can be grounded in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    /// Where the evidence came from: `tool_output`, `memory`, `file`, `test`.
    pub kind: String,
    /// The identifier of the evidence.
    #[serde(default)]
    pub id: Option<String>,
    /// The text of the evidence.
    pub content: String,
}

impl Evidence {
    pub fn new(kind: impl Into<String>, content: impl Into<String>) -> Self {
        Evidence {
            kind: kind.into(),
            id: None,
            content: content.into(),
        }
    }

    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }
}

/// The verdict on a claim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Grounding {
    /// The evidence says the same thing as the claim.
    Supported {
        /// The evidence that supports it.
        evidence: Vec<EvidenceRef>,
    },
    /// The evidence says something else.
    Contradicted {
        /// The evidence that contradicts it.
        evidence: Vec<EvidenceRef>,
    },
    /// The evidence says nothing about it.
    Ungrounded {
        /// How many pieces of evidence were considered.
        considered: usize,
    },
}

impl Grounding {
    /// Whether the claim is backed by evidence.
    pub fn is_supported(&self) -> bool {
        matches!(self, Grounding::Supported { .. })
    }

    /// Whether the evidence contradicts the claim.
    pub fn is_contradicted(&self) -> bool {
        matches!(self, Grounding::Contradicted { .. })
    }

    /// A one-line summary for the model.
    pub fn summary(&self) -> String {
        match self {
            Grounding::Supported { evidence } => {
                let kinds: Vec<&str> = evidence.iter().map(|item| item.kind.as_str()).collect();
                format!(
                    "supported by {} piece(s) of evidence ({})",
                    evidence.len(),
                    kinds.join(", ")
                )
            }
            Grounding::Contradicted { evidence } => {
                let kinds: Vec<&str> = evidence.iter().map(|item| item.kind.as_str()).collect();
                format!(
                    "CONTRADICTED by {} piece(s) of evidence ({})",
                    evidence.len(),
                    kinds.join(", ")
                )
            }
            Grounding::Ungrounded { considered } => format!(
                "ungrounded: none of the {considered} piece(s) of evidence speak to this claim"
            ),
        }
    }
}

/// A reference to one piece of evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
    /// How much of the claim the evidence covers, in `[0, 1]`.
    pub coverage: f64,
}

/// How much of the claim an evidence piece must cover to count as support.
const SUPPORT_THRESHOLD: f64 = 0.5;

/// Grounds a claim in the evidence a run produced.
#[derive(Debug, Clone, Default)]
pub struct ClaimGrounder {
    support_threshold: f64,
}

impl ClaimGrounder {
    pub fn new() -> Self {
        ClaimGrounder {
            support_threshold: SUPPORT_THRESHOLD,
        }
    }

    /// Set how much of the claim an evidence piece must cover to count as support.
    pub fn with_support_threshold(mut self, threshold: f64) -> Self {
        self.support_threshold = threshold.clamp(0.0, 1.0);
        self
    }

    /// Is the claim backed by the evidence?
    pub fn ground(&self, claim: &str, evidence: &[Evidence]) -> Grounding {
        let claim = claim.trim();
        if claim.is_empty() {
            return Grounding::Ungrounded { considered: 0 };
        }
        let claim_words = crate::consolidation::word_set(claim);
        let claim_polarity = crate::consolidation::polarity(&claim_words);
        let mut supporting: Vec<EvidenceRef> = Vec::new();
        let mut contradicting: Vec<EvidenceRef> = Vec::new();
        for item in evidence {
            let coverage = relevance(claim, &item.content);
            let evidence_words = crate::consolidation::word_set(&item.content);
            let evidence_polarity = crate::consolidation::polarity(&evidence_words);
            // A contradiction is the evidence saying the opposite of the claim: the
            // claim is about something passing and the evidence says it failed. The
            // polarity is only compared when both sides have one, so an evidence that
            // mentions both outcomes ("42 passed, 0 failed") contradicts nothing — and
            // a report that names a failure with a non-zero count does contradict.
            let opposite = match (claim_polarity, evidence_polarity) {
                (Some(claim_side), Some(evidence_side)) => claim_side != evidence_side,
                // The claim asserts success and the evidence names a failure.
                (Some(true), None) => crate::consolidation::reports_failure(&item.content),
                _ => false,
            };
            if opposite && coverage >= 0.2 {
                contradicting.push(EvidenceRef {
                    kind: item.kind.clone(),
                    id: item.id.clone(),
                    coverage,
                });
                continue;
            }
            if coverage >= self.support_threshold {
                supporting.push(EvidenceRef {
                    kind: item.kind.clone(),
                    id: item.id.clone(),
                    coverage,
                });
            }
        }
        // A contradiction wins: an agent that claims success while the evidence says
        // otherwise is worse than one that claims nothing.
        if !contradicting.is_empty() {
            return Grounding::Contradicted {
                evidence: contradicting,
            };
        }
        if !supporting.is_empty() {
            return Grounding::Supported {
                evidence: supporting,
            };
        }
        Grounding::Ungrounded {
            considered: evidence.len(),
        }
    }

    /// Grounds every claim of a report and says which ones are not grounded.
    pub fn ground_report(&self, claims: &[String], evidence: &[Evidence]) -> GroundReport {
        let mut grounded = Vec::new();
        let mut ungrounded = Vec::new();
        let mut contradicted = Vec::new();
        for claim in claims {
            match self.ground(claim, evidence) {
                Grounding::Supported { .. } => grounded.push(claim.clone()),
                Grounding::Contradicted { .. } => contradicted.push(claim.clone()),
                Grounding::Ungrounded { .. } => ungrounded.push(claim.clone()),
            }
        }
        GroundReport {
            total: claims.len(),
            grounded: grounded.len(),
            ungrounded: ungrounded.len(),
            contradicted: contradicted.len(),
            grounded_claims: grounded,
            ungrounded_claims: ungrounded,
            contradicted_claims: contradicted,
        }
    }
}

impl crate::MemoryServiceBinding for ClaimGrounder {
    fn bind_memory(&self, _service: crate::MemoryService) -> Self {
        self.clone()
    }
}

/// The grounding of a whole report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundReport {
    /// How many claims the report made.
    pub total: usize,
    /// How many are backed by evidence.
    pub grounded: usize,
    /// How many the evidence says nothing about.
    pub ungrounded: usize,
    /// How many the evidence contradicts.
    pub contradicted: usize,
    /// The grounded claims.
    pub grounded_claims: Vec<String>,
    /// The ungrounded claims.
    pub ungrounded_claims: Vec<String>,
    /// The contradicted claims.
    pub contradicted_claims: Vec<String>,
}

impl GroundReport {
    /// The share of the report's claims that are backed by evidence.
    pub fn coverage(&self) -> f64 {
        if self.total == 0 {
            return 1.0;
        }
        self.grounded as f64 / self.total as f64
    }

    /// A one-line summary for the model.
    pub fn summary(&self) -> String {
        format!(
            "{} of {} claim(s) are backed by evidence; {} ungrounded, {} contradicted.",
            self.grounded, self.total, self.ungrounded, self.contradicted
        )
    }
}
