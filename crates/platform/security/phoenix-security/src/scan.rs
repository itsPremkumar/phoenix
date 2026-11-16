use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SecretFinding {
    pub field: String,
    pub kind: &'static str,
    pub line: Option<usize>,
}

impl SecretFinding {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "field": self.field,
            "kind": self.kind,
            "line": self.line,
        })
    }
}

const PATTERNS: &[(&str, &str)] = &[
    ("sk-", "an API key"),
    ("sk_live_", "an API key"),
    ("pk_live_", "an API key"),
    ("ghp_", "a GitHub token"),
    ("gho_", "a GitHub token"),
    ("github_pat_", "a GitHub token"),
    ("xoxb-", "a chat token"),
    ("xoxp-", "a chat token"),
    ("AKIA", "an AWS access key"),
    ("AIza", "a Google API key"),
    ("-----BEGIN ", "a private key"),
    ("eyJhbGciOi", "a JSON web token"),
];

const SECRET_FIELD_NAMES: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "access_key",
    "private_key",
    "credential",
    "credentials",
];

pub fn scan_json(value: &serde_json::Value) -> Vec<SecretFinding> {
    let mut findings = Vec::new();
    walk(value, &mut String::new(), &mut findings);
    findings
}

fn walk(value: &serde_json::Value, path: &mut String, findings: &mut Vec<SecretFinding>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                let previous = path.len();
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(key);
                if SECRET_FIELD_NAMES
                    .iter()
                    .any(|name| key.to_lowercase().replace('-', "_").contains(name))
                {
                    findings.push(SecretFinding {
                        field: path.clone(),
                        kind: "a field named as a secret",
                        line: None,
                    });
                }
                walk(child, path, findings);
                path.truncate(previous);
            }
        }
        serde_json::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                let previous = path.len();
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(&index.to_string());
                walk(child, path, findings);
                path.truncate(previous);
            }
        }
        serde_json::Value::String(text) => {
            for (pattern, kind) in PATTERNS {
                if text.contains(pattern) {
                    findings.push(SecretFinding {
                        field: path.clone(),
                        kind,
                        line: None,
                    });
                    break;
                }
            }
        }
        _ => {}
    }
}

pub fn scan_text(text: &str, field: &str) -> Vec<SecretFinding> {
    let mut findings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        for (pattern, kind) in PATTERNS {
            if line.contains(pattern) {
                findings.push(SecretFinding {
                    field: field.to_string(),
                    kind,
                    line: Some(index + 1),
                });
                break;
            }
        }
    }
    findings
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanReport {
    pub findings: Vec<SecretFinding>,
    pub clean: bool,
}

impl ScanReport {
    pub fn new(findings: Vec<SecretFinding>) -> Self {
        Self {
            clean: findings.is_empty(),
            findings,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "clean": self.clean,
            "findings": self.findings.iter().map(|finding| finding.to_json()).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_finding_names_the_field_and_never_the_value() {
        let value = json!({"bot": {"soul": "the key is sk-abcdefghijklmnop"}});
        let findings = scan_json(&value);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].field, "bot.soul");
        assert_eq!(findings[0].kind, "an API key");
        let report = serde_json::to_string(&findings[0].to_json()).unwrap();
        assert!(!report.contains("abcdefghijklmnop"));
    }

    #[test]
    fn a_field_named_as_a_secret_is_reported_whatever_it_holds() {
        let value = json!({"bot": {"password": "hunter2"}});
        let findings = scan_json(&value);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].field, "bot.password");
    }

    #[test]
    fn a_clean_template_reports_nothing() {
        let value = json!({"name": "worker", "soul": "reads the sources"});
        let report = ScanReport::new(scan_json(&value));
        assert!(report.clean);
    }

    #[test]
    fn a_text_scan_reports_the_line() {
        let findings = scan_text("first line\nAKIAIOSFODNN7EXAMPLE\n", "bot.soul");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].line, Some(2));
    }
}
