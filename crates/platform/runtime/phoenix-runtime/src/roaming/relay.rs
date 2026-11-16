use iroh::{RelayConfig, RelayMap, RelayMode, RelayUrl};

use crate::roaming::error::RoamingError;

#[derive(Debug, Clone, Default)]
pub enum RelaySettings {
    #[default]
    N0Default,
    Custom(Vec<RelayEntry>),
    Disabled,
}

#[derive(Debug, Clone)]
pub struct RelayEntry {
    pub url: String,
    pub auth_token: Option<String>,
    pub qad_port: Option<u16>,
}

impl RelayEntry {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            auth_token: None,
            qad_port: None,
        }
    }

    pub fn with_auth(url: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            auth_token: Some(token.into()),
            qad_port: None,
        }
    }
}

impl RelaySettings {
    pub fn advertised_urls(&self) -> Vec<String> {
        match self {
            RelaySettings::Custom(entries) => entries.iter().map(|e| e.url.clone()).collect(),
            RelaySettings::N0Default | RelaySettings::Disabled => Vec::new(),
        }
    }

    pub fn to_relay_mode(&self) -> Result<RelayMode, RoamingError> {
        match self {
            RelaySettings::N0Default => Ok(RelayMode::Default),
            RelaySettings::Disabled => Ok(RelayMode::Disabled),
            RelaySettings::Custom(entries) => {
                let mut configs = Vec::with_capacity(entries.len());
                for entry in entries {
                    let url: RelayUrl = entry.url.parse().map_err(|_| {
                        RoamingError::Transport(format!("bad relay url {}", entry.url))
                    })?;
                    let quic = Some(match entry.qad_port {
                        Some(port) => iroh_relay::RelayQuicConfig::new(port),
                        None => iroh_relay::RelayQuicConfig::default(),
                    });
                    let cfg = RelayConfig::new(url, quic);
                    let cfg = match &entry.auth_token {
                        Some(token) => {
                            if !entry.url.trim_start().starts_with("https://") {
                                return Err(RoamingError::Transport(format!(
                                    "relay {} has an auth token but is not https; \
                                     refusing to send the token in cleartext",
                                    entry.url
                                )));
                            }
                            cfg.with_auth_token(token.clone())
                        }
                        None => cfg,
                    };
                    configs.push(cfg);
                }
                Ok(RelayMode::Custom(RelayMap::from_iter(configs)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_advertises_no_urls() {
        assert!(RelaySettings::default().advertised_urls().is_empty());
    }

    #[test]
    fn custom_strips_auth_from_advertised() {
        let settings = RelaySettings::Custom(vec![RelayEntry::with_auth(
            "https://relay.example./",
            "secret",
        )]);
        assert_eq!(settings.advertised_urls(), vec!["https://relay.example./"]);
    }

    #[test]
    fn custom_builds_relay_mode() {
        let settings = RelaySettings::Custom(vec![RelayEntry::new("https://relay.example./")]);
        assert!(matches!(
            settings.to_relay_mode().unwrap(),
            RelayMode::Custom(_)
        ));
    }
}
