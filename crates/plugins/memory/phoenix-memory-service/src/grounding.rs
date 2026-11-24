use serde::{Deserialize, Serialize};

use crate::consolidation::relevance;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Grounding {
    Supported {
        evidence: Vec<EvidenceRef>,
    },
    Contradicted {
        evidence: Vec<EvidenceRef>,
    },
    Ungrounded {
        considered: usize,
    },
}

impl Grounding {
    pub fn is_supported(&self) -> bool {
        matches!(self, Grounding::Supported { .. })
    }

    pub fn is_contradicted(&self) -> bool {
        matches!(self, Grounding::Contradicted { .. })
    }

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
    pub coverage: f64,
}

const SUPPORT_THRESHOLD: f64 = 0.5;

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

    pub fn with_support_threshold(mut self, threshold: f64) -> Self {
        self.support_threshold = threshold.clamp(0.0, 1.0);
        self
    }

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
            let opposite = match (claim_polarity, evidence_polarity) {
                (Some(claim_side), Some(evidence_side)) => claim_side != evidence_side,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundReport {
    pub total: usize,
    pub grounded: usize,
    pub ungrounded: usize,
    pub contradicted: usize,
    pub grounded_claims: Vec<String>,
    pub ungrounded_claims: Vec<String>,
    pub contradicted_claims: Vec<String>,
}

impl GroundReport {
    pub fn coverage(&self) -> f64 {
        if self.total == 0 {
            return 1.0;
        }
        self.grounded as f64 / self.total as f64
    }

    pub fn summary(&self) -> String {
        format!(
            "{} of {} claim(s) are backed by evidence; {} ungrounded, {} contradicted.",
            self.grounded, self.total, self.ungrounded, self.contradicted
        )
    }
}
