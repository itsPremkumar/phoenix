use crate::continuity::context_graph::{ContextEntity, ContextFact, ContextSensitivity};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DestinationPrivacyLevel {
    Public,
    Internal,
    Confidential,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyVerdict {
    Allowed,
    Redacted { sanitized_text: String },
    Blocked { reason: String },
    RequiresUserApproval { risk_summary: String },
}

pub struct CrossPlatformPolicy;

impl CrossPlatformPolicy {
    pub fn evaluate_fact(
        fact: &ContextFact,
        destination_level: DestinationPrivacyLevel,
    ) -> PolicyVerdict {
        match (fact.sensitivity, destination_level) {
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
            (ContextSensitivity::RestrictedPrivate, DestinationPrivacyLevel::Internal) => {
                PolicyVerdict::RequiresUserApproval {
                    risk_summary: "Restricted private data requires confirmation before internal dissemination".into(),
                }
            }
            _ => PolicyVerdict::Allowed,
        }
    }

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
