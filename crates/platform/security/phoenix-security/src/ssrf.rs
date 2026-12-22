use std::net::{IpAddr, Ipv4Addr};

use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EgressError {
    #[error("scheme `{0}` is not allowed; only http and https are permitted")]
    Scheme(String),
    #[error("URL must not embed credentials")]
    UserInfo,
    #[error("host `{0}` is explicitly denied")]
    DeniedHost(String),
    #[error("host `{0}` is not in the allow-list")]
    HostNotAllowed(String),
    #[error("host `{0}` resolves to a blocked address {1}")]
    BlockedAddress(String, String),
    #[error("URL has no host")]
    NoHost,
}

/// Hostname suffixes that stay unreachable unless private networks are
/// allowed. Matched against the already-lowercased host.
const LOCAL_HOST_SUFFIXES: [&str; 3] = [".localhost", ".local", ".internal"];

#[derive(Debug, Clone)]
pub struct EgressPolicy {
    pub allow_private_networks: bool,
    pub allowed_hosts: Option<Vec<String>>,
    pub denied_hosts: Vec<String>,
    pub allow_http: bool,
}

impl Default for EgressPolicy {
    fn default() -> Self {
        Self {
            allow_private_networks: false,
            allowed_hosts: None,
            denied_hosts: Vec::new(),
            allow_http: true,
        }
    }
}

impl EgressPolicy {
    #[must_use]
    pub fn local() -> Self {
        Self {
            allow_private_networks: true,
            ..Default::default()
        }
    }

    /// Check a parsed URL against the scheme, credential, deny/allow and
    /// private-network policy.
    ///
    /// # Errors
    ///
    /// Returns [`EgressError`] when the scheme is not allowed, the URL embeds
    /// credentials, the host is denied or not allowed, or it resolves to a
    /// blocked address.
    pub fn check_url(&self, url: &Url) -> Result<(), EgressError> {
        match url.scheme() {
            "https" => {}
            "http" if self.allow_http => {}
            other => return Err(EgressError::Scheme(other.to_string())),
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(EgressError::UserInfo);
        }
        let host = url.host_str().ok_or(EgressError::NoHost)?;
        self.check_host(host)
    }

    /// Check a host name against the deny/allow lists and private-network
    /// policy.
    ///
    /// # Errors
    ///
    /// Returns [`EgressError`] when the host is denied, not in the allow-list,
    /// or is a blocked local name or address.
    pub fn check_host(&self, host: &str) -> Result<(), EgressError> {
        self.check_denied(host)?;
        let host_lower = host.to_ascii_lowercase();
        if let Some(allow) = &self.allowed_hosts {
            if !allow.iter().any(|a| host_matches(&host_lower, a)) {
                return Err(EgressError::HostNotAllowed(host.to_string()));
            }
        }
        if !self.allow_private_networks {
            let bare = host_lower.trim_start_matches('[').trim_end_matches(']');
            if bare == "localhost"
                || LOCAL_HOST_SUFFIXES
                    .iter()
                    .any(|suffix| bare.ends_with(suffix))
            {
                return Err(EgressError::BlockedAddress(
                    host.to_string(),
                    "local hostname".to_string(),
                ));
            }
            if let Ok(ip) = bare.parse::<IpAddr>() {
                if is_blocked_ip(&ip) {
                    return Err(EgressError::BlockedAddress(
                        host.to_string(),
                        ip.to_string(),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Check the addresses `host` resolved to.
    ///
    /// # Errors
    ///
    /// Returns [`EgressError::BlockedAddress`] when any address is blocked and
    /// private networks are not allowed.
    pub fn check_resolved(&self, host: &str, addrs: &[IpAddr]) -> Result<(), EgressError> {
        if self.allow_private_networks {
            return Ok(());
        }
        for addr in addrs {
            if is_blocked_ip(addr) {
                return Err(EgressError::BlockedAddress(
                    host.to_string(),
                    addr.to_string(),
                ));
            }
        }
        Ok(())
    }

    /// Refuses `host` when it matches the deny list, ignoring every allow.
    ///
    /// The deny list is the operator's hard stop, so it is checked before the
    /// allow list and before any private-network allowance.
    ///
    /// # Errors
    ///
    /// Returns [`EgressError::DeniedHost`] when `host` matches a denied entry.
    pub fn check_denied(&self, host: &str) -> Result<(), EgressError> {
        let host_lower = host.to_ascii_lowercase();
        if self
            .denied_hosts
            .iter()
            .any(|denied| host_matches(&host_lower, denied))
        {
            return Err(EgressError::DeniedHost(host.to_string()));
        }
        Ok(())
    }
}

fn host_matches(host: &str, pattern: &str) -> bool {
    let pattern = pattern.to_ascii_lowercase();
    if let Some(suffix) = pattern.strip_prefix("*.") {
        host == suffix || host.ends_with(&format!(".{suffix}"))
    } else {
        host == pattern
    }
}

#[must_use]
pub fn is_blocked_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(*v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_v4(mapped);
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

fn is_blocked_v4(ip: Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        || ip.octets() == [169, 254, 169, 254]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_loopback_and_private() {
        assert!(is_blocked_ip(&"127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip(&"10.1.2.3".parse().unwrap()));
        assert!(is_blocked_ip(&"192.168.0.1".parse().unwrap()));
        assert!(is_blocked_ip(&"172.16.5.4".parse().unwrap()));
        assert!(is_blocked_ip(&"169.254.169.254".parse().unwrap()));
        assert!(is_blocked_ip(&"::1".parse().unwrap()));
        assert!(is_blocked_ip(&"fd00::1".parse().unwrap()));
        assert!(is_blocked_ip(&"::ffff:127.0.0.1".parse().unwrap()));
    }

    #[test]
    fn allows_public_addresses() {
        assert!(!is_blocked_ip(&"8.8.8.8".parse().unwrap()));
        assert!(!is_blocked_ip(&"1.1.1.1".parse().unwrap()));
        assert!(!is_blocked_ip(&"2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn rejects_localhost_url_by_default() {
        let policy = EgressPolicy::default();
        let url = Url::parse("http://localhost:8080/x").unwrap();
        assert!(matches!(
            policy.check_url(&url),
            Err(EgressError::BlockedAddress(..))
        ));
    }

    #[test]
    fn local_policy_allows_localhost() {
        let policy = EgressPolicy::local();
        let url = Url::parse("http://127.0.0.1:11434/api/chat").unwrap();
        assert!(policy.check_url(&url).is_ok());
    }

    #[test]
    fn rejects_non_http_schemes() {
        let policy = EgressPolicy::default();
        let url = Url::parse("file:///etc/passwd").unwrap();
        assert!(matches!(
            policy.check_url(&url),
            Err(EgressError::Scheme(_))
        ));
    }

    #[test]
    fn rejects_embedded_credentials() {
        let policy = EgressPolicy::default();
        let url = Url::parse("https://user:pass@example.com/").unwrap();
        assert_eq!(policy.check_url(&url).unwrap_err(), EgressError::UserInfo);
    }

    #[test]
    fn allow_list_is_enforced() {
        let policy = EgressPolicy {
            allowed_hosts: Some(vec!["*.example.com".into()]),
            ..Default::default()
        };
        assert!(policy.check_host("api.example.com").is_ok());
        assert!(policy.check_host("example.com").is_ok());
        assert!(matches!(
            policy.check_host("evil.test"),
            Err(EgressError::HostNotAllowed(_))
        ));
    }

    #[test]
    fn deny_list_wins_over_the_allow_list() {
        let policy = EgressPolicy {
            allowed_hosts: Some(vec!["*.example.com".into()]),
            denied_hosts: vec!["secret.example.com".into()],
            ..Default::default()
        };
        assert!(policy.check_host("api.example.com").is_ok());
        assert!(matches!(
            policy.check_host("secret.example.com"),
            Err(EgressError::DeniedHost(_))
        ));
    }

    #[test]
    fn private_addresses_are_refused_unless_explicitly_allowed() {
        let refused = EgressPolicy::default();
        assert!(matches!(
            refused.check_host("10.0.0.4"),
            Err(EgressError::BlockedAddress(..))
        ));
        let allowed = EgressPolicy {
            allow_private_networks: true,
            ..Default::default()
        };
        assert!(allowed.check_host("10.0.0.4").is_ok());
    }

    #[test]
    fn the_deny_check_is_available_without_the_allow_list() {
        let policy = EgressPolicy {
            denied_hosts: vec!["blocked.example".into()],
            ..Default::default()
        };
        assert!(matches!(
            policy.check_denied("blocked.example"),
            Err(EgressError::DeniedHost(_))
        ));
        assert!(policy.check_denied("other.example").is_ok());
    }

    #[test]
    fn resolved_address_check_catches_rebinding() {
        let policy = EgressPolicy::default();
        let addrs = vec!["127.0.0.1".parse::<IpAddr>().unwrap()];
        assert!(policy.check_resolved("rebind.example", &addrs).is_err());
    }
}
