//! Continuity Access Scope and Data Loss Prevention (DLP) Policies.
//!
//! Enforces sensitivity boundaries so private discussions are not leaked
//! into public destination tickets or PRs without explicit authorization.

use crate::continuity::context_graph::{ContextEntity, ContextFact, ContextSensitivity};
use serde::{Deserialize, Serialize};

/// Target destination security level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DestinationPrivacyLevel {
    /// Public visibility (e.g. open source GitHub repo, public forum)
    Public,
    /// Organization internal (e.g. private repo, internal team channel)
    Internal,
    /// Restricted confidential team space
    Confidential,
}

/// Verdict of a context propagation check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyVerdict {
    Allowed,
    Redacted { sanitized_text: String },
    Blocked { reason: String },
    RequiresUserApproval { risk_summary: String },
}

/// Evaluates whether context can safely propagate to a destination.
pub struct CrossPlatformPolicy;

impl CrossPlatformPolicy {
    /// Checks if a fact can be included in an outbound action to the given destination.
    pub fn evaluate_fact(
        fact: &ContextFact,
        destination_level: DestinationPrivacyLevel,
    ) -> PolicyVerdict {
        match (fact.sensitivity, destination_level) {
            // Public destinations cannot receive anything higher than public
            (ContextSensitivity::RestrictedPrivate, DestinationPrivacyLevel::Public) => {
                PolicyVerdict::Blocked {
                    reason: format!(
                        "Restricted private fact [{}] cannot be exported to public destination",
                        fact.predicate
                    ),
                }
            }
            (ContextSensitivity::Confidential, DestinationPrivacyLevel::Public) => {
                PolicyVerdict::RequiresUserApproval {
                    risk_summary: format!(
                        "Confidential fact [{}] requires explicit human approval before posting publicly",
                        fact.predicate
                    ),
                }
            }
            (ContextSensitivity::Internal, DestinationPrivacyLevel::Public) => {
                PolicyVerdict::RequiresUserApproval {
                    risk_summary: format!(
                        "Internal fact [{}] flagged for approval before public inclusion",
                        fact.predicate
                    ),
                }
            }
            // Internal destinations cannot receive restricted private without approval
            (ContextSensitivity::RestrictedPrivate, DestinationPrivacyLevel::Internal) => {
                PolicyVerdict::RequiresUserApproval {
                    risk_summary: "Restricted private data requires confirmation before internal dissemination".into(),
                }
            }
            // Everything else within same or looser sensitivity is allowed
            _ => PolicyVerdict::Allowed,
        }
    }

    /// Evaluates whole context entity propagation.
    pub fn evaluate_entity(
        entity: &ContextEntity,
        destination_level: DestinationPrivacyLevel,
    ) -> PolicyVerdict {
        if entity.sensitivity == ContextSensitivity::RestrictedPrivate
            && destination_level == DestinationPrivacyLevel::Public
        {
            PolicyVerdict::Blocked {
                reason: format!("Entity '{}' is restricted private", entity.canonical_name),
            }
        } else {
            PolicyVerdict::Allowed
        }
    }
}
