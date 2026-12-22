use serde::Serialize;

use crate::trust::origin::Origin;

#[derive(Debug, Clone)]
pub struct MintAuthority {
    _private: (),
}

impl MintAuthority {
    #[must_use]
    pub fn from_host_config(
        policy: &crate::trust::trust::HostTrustPolicy,
        configured: bool,
    ) -> Option<Self> {
        if configured && !policy.is_empty() {
            Some(Self { _private: () })
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrustedInboundRequest {
    pub id: String,
    pub capability: String,
    pub origin: Origin,
    pub user_id: Option<String>,
    pub body: String,
}

impl TrustedInboundRequest {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UntrustedInboundRequest {
    pub id: String,
    pub capability: String,
    pub origin: Origin,
    pub user_id: Option<String>,
    pub body: String,
}

impl UntrustedInboundRequest {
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

pub trait Presents {
    fn id(&self) -> &str;
    fn capability(&self) -> &str;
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

/// Accept a trusted inbound request after checking it is well formed.
///
/// # Errors
///
/// Returns a message when the request has no identifier.
pub fn accept_trusted(request: &TrustedInboundRequest) -> Result<(), String> {
    if request.id.trim().is_empty() {
        return Err("a trusted request needs an identifier".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust::trust::{EffectiveTrustClass, HostTrustPolicy, PolicySource};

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
        assert!(MintAuthority::from_host_config(&policy, true).is_none());
    }

    #[test]
    fn an_untrusted_request_is_a_different_type_and_cannot_be_minted() {
        let request =
            UntrustedInboundRequest::new("req-2", "webhook.receive", Origin::Product, None, "{}");
        assert_eq!(request.capability, "webhook.receive");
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
