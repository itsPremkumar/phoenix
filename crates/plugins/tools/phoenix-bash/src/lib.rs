#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};

/// Shell execution settings. The mountable shell tool is registered by
/// `phoenix-tools`; this crate used to ship a `BashPlugin` whose `activate()`
/// only logged and was never constructed by a host (PA-05).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BashConfig {
    pub allow_shell: bool,
    pub allowlist: Vec<String>,
    pub timeout_seconds: u64,
}

impl Default for BashConfig {
    fn default() -> Self {
        Self {
            allow_shell: true,
            allowlist: vec!["*".into()],
            timeout_seconds: 60,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_config_is_self_consistent() {
        let config = BashConfig::default();
        assert!(config.allow_shell);
        assert_ne!(config.allowlist.len(), 0);
        assert!(config.timeout_seconds > 0);
    }
}
