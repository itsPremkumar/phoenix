use regex::Regex;

#[derive(Debug, Clone)]
pub struct HostMatcher {
    regex: Option<Regex>,
    empty: bool,
}

impl Default for HostMatcher {
    fn default() -> Self {
        HostMatcher {
            regex: None,
            empty: true,
        }
    }
}

impl HostMatcher {
    /// # Errors
    ///
    /// Returns an error message when a pattern is blank or cannot be compiled
    /// into the allowlist regex.
    pub fn new(patterns: &[String]) -> Result<Self, String> {
        if patterns.is_empty() {
            return Ok(Self {
                regex: None,
                empty: true,
            });
        }
        let mut alternatives = Vec::new();
        for pattern in patterns {
            let pattern = pattern.trim().to_ascii_lowercase();
            if pattern.is_empty() {
                return Err("host patterns must not be blank".into());
            }
            alternatives.push(compile_pattern(&pattern));
        }
        let regex = Regex::new(&format!("^(?:{})$", alternatives.join("|")))
            .map_err(|error| format!("cannot compile host allowlist: {error}"))?;
        Ok(Self {
            regex: Some(regex),
            empty: false,
        })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.empty
    }

    #[must_use]
    pub fn allows(&self, host: &str) -> bool {
        let Some(regex) = &self.regex else {
            return false;
        };
        regex.is_match(&normalize_host(host))
    }
}

#[derive(Debug, Clone, Default)]
pub struct NetworkHosts {
    allow: HostMatcher,
    deny: HostMatcher,
}

impl NetworkHosts {
    /// # Errors
    ///
    /// Returns an error message when an allowed or denied pattern is invalid.
    pub fn new(allowed: &[String], denied: &[String]) -> Result<Self, String> {
        Ok(NetworkHosts {
            allow: HostMatcher::new(allowed)?,
            deny: HostMatcher::new(denied)?,
        })
    }

    #[must_use]
    pub fn allows(&self, host: &str) -> bool {
        if self.deny.allows(host) {
            return false;
        }
        self.allow.allows(host)
    }

    #[must_use]
    pub fn has_no_denials(&self) -> bool {
        self.deny.is_empty()
    }
}

#[must_use]
pub fn normalize_host(host: &str) -> String {
    let mut value = host.trim().to_ascii_lowercase();
    if value.starts_with('[') {
        if let Some(end) = value.find(']') {
            value = value[1..end].to_string();
            return value;
        }
    }
    if let Some((head, tail)) = value.rsplit_once(':') {
        if !head.contains(':') && tail.chars().all(|c| c.is_ascii_digit()) && !tail.is_empty() {
            value = head.to_string();
        }
    }
    while value.ends_with('.') {
        value.pop();
    }
    value
}

fn compile_pattern(pattern: &str) -> String {
    if pattern == "*" {
        return ".*".into();
    }
    let pattern = if pattern.starts_with('[') && pattern.ends_with(']') && pattern.len() > 2 {
        &pattern[1..pattern.len() - 1]
    } else {
        pattern
    };
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '*' => {
                if chars.peek() == Some(&'*') {
                    chars.next();
                    if chars.peek() == Some(&'.') {
                        chars.next();
                    }
                    out.push_str("(?:[^.]+\\.)*");
                } else {
                    out.push_str("[^.]+");
                }
            }
            '?' => out.push_str("[^.]"),
            other => out.push_str(&regex::escape(&other.to_string())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(patterns: &[&str]) -> HostMatcher {
        HostMatcher::new(
            &patterns
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    #[test]
    fn empty_allowlist_matches_nothing() {
        let matcher = matcher(&[]);
        assert!(matcher.is_empty());
        assert!(!matcher.allows("example.com"));
    }

    #[test]
    fn exact_hosts_ignore_case_and_port() {
        let matcher = matcher(&["Example.com"]);
        assert!(matcher.allows("example.com"));
        assert!(matcher.allows("example.com:443"));
        assert!(matcher.allows("EXAMPLE.COM."));
        assert!(!matcher.allows("api.example.com"));
        assert!(!matcher.allows("badexample.com"));
    }

    #[test]
    fn wildcard_levels_follow_the_grammar() {
        let single = matcher(&["*.example.com"]);
        assert!(single.allows("api.example.com"));
        assert!(!single.allows("example.com"));
        assert!(!single.allows("a.b.example.com"), "single-label wildcard");

        let deep = matcher(&["**.example.com"]);
        assert!(deep.allows("example.com"));
        assert!(deep.allows("api.example.com"));
        assert!(deep.allows("a.b.example.com"));

        let global = matcher(&["*"]);
        assert!(global.allows("anything.example"));
    }

    #[test]
    fn ipv6_literals_work() {
        let matcher = matcher(&["[::1]"]);
        assert!(matcher.allows("[::1]:8080"));
        assert!(matcher.allows("::1"));
    }

    #[test]
    fn a_denial_wins_over_an_allowance() {
        let hosts = NetworkHosts::new(
            &["example.com".to_string(), "api.example.com".to_string()],
            &["api.example.com".to_string()],
        )
        .unwrap();
        assert!(hosts.allows("example.com"));
        assert!(!hosts.allows("api.example.com"));
        assert!(!hosts.allows("other.example.com"));
        assert!(!hosts.has_no_denials());
    }

    #[test]
    fn an_empty_allowlist_denies_everything() {
        let hosts = NetworkHosts::new(&[], &[]).unwrap();
        assert!(!hosts.allows("example.com"));
        assert!(hosts.has_no_denials());
    }

    #[test]
    fn a_denial_also_covers_a_private_destination() {
        let hosts =
            NetworkHosts::new(&["127.0.0.1".to_string()], &["127.0.0.1".to_string()]).unwrap();
        assert!(!hosts.allows("127.0.0.1"));
    }
}
