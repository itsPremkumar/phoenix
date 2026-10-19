//! Allowlist matching for proxy destinations.
//!
//! Grammar (a bounded subset of Codex's domain patterns):
//!
//! * `example.com` — exact host.
//! * `*.example.com` — single-label subdomains.
//! * `**.example.com` — the apex plus any-depth subdomains.
//! * `*` and `?` inside a label match within that label only.
//!
//! Deny wins over allow in callers; this module only decides allowlist membership.

use regex::Regex;

/// A compiled allowlist.
#[derive(Debug, Clone)]
pub struct HostMatcher {
    regex: Option<Regex>,
    empty: bool,
}

impl HostMatcher {
    /// Compile `patterns`. An empty list matches nothing (default deny).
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
            alternatives.push(compile_pattern(&pattern)?);
        }
        let regex = Regex::new(&format!("^(?:{})$", alternatives.join("|")))
            .map_err(|error| format!("cannot compile host allowlist: {error}"))?;
        Ok(Self {
            regex: Some(regex),
            empty: false,
        })
    }

    /// Whether the compiled allowlist contains no patterns at all.
    pub fn is_empty(&self) -> bool {
        self.empty
    }

    /// Whether `host` (optionally `host:port`) is allowed.
    pub fn allows(&self, host: &str) -> bool {
        let Some(regex) = &self.regex else {
            return false;
        };
        regex.is_match(&normalize_host(host))
    }
}

/// Lowercase, strip brackets, a trailing dot and any `:port` suffix.
pub fn normalize_host(host: &str) -> String {
    let mut value = host.trim().to_ascii_lowercase();
    if value.starts_with('[') {
        if let Some(end) = value.find(']') {
            value = value[1..end].to_string();
            return value;
        }
    }
    // Strip a port only when the remainder is not itself an IPv6 literal.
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

fn compile_pattern(pattern: &str) -> Result<String, String> {
    if pattern == "*" {
        return Ok(".*".into());
    }
    // Bracketed IPv6 literals are matched against the normalized (unbracketed) host.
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
                    // `**` spans labels: zero or more `label.` prefixes, so `**.example.com`
                    // matches the apex and every subdomain depth.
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(patterns: &[&str]) -> HostMatcher {
        HostMatcher::new(
            &patterns
                .iter()
                .map(|value| value.to_string())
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
}
