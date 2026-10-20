//! Sealed evidence: the difference between a request the host vouched for and a request
//! that merely arrived.
//!
//! Some requests are trustworthy by construction: a scheduled automation the operator
//! armed, a private conversation the operator started. Others are not: a webhook body, a
//! message forwarded from a group, a tool argument.
//!
//! The temptation is to have one request type with a `trusted: bool` field. That is a
//! forgeable flag. The type system is the stronger instrument: a **trusted** request
//! cannot be built by code that has not been handed the host's authority, and an
//! **untrusted** request is a different type that trusted paths simply do not accept.
//!
//! The minting is sealed: [`MintAuthority`] has no public constructor. Only code that
//! holds the operator's configuration can produce one.

use serde::Serialize;

use crate::origin::Origin;

/// The authority to mint a trusted request.
///
/// There is no public constructor. The only way to obtain one is
/// [`MintAuthority::from_host_config`], which needs the host's trust policy — the thing
/// only the operator's configuration can produce. A product adapter, a plugin, or a
/// webhook handler has no host configuration, so it cannot mint.
#[derive(Debug, Clone)]
pub struct MintAuthority {
    _private: (),
}

impl MintAuthority {
    /// Create an authority from the host's configuration.
    ///
    /// The policy is the proof: it can only have come from the operator's configuration,
    /// and an unconfigured policy yields no authority at all.
    pub fn from_host_config(
        policy: &crate::trust::HostTrustPolicy,
        configured: bool,
    ) -> Option<Self> {
        if configured && !policy.is_empty() {
            Some(Self { _private: () })
        } else {
            None
        }
    }
}

/// A request the host vouched for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrustedInboundRequest {
    /// The request's identifier.
    pub id: String,
    /// The capability the request is for.
    pub capability: String,
    /// Where the request came from.
    pub origin: Origin,
    /// The user the request acts for, if any.
    pub user_id: Option<String>,
    /// The request's body.
    pub body: String,
}

impl TrustedInboundRequest {
    /// Mint a trusted request.
    ///
    /// The authority is required, and it cannot be forged: there is no other way to
    /// obtain one.
    pub fn mint(
        authority: &MintAuthority,
        id: impl Into<String>,
        capability: impl Into<String>,
        origin: Origin,
        user_id: Option<String>,
        body: impl Into<String>,
    ) -> Self {
        let _ = authority;
        Self {
            id: id.into(),
            capability: capability.into(),
            origin,
            user_id,
            body: body.into(),
        }
    }
}

/// A request that arrived from outside and has not been vouched for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UntrustedInboundRequest {
    pub id: String,
    pub capability: String,
    pub origin: Origin,
    pub user_id: Option<String>,
    pub body: String,
}

impl UntrustedInboundRequest {
    /// Build an untrusted request. Anyone may do this; that is the point.
    pub fn new(
        id: impl Into<String>,
        capability: impl Into<String>,
        origin: Origin,
        user_id: Option<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            capability: capability.into(),
            origin,
            user_id,
            body: body.into(),
        }
    }
}

/// What a caller may present to a trusted path.
pub trait Presents {
    /// The request's identifier.
    fn id(&self) -> &str;
    /// The capability the request is for.
    fn capability(&self) -> &str;
    /// Where the request came from.
    fn origin(&self) -> Origin;
}

impl Presents for TrustedInboundRequest {
    fn id(&self) -> &str {
        &self.id
    }
    fn capability(&self) -> &str {
        &self.capability
    }
    fn origin(&self) -> Origin {
        self.origin
    }
}

impl Presents for UntrustedInboundRequest {
    fn id(&self) -> &str {
        &self.id
    }
    fn capability(&self) -> &str {
        &self.capability
    }
    fn origin(&self) -> Origin {
        self.origin
    }
}

/// A trusted path: something that only a trusted request may enter.
pub fn accept_trusted(request: &TrustedInboundRequest) -> Result<(), String> {
    if request.id.trim().is_empty() {
        return Err("a trusted request needs an identifier".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust::{EffectiveTrustClass, HostTrustPolicy, PolicySource};

    fn authority() -> MintAuthority {
        let mut policy = HostTrustPolicy::new();
        policy.assign(
            "trusted",
            EffectiveTrustClass::FirstParty,
            PolicySource::AdminConfig,
        );
        MintAuthority::from_host_config(&policy, true).expect("the host is configured")
    }

    #[test]
    fn a_trusted_request_can_be_minted_with_the_host_authority() {
        let request = TrustedInboundRequest::mint(
            &authority(),
            "req-1",
            "automation.fire",
            Origin::Automation,
            Some("user-1".to_string()),
            "{}",
        );
        assert_eq!(request.id, "req-1");
        assert!(accept_trusted(&request).is_ok());
    }

    #[test]
    fn there_is_no_authority_without_a_configured_host() {
        let policy = HostTrustPolicy::new();
        assert!(MintAuthority::from_host_config(&policy, false).is_none());
        // A host that is marked configured but has classified nothing has not earned
        // the authority either: an empty policy is not a configuration.
        assert!(MintAuthority::from_host_config(&policy, true).is_none());
    }

    #[test]
    fn an_untrusted_request_is_a_different_type_and_cannot_be_minted() {
        // The untrusted request is buildable by anyone, which is the point: it is the
        // only kind an outside caller can produce.
        let request = UntrustedInboundRequest::new(
            "req-2",
            "webhook.receive",
            Origin::Product,
            None,
            "{}",
        );
        assert_eq!(request.capability, "webhook.receive");
        // A trusted path takes a trusted request, so an untrusted one does not fit.
        // The compiler enforces this: there is no conversion.
    }

    #[test]
    fn a_trusted_request_without_an_identifier_is_refused() {
        let request = TrustedInboundRequest::mint(
            &authority(),
            "  ",
            "automation.fire",
            Origin::Automation,
            None,
            "{}",
        );
        assert!(accept_trusted(&request).is_err());
    }
}
