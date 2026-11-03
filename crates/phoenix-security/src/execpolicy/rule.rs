//! Rule shapes: prefix patterns, network rules and rule matches.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::execpolicy::decision::Decision;
use crate::execpolicy::error::{Error, Result};

/// Matches a single command token, either a fixed string or one of several allowed
/// alternatives.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PatternToken {
    Single(String),
    Alts(Vec<String>),
}

impl PatternToken {
    fn matches(&self, token: &str) -> bool {
        match self {
            Self::Single(expected) => expected == token,
            Self::Alts(alternatives) => alternatives.iter().any(|alt| alt == token),
        }
    }

    /// The literal alternatives this token accepts.
    pub fn alternatives(&self) -> &[String] {
        match self {
            Self::Single(expected) => std::slice::from_ref(expected),
            Self::Alts(alternatives) => alternatives,
        }
    }
}

/// Prefix matcher for commands with support for alternative match tokens.
///
/// The first token is fixed because policies are keyed by it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrefixPattern {
    pub first: Arc<str>,
    pub rest: Arc<[PatternToken]>,
}

impl PrefixPattern {
    /// The matched prefix when `cmd` starts with this pattern, `None` otherwise.
    pub fn matches_prefix(&self, cmd: &[String]) -> Option<Vec<String>> {
        let pattern_length = self.rest.len() + 1;
        if cmd.len() < pattern_length || cmd[0] != self.first.as_ref() {
            return None;
        }
        for (pattern_token, cmd_token) in self.rest.iter().zip(&cmd[1..pattern_length]) {
            if !pattern_token.matches(cmd_token) {
                return None;
            }
        }
        Some(cmd[..pattern_length].to_vec())
    }
}

/// One prefix rule: a command prefix plus its decision and optional rationale.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrefixRule {
    pub pattern: PrefixPattern,
    pub decision: Decision,
    pub justification: Option<String>,
}

impl PrefixRule {
    /// The program name (first token) this rule is keyed by.
    pub fn program(&self) -> &str {
        self.pattern.first.as_ref()
    }

    /// The match this rule produces for `cmd`, if its prefix matches.
    pub fn matches(&self, cmd: &[String]) -> Option<RuleMatch> {
        self.pattern
            .matches_prefix(cmd)
            .map(|matched_prefix| RuleMatch::PrefixRuleMatch {
                matched_prefix,
                decision: self.decision,
                resolved_program: None,
                justification: self.justification.clone(),
            })
    }
}

/// Shared handle to one rule.
pub type RuleRef = Arc<PrefixRule>;

/// A network rule protocol.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkRuleProtocol {
    Http,
    Https,
    Socks5Tcp,
    Socks5Udp,
}

impl NetworkRuleProtocol {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "http" => Ok(Self::Http),
            "https" | "https_connect" | "http-connect" => Ok(Self::Https),
            "socks5_tcp" => Ok(Self::Socks5Tcp),
            "socks5_udp" => Ok(Self::Socks5Udp),
            other => Err(Error::invalid_rule(format!(
                "network_rule protocol must be one of http, https, socks5_tcp, socks5_udp (got {other})"
            ))),
        }
    }

    pub fn as_policy_string(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5Tcp => "socks5_tcp",
            Self::Socks5Udp => "socks5_udp",
        }
    }
}

/// One network rule. Network rules are recorded and validated even though no Phoenix component
/// consumes them yet; the network tooling slices will read them through [`crate::execpolicy::Policy`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NetworkRule {
    pub host: String,
    pub protocol: NetworkRuleProtocol,
    pub decision: Decision,
    pub justification: Option<String>,
}

/// Normalize a `network_rule` host: strip scheme/path/port, lowercase, trim trailing dot.
pub fn normalize_network_rule_host(raw: &str) -> Result<String> {
    let mut host = raw.trim();
    if host.is_empty() {
        return Err(Error::invalid_rule("network_rule host cannot be empty"));
    }
    if host.contains("://") || host.contains('/') || host.contains('?') || host.contains('#') {
        return Err(Error::invalid_rule(
            "network_rule host must be a hostname or IP literal (without scheme or path)",
        ));
    }

    if let Some(stripped) = host.strip_prefix('[') {
        let Some((inside, rest)) = stripped.split_once(']') else {
            return Err(Error::invalid_rule(
                "network_rule host has an invalid bracketed IPv6 literal",
            ));
        };
        let port_ok = match rest.strip_prefix(':') {
            Some(port) => !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()),
            None => false,
        };
        if !rest.is_empty() && !port_ok {
            return Err(Error::invalid_rule(format!(
                "network_rule host contains an unsupported suffix: {raw}"
            )));
        }
        host = inside;
    } else if host.matches(':').count() == 1 {
        if let Some((candidate, port)) = host.rsplit_once(':') {
            if !candidate.is_empty() && !port.is_empty() && port.chars().all(|c| c.is_ascii_digit())
            {
                host = candidate;
            }
        }
    }

    let normalized = host.trim_end_matches('.').trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Err(Error::invalid_rule("network_rule host cannot be empty"));
    }
    if normalized.contains('*') {
        return Err(Error::invalid_rule(
            "network_rule host must be a specific host; wildcards are not allowed",
        ));
    }
    if normalized.chars().any(char::is_whitespace) {
        return Err(Error::invalid_rule(
            "network_rule host cannot contain whitespace",
        ));
    }

    Ok(normalized)
}

/// One rule that matched a command, with the decision it carries.
///
/// Serialization matches Codex's `execpolicy check` output: externally tagged variants with
/// camelCase names, `resolvedProgram`/`justification` omitted when absent.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleMatch {
    PrefixRuleMatch {
        #[serde(rename = "matchedPrefix")]
        matched_prefix: Vec<String>,
        decision: Decision,
        #[serde(rename = "resolvedProgram", skip_serializing_if = "Option::is_none")]
        resolved_program: Option<PathBuf>,
        /// Optional rationale for why this rule exists.
        #[serde(skip_serializing_if = "Option::is_none")]
        justification: Option<String>,
    },
    HeuristicsRuleMatch {
        command: Vec<String>,
        decision: Decision,
    },
}

impl RuleMatch {
    pub fn decision(&self) -> Decision {
        match self {
            Self::PrefixRuleMatch { decision, .. } | Self::HeuristicsRuleMatch { decision, .. } => {
                *decision
            }
        }
    }

    /// Record the absolute program path that made an absolute-path command match a basename
    /// rule.
    pub fn with_resolved_program(self, resolved_program: &Path) -> Self {
        match self {
            Self::PrefixRuleMatch {
                matched_prefix,
                decision,
                justification,
                ..
            } => Self::PrefixRuleMatch {
                matched_prefix,
                decision,
                resolved_program: Some(resolved_program.to_path_buf()),
                justification,
            },
            other => other,
        }
    }
}

#[cfg(windows)]
const WINDOWS_EXECUTABLE_SUFFIXES: [&str; 4] = [".exe", ".cmd", ".bat", ".com"];

/// Case-folded lookup key for a bare executable name; on Windows the `.exe`/`.cmd`/`.bat`/`.com`
/// suffix is stripped as well.
pub(crate) fn executable_lookup_key(raw: &str) -> String {
    #[cfg(windows)]
    {
        let raw = raw.to_ascii_lowercase();
        for suffix in WINDOWS_EXECUTABLE_SUFFIXES {
            if let Some(stripped) = raw.strip_suffix(suffix) {
                return stripped.to_string();
            }
        }
        raw
    }
    #[cfg(not(windows))]
    {
        raw.to_string()
    }
}

pub(crate) fn executable_path_lookup_key(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(executable_lookup_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    #[test]
    fn prefix_patterns_match_the_documented_shapes() {
        let pattern = PrefixPattern {
            first: Arc::from("git"),
            rest: vec![PatternToken::Single("status".to_string())].into(),
        };
        assert_eq!(
            pattern.matches_prefix(&tokens(&["git", "status", "--short"])),
            Some(tokens(&["git", "status"]))
        );
        // Extra command tokens are fine; a shorter command or a different token is not.
        assert!(pattern.matches_prefix(&tokens(&["git"])).is_none());
        assert!(pattern.matches_prefix(&tokens(&["git", "log"])).is_none());
        assert!(pattern
            .matches_prefix(&tokens(&["hub", "status"]))
            .is_none());
    }

    #[test]
    fn pattern_tokens_accept_alternatives() {
        let pattern = PrefixPattern {
            first: Arc::from("sh"),
            rest: vec![PatternToken::Alts(vec!["-c".to_string(), "-l".to_string()])].into(),
        };
        assert!(pattern
            .matches_prefix(&tokens(&["sh", "-c", "boom"]))
            .is_some());
        assert!(pattern
            .matches_prefix(&tokens(&["sh", "-l", "boom"]))
            .is_some());
        assert!(pattern
            .matches_prefix(&tokens(&["sh", "-x", "boom"]))
            .is_none());

        let token = PatternToken::Alts(vec!["a".to_string(), "b".to_string()]);
        assert_eq!(token.alternatives(), ["a", "b"]);
    }

    #[test]
    fn network_hosts_are_normalized_like_codex() {
        assert_eq!(
            normalize_network_rule_host(" Example.COM. ").unwrap(),
            "example.com"
        );
        assert_eq!(
            normalize_network_rule_host("example.com:443").unwrap(),
            "example.com"
        );
        assert_eq!(normalize_network_rule_host("[::1]:8080").unwrap(), "::1");
        assert_eq!(
            normalize_network_rule_host("[2001:db8::1]").unwrap(),
            "2001:db8::1"
        );
        assert_eq!(
            normalize_network_rule_host("2001:db8::1").unwrap(),
            "2001:db8::1"
        );
    }

    #[test]
    fn network_hosts_reject_schemes_wildcards_and_whitespace() {
        for raw in [
            "https://example.com",
            "example.com/path",
            "example.com?x=1",
            "example.com#frag",
            "*.example.com",
            "exa mple.com",
            "",
            "   ",
            "[::1",
        ] {
            assert!(
                normalize_network_rule_host(raw).is_err(),
                "expected {raw:?} to be rejected"
            );
        }
        assert_eq!(
            normalize_network_rule_host("*.example.com")
                .unwrap_err()
                .to_string(),
            "invalid rule: network_rule host must be a specific host; wildcards are not allowed"
        );
        assert_eq!(
            normalize_network_rule_host("exa mple.com")
                .unwrap_err()
                .to_string(),
            "invalid rule: network_rule host cannot contain whitespace"
        );
        assert_eq!(
            normalize_network_rule_host("").unwrap_err().to_string(),
            "invalid rule: network_rule host cannot be empty"
        );
    }

    #[test]
    fn protocols_parse_aliases_and_render_policy_strings() {
        assert_eq!(
            NetworkRuleProtocol::parse("http").unwrap(),
            NetworkRuleProtocol::Http
        );
        assert_eq!(
            NetworkRuleProtocol::parse("https").unwrap(),
            NetworkRuleProtocol::Https
        );
        assert_eq!(
            NetworkRuleProtocol::parse("https_connect").unwrap(),
            NetworkRuleProtocol::Https
        );
        assert_eq!(
            NetworkRuleProtocol::parse("http-connect").unwrap(),
            NetworkRuleProtocol::Https
        );
        assert_eq!(
            NetworkRuleProtocol::parse("socks5_tcp").unwrap(),
            NetworkRuleProtocol::Socks5Tcp
        );
        assert_eq!(
            NetworkRuleProtocol::parse("socks5_udp").unwrap(),
            NetworkRuleProtocol::Socks5Udp
        );
        let error = NetworkRuleProtocol::parse("ftp").unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid rule: network_rule protocol must be one of http, https, socks5_tcp, socks5_udp (got ftp)"
        );
        assert_eq!(NetworkRuleProtocol::Https.as_policy_string(), "https");
    }

    #[test]
    fn rule_matches_serialize_with_codex_field_names() {
        let matched = RuleMatch::PrefixRuleMatch {
            matched_prefix: tokens(&["git", "status"]),
            decision: Decision::Allow,
            resolved_program: None,
            justification: Some("read-only".into()),
        };
        assert_eq!(
            serde_json::to_value(&matched).unwrap(),
            serde_json::json!({
                "prefixRuleMatch": {
                    "matchedPrefix": ["git", "status"],
                    "decision": "allow",
                    "justification": "read-only",
                }
            })
        );

        let heuristics = RuleMatch::HeuristicsRuleMatch {
            command: tokens(&["ls"]),
            decision: Decision::Prompt,
        };
        assert_eq!(
            serde_json::to_value(&heuristics).unwrap(),
            serde_json::json!({
                "heuristicsRuleMatch": {"command": ["ls"], "decision": "prompt"}
            })
        );
    }
}
