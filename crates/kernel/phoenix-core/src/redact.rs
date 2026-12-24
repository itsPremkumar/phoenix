//! Secret redaction primitives and the canonical redaction-list loader.
//!
//! The lists below mirror `config/security-redaction.json`, the single source
//! of truth for Phoenix's secret-detection prefixes, sensitive key hints and
//! protected path names. The JSON is optional: when it cannot be found the
//! built-in lists are used, so behavior is unchanged offline. An operator can
//! override the file location with `PHOENIX_SECURITY_REDACTION_FILE`.

use std::path::PathBuf;
use std::sync::OnceLock;

// ---- Built-in fallbacks (verbatim mirror of config/security-redaction.json) ----

const BUILTIN_SECRET_PATTERNS: &[(&str, &str)] = &[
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

const BUILTIN_PRIVATE_PATTERNS: &[(&str, &str)] = &[
    ("@", "an email address"),
    ("4111 1111 1111 1111", "a card number"),
];

const BUILTIN_SECRET_PREFIXES: &[&str] = &[
    "-----BEGIN ",
    "ABIA",
    "ACCA",
    "AGE-SECRET-KEY-",
    "AIza",
    "AIzaSy",
    "AKIA",
    "ASIA",
    "ATTA",
    "DefaultEndpointsProtocol=",
    "EAA",
    "SG.",
    "aio_",
    "dop_v1_",
    "eyJ",
    "eyJhbGciOi",
    "ghp_",
    "gho_",
    "ghr_",
    "ghs_",
    "ghu_",
    "github_pat_",
    "glpat-",
    "gloas-",
    "gsk_",
    "hf_",
    "hvs.",
    "lin_api_",
    "npm_",
    "ntn_",
    "nvapi-",
    "ocp_",
    "pplx-",
    "phc_",
    "pk-",
    "pk_live_",
    "pk_test_",
    "pypi-AgEIcHlwaS",
    "r8_",
    "rk_live_",
    "rk_test_",
    "shpca_",
    "shppa_",
    "shpat_",
    "shpss_",
    "sk-",
    "sk-or-v1-",
    "sk_or_v1-",
    "sk-proj-",
    "sk-ant-api03-",
    "sk-ant-",
    "sk-cp-",
    "sk_live_",
    "sk_test_",
    "sk_",
    "sntrys_",
    "sq0atp-",
    "sq0csp-",
    "tskey-",
    "tvly-",
    "vault:v1:",
    "whsec_",
    "xai-",
    "xapp-",
    "xkeysib-",
    "xoxa-",
    "xoxb-",
    "xoxp-",
    "xoxr-",
    "xoxs-",
    "ya29.",
];

const BUILTIN_SENSITIVE_KEY_HINTS: &[&str] = &[
    "api_key",
    "apikey",
    "api-key",
    "x-api-key",
    "authorization",
    "auth",
    "auth_token",
    "x-auth-token",
    "access_key",
    "access_token",
    "x-access-token",
    "refresh_token",
    "client_secret",
    "private_key",
    "secret",
    "secret_key",
    "password",
    "passwd",
    "pass",
    "token",
    "credential",
    "credentials",
    "cookie",
    "set_cookie",
    "bearer",
    "email",
];

const BUILTIN_PROTECTED_NAMES: &[&str] = &[
    ".env",
    ".env.local",
    "id_rsa",
    "id_ed25519",
    "credentials",
    "secrets.yaml",
    "secrets.json",
    "keystore",
];

const BUILTIN_PROTECTED_FRAGMENTS: &[&str] =
    &["secret", "password", "token", "private_key", ".pem"];

const BUILTIN_KEY_PREFIX_MIN_LENGTHS: &[(&str, usize)] = &[
    ("sk-proj-", 20),
    ("sk-ant-api03-", 20),
    ("sk-ant-", 20),
    ("sk-or-v1-", 20),
    ("sk-cp-", 20),
    ("sk-", 20),
    ("gsk_", 15),
    ("nvapi-", 15),
    ("AIzaSy", 20),
    ("ya29.", 20),
    ("pplx-", 20),
    ("hf_", 15),
    ("r8_", 20),
    ("AKIA", 12),
    ("ASIA", 12),
    ("ABIA", 12),
    ("ACCA", 12),
    ("DefaultEndpointsProtocol=", 10),
    ("sk_live_", 15),
    ("sk_test_", 15),
    ("pk_live_", 15),
    ("pk_test_", 15),
    ("rk_live_", 15),
    ("rk_test_", 15),
    ("sq0atp-", 15),
    ("sq0csp-", 15),
    ("ghp_", 15),
    ("gho_", 15),
    ("ghu_", 15),
    ("ghs_", 15),
    ("github_pat_", 15),
    ("glpat-", 15),
    ("gloas-", 15),
    ("npm_", 15),
    ("pypi-AgEIcHlwaS", 10),
    ("xoxb-", 15),
    ("xoxp-", 15),
    ("xapp-", 15),
    ("xoxs-", 15),
    ("SG.", 20),
    ("xkeysib-", 15),
    ("shpat_", 15),
    ("shpca_", 15),
    ("shppa_", 15),
    ("shpss_", 15),
    ("ntn_", 15),
    ("lin_api_", 15),
    ("aio_", 15),
    ("phc_", 15),
    ("sntrys_", 15),
    ("dop_v1_", 15),
    ("tskey-", 15),
    ("tvly-", 15),
    ("hvs.", 15),
    ("vault:v1:", 10),
    ("AGE-SECRET-KEY-", 10),
    ("EAA", 30),
    ("ATTA", 30),
    ("eyJ", 30),
    ("whsec_", 15),
    ("ocp_", 15),
];

const BUILTIN_SCAN_SECRET_FIELD_NAMES: &[&str] = &[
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

const BUILTIN_SECURITY_SENSITIVE_KEYS: &[&str] = &[
    "api_key",
    "apikey",
    "authorization",
    "access_token",
    "refresh_token",
    "auth_token",
    "client_secret",
    "password",
    "passwd",
    "secret",
    "secret_key",
    "private_key",
    "cookie",
    "set_cookie",
];

const BUILTIN_SANITIZATION_SENSITIVE_KEY_HINTS: &[&str] = &[
    "api_key",
    "apikey",
    "api-key",
    "secret",
    "token",
    "password",
    "passwd",
    "authorization",
    "auth_token",
    "access_key",
    "client_secret",
    "private_key",
];

const BUILTIN_SANITIZATION_SECRET_TOKEN_PREFIXES: &[&str] =
    &["sk-", "sk_", "ghp_", "gho_", "xoxb-", "xoxp-", "pk-"];

const BUILTIN_SANITIZATION_CREDENTIAL_VALUE_PREFIXES: &[&str] = &[
    "sk-ant-",
    "AKIA",
    "ASIA",
    "AIza",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxa-",
    "xoxb-",
    "xoxp-",
    "xoxr-",
    "xoxs-",
    "npm_",
    "ya29.",
];

const BUILTIN_SANITIZATION_BARE_OPAQUE_TOKEN_PREFIXES: &[&str] =
    &["xai-", "nvapi-", "gsk_", "hf_", "pplx-"];

const BUILTIN_BRAIN_SENSITIVE_KEYS: &[&str] = &[
    "authorization",
    "api_key",
    "apikey",
    "api-key",
    "x-api-key",
    "x-auth-token",
    "x-access-token",
    "token",
    "secret",
    "password",
    "passwd",
    "pass",
    "credential",
    "credentials",
    "access_token",
    "refresh_token",
    "client_secret",
    "private_key",
    "auth",
    "bearer",
    "email",
];

const BUILTIN_BRAIN_COMMAND_SENSITIVE_PATTERNS: &[&str] = &[
    "bearer ",
    "authorization: ",
    "x-api-key: ",
    "x-auth-token: ",
    "api_key=",
    "apikey=",
    "api-key=",
    "token=",
    "secret=",
    "password=",
    "passwd=",
    "access_token=",
    "_pass=",
    "_password=",
    "_passwd=",
    "_secret=",
    "_token=",
    "_key=",
    "_apikey=",
    "_api_key=",
    "_credential=",
    "_credentials=",
    "_auth=",
];

// ---- File parsing / OnceLock cache ----

#[derive(serde::Deserialize)]
struct FileConfig {
    #[serde(default)]
    secret_prefixes: Vec<String>,
    #[serde(default)]
    sensitive_key_hints: Vec<String>,
    #[serde(default)]
    protected_names: Vec<String>,
    #[serde(default)]
    protected_fragments: Vec<String>,
    #[serde(default)]
    key_prefix_min_lengths: Vec<(String, usize)>,
    #[serde(default)]
    sets: FileSets,
}

#[derive(serde::Deserialize, Default)]
struct FileSets {
    #[serde(default)]
    secret_patterns: Vec<(String, String)>,
    #[serde(default)]
    private_patterns: Vec<(String, String)>,
    #[serde(default)]
    scan_secret_field_names: Vec<String>,
    #[serde(default)]
    security_sensitive_keys: Vec<String>,
    #[serde(default)]
    sanitization_sensitive_key_hints: Vec<String>,
    #[serde(default)]
    sanitization_secret_token_prefixes: Vec<String>,
    #[serde(default)]
    sanitization_credential_value_prefixes: Vec<String>,
    #[serde(default)]
    sanitization_bare_opaque_token_prefixes: Vec<String>,
    #[serde(default)]
    brain_sensitive_keys: Vec<String>,
    #[serde(default)]
    brain_command_sensitive_patterns: Vec<String>,
}

/// Fully resolved, 'static lists. Strings read from the config file are leaked
/// once at initialization; this data is process-lifetime configuration.
struct ResolvedConfig {
    secret_patterns: Vec<(&'static str, &'static str)>,
    private_patterns: Vec<(&'static str, &'static str)>,
    secret_prefixes: Vec<&'static str>,
    sensitive_key_hints: Vec<&'static str>,
    protected_names: Vec<&'static str>,
    protected_fragments: Vec<&'static str>,
    key_prefix_min_lengths: Vec<(&'static str, usize)>,
    scan_secret_field_names: Vec<&'static str>,
    security_sensitive_keys: Vec<&'static str>,
    sanitization_sensitive_key_hints: Vec<&'static str>,
    sanitization_secret_token_prefixes: Vec<&'static str>,
    sanitization_credential_value_prefixes: Vec<&'static str>,
    sanitization_bare_opaque_token_prefixes: Vec<&'static str>,
    brain_sensitive_keys: Vec<&'static str>,
    brain_command_sensitive_patterns: Vec<&'static str>,
}

fn leak_str(value: String) -> &'static str {
    &*Box::leak(value.into_boxed_str())
}

fn resolve_strings(values: Vec<String>, builtin: &'static [&'static str]) -> Vec<&'static str> {
    if values.is_empty() {
        builtin.to_vec()
    } else {
        values.into_iter().map(leak_str).collect()
    }
}

fn resolve_pairs(
    values: Vec<(String, String)>,
    builtin: &'static [(&'static str, &'static str)],
) -> Vec<(&'static str, &'static str)> {
    if values.is_empty() {
        builtin.to_vec()
    } else {
        values
            .into_iter()
            .map(|(left, right)| (leak_str(left), leak_str(right)))
            .collect()
    }
}

fn resolve_lengths(
    values: Vec<(String, usize)>,
    builtin: &'static [(&'static str, usize)],
) -> Vec<(&'static str, usize)> {
    if values.is_empty() {
        builtin.to_vec()
    } else {
        values
            .into_iter()
            .map(|(prefix, length)| (leak_str(prefix), length))
            .collect()
    }
}

impl ResolvedConfig {
    fn builtin() -> Self {
        Self {
            secret_patterns: BUILTIN_SECRET_PATTERNS.to_vec(),
            private_patterns: BUILTIN_PRIVATE_PATTERNS.to_vec(),
            secret_prefixes: BUILTIN_SECRET_PREFIXES.to_vec(),
            sensitive_key_hints: BUILTIN_SENSITIVE_KEY_HINTS.to_vec(),
            protected_names: BUILTIN_PROTECTED_NAMES.to_vec(),
            protected_fragments: BUILTIN_PROTECTED_FRAGMENTS.to_vec(),
            key_prefix_min_lengths: BUILTIN_KEY_PREFIX_MIN_LENGTHS.to_vec(),
            scan_secret_field_names: BUILTIN_SCAN_SECRET_FIELD_NAMES.to_vec(),
            security_sensitive_keys: BUILTIN_SECURITY_SENSITIVE_KEYS.to_vec(),
            sanitization_sensitive_key_hints: BUILTIN_SANITIZATION_SENSITIVE_KEY_HINTS.to_vec(),
            sanitization_secret_token_prefixes: BUILTIN_SANITIZATION_SECRET_TOKEN_PREFIXES.to_vec(),
            sanitization_credential_value_prefixes: BUILTIN_SANITIZATION_CREDENTIAL_VALUE_PREFIXES
                .to_vec(),
            sanitization_bare_opaque_token_prefixes:
                BUILTIN_SANITIZATION_BARE_OPAQUE_TOKEN_PREFIXES.to_vec(),
            brain_sensitive_keys: BUILTIN_BRAIN_SENSITIVE_KEYS.to_vec(),
            brain_command_sensitive_patterns: BUILTIN_BRAIN_COMMAND_SENSITIVE_PATTERNS.to_vec(),
        }
    }

    fn from_file(file: FileConfig) -> Self {
        let sets = file.sets;
        Self {
            secret_patterns: resolve_pairs(sets.secret_patterns, BUILTIN_SECRET_PATTERNS),
            private_patterns: resolve_pairs(sets.private_patterns, BUILTIN_PRIVATE_PATTERNS),
            secret_prefixes: resolve_strings(file.secret_prefixes, BUILTIN_SECRET_PREFIXES),
            sensitive_key_hints: resolve_strings(
                file.sensitive_key_hints,
                BUILTIN_SENSITIVE_KEY_HINTS,
            ),
            protected_names: resolve_strings(file.protected_names, BUILTIN_PROTECTED_NAMES),
            protected_fragments: resolve_strings(
                file.protected_fragments,
                BUILTIN_PROTECTED_FRAGMENTS,
            ),
            key_prefix_min_lengths: resolve_lengths(
                file.key_prefix_min_lengths,
                BUILTIN_KEY_PREFIX_MIN_LENGTHS,
            ),
            scan_secret_field_names: resolve_strings(
                sets.scan_secret_field_names,
                BUILTIN_SCAN_SECRET_FIELD_NAMES,
            ),
            security_sensitive_keys: resolve_strings(
                sets.security_sensitive_keys,
                BUILTIN_SECURITY_SENSITIVE_KEYS,
            ),
            sanitization_sensitive_key_hints: resolve_strings(
                sets.sanitization_sensitive_key_hints,
                BUILTIN_SANITIZATION_SENSITIVE_KEY_HINTS,
            ),
            sanitization_secret_token_prefixes: resolve_strings(
                sets.sanitization_secret_token_prefixes,
                BUILTIN_SANITIZATION_SECRET_TOKEN_PREFIXES,
            ),
            sanitization_credential_value_prefixes: resolve_strings(
                sets.sanitization_credential_value_prefixes,
                BUILTIN_SANITIZATION_CREDENTIAL_VALUE_PREFIXES,
            ),
            sanitization_bare_opaque_token_prefixes: resolve_strings(
                sets.sanitization_bare_opaque_token_prefixes,
                BUILTIN_SANITIZATION_BARE_OPAQUE_TOKEN_PREFIXES,
            ),
            brain_sensitive_keys: resolve_strings(
                sets.brain_sensitive_keys,
                BUILTIN_BRAIN_SENSITIVE_KEYS,
            ),
            brain_command_sensitive_patterns: resolve_strings(
                sets.brain_command_sensitive_patterns,
                BUILTIN_BRAIN_COMMAND_SENSITIVE_PATTERNS,
            ),
        }
    }
}

static REDACTION_CONFIG: OnceLock<ResolvedConfig> = OnceLock::new();

fn find_config_file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PHOENIX_SECURITY_REDACTION_FILE") {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path);
    }
    let relative = PathBuf::from("config").join("security-redaction.json");
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(current_dir) = std::env::current_dir() {
        roots.extend(current_dir.ancestors().map(std::path::Path::to_path_buf));
    }
    // CARGO_MANIFEST_DIR is baked in when this crate is compiled; walking up
    // from it reaches the workspace root in both `cargo test` and normal use.
    roots.extend(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .map(std::path::Path::to_path_buf),
    );
    roots
        .into_iter()
        .map(|root| root.join(&relative))
        .find(|candidate| candidate.is_file())
}

fn resolved() -> &'static ResolvedConfig {
    REDACTION_CONFIG.get_or_init(|| {
        let file = find_config_file()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|contents| serde_json::from_str::<FileConfig>(&contents).ok());
        file.map_or_else(ResolvedConfig::builtin, ResolvedConfig::from_file)
    })
}

// ---- Public accessors ----

/// Pattern → human-readable kind pairs used by [`redact`] and `scan_text`.
#[must_use]
pub fn secret_patterns() -> &'static [(&'static str, &'static str)] {
    &resolved().secret_patterns
}

/// Private-data patterns (email addresses, card numbers) used by [`redact`].
#[must_use]
pub fn private_patterns() -> &'static [(&'static str, &'static str)] {
    &resolved().private_patterns
}

/// Union of all secret token prefixes across Phoenix.
#[must_use]
pub fn secret_prefixes() -> &'static [&'static str] {
    &resolved().secret_prefixes
}

/// Union of all sensitive JSON/TOML key hints across Phoenix.
#[must_use]
pub fn sensitive_key_hints() -> &'static [&'static str] {
    &resolved().sensitive_key_hints
}

/// Protected file names (from `phoenix-security`'s consequence analyzer).
#[must_use]
pub fn protected_names() -> &'static [&'static str] {
    &resolved().protected_names
}

/// Protected path fragments (from `phoenix-security`'s consequence analyzer).
#[must_use]
pub fn protected_fragments() -> &'static [&'static str] {
    &resolved().protected_fragments
}

/// Prefix → minimum suffix length table from brain-agent's sanitizer.
#[must_use]
pub fn key_prefix_min_lengths() -> &'static [(&'static str, usize)] {
    &resolved().key_prefix_min_lengths
}

/// Field names reported as secret-like by `phoenix-security::scan`.
#[must_use]
pub fn scan_secret_field_names() -> &'static [&'static str] {
    &resolved().scan_secret_field_names
}

/// Exact key names treated as sensitive by `phoenix-security::redact`.
#[must_use]
pub fn security_sensitive_keys() -> &'static [&'static str] {
    &resolved().security_sensitive_keys
}

/// Sensitive key hints used by `phoenix-sanitization::redact`.
#[must_use]
pub fn sanitization_sensitive_key_hints() -> &'static [&'static str] {
    &resolved().sanitization_sensitive_key_hints
}

/// Bare token prefixes used by `phoenix-sanitization::redact`.
#[must_use]
pub fn sanitization_secret_token_prefixes() -> &'static [&'static str] {
    &resolved().sanitization_secret_token_prefixes
}

/// Credential-shaped value prefixes used by `phoenix-sanitization::redact`.
#[must_use]
pub fn sanitization_credential_value_prefixes() -> &'static [&'static str] {
    &resolved().sanitization_credential_value_prefixes
}

/// Opaque token prefixes used by `phoenix-sanitization::redact`.
#[must_use]
pub fn sanitization_bare_opaque_token_prefixes() -> &'static [&'static str] {
    &resolved().sanitization_bare_opaque_token_prefixes
}

/// Sensitive keys used by brain-agent's sanitizer.
#[must_use]
pub fn brain_sensitive_keys() -> &'static [&'static str] {
    &resolved().brain_sensitive_keys
}

/// Command substrings whose following value is redacted by brain-agent.
#[must_use]
pub fn brain_command_sensitive_patterns() -> &'static [&'static str] {
    &resolved().brain_command_sensitive_patterns
}

// ---- Redaction entry point ----

#[must_use]
pub fn redact(text: &str) -> (String, Vec<String>) {
    let mut out = text.to_string();
    let mut kinds = Vec::new();
    for (pattern, kind) in secret_patterns().iter().chain(private_patterns().iter()) {
        if out.contains(pattern) {
            out = out.replace(pattern, &format!("[{kind} redacted]"));
            if !kinds.iter().any(|held| held == kind) {
                kinds.push((*kind).to_string());
            }
        }
    }
    (out, kinds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_redacted_and_only_its_kind_is_reported() {
        let (text, kinds) = redact("the key is sk-abcdefghijklmnop");
        assert!(!text.contains("sk-abcdefghijklmnop"));
        assert!(text.contains("redacted"));
        assert_eq!(kinds, vec!["an API key".to_string()]);
    }

    #[test]
    fn an_answer_without_a_secret_is_untouched() {
        let (text, kinds) = redact("the parser reads the file twice");
        assert_eq!(text, "the parser reads the file twice");
        assert_eq!(kinds.len(), 0);
    }

    #[test]
    fn canonical_lists_are_never_empty() {
        assert_ne!(secret_patterns().len(), 0);
        assert_ne!(private_patterns().len(), 0);
        assert_ne!(secret_prefixes().len(), 0);
        assert_ne!(sensitive_key_hints().len(), 0);
        assert_ne!(protected_names().len(), 0);
        assert_ne!(protected_fragments().len(), 0);
        assert_ne!(key_prefix_min_lengths().len(), 0);
    }

    #[test]
    fn brain_agent_prefix_length_table_is_preserved() {
        let table = key_prefix_min_lengths();
        assert_eq!(table.first().copied(), Some(("sk-proj-", 20)));
        assert!(table
            .iter()
            .any(|&(prefix, len)| prefix == "sk-or-v1-" && len == 20));
        assert!(table
            .iter()
            .any(|&(prefix, len)| prefix == "AKIA" && len == 12));
    }

    /// Guards against the JSON file drifting from the offline fallbacks. When
    /// the file is absent this trivially compares the fallback with itself.
    #[test]
    fn canonical_config_matches_builtin_fallbacks() {
        assert_eq!(secret_patterns(), BUILTIN_SECRET_PATTERNS);
        assert_eq!(private_patterns(), BUILTIN_PRIVATE_PATTERNS);
        assert_eq!(secret_prefixes(), BUILTIN_SECRET_PREFIXES);
        assert_eq!(sensitive_key_hints(), BUILTIN_SENSITIVE_KEY_HINTS);
        assert_eq!(protected_names(), BUILTIN_PROTECTED_NAMES);
        assert_eq!(protected_fragments(), BUILTIN_PROTECTED_FRAGMENTS);
        assert_eq!(key_prefix_min_lengths(), BUILTIN_KEY_PREFIX_MIN_LENGTHS);
        assert_eq!(scan_secret_field_names(), BUILTIN_SCAN_SECRET_FIELD_NAMES);
        assert_eq!(security_sensitive_keys(), BUILTIN_SECURITY_SENSITIVE_KEYS);
        assert_eq!(
            sanitization_sensitive_key_hints(),
            BUILTIN_SANITIZATION_SENSITIVE_KEY_HINTS
        );
        assert_eq!(
            sanitization_secret_token_prefixes(),
            BUILTIN_SANITIZATION_SECRET_TOKEN_PREFIXES
        );
        assert_eq!(
            sanitization_credential_value_prefixes(),
            BUILTIN_SANITIZATION_CREDENTIAL_VALUE_PREFIXES
        );
        assert_eq!(
            sanitization_bare_opaque_token_prefixes(),
            BUILTIN_SANITIZATION_BARE_OPAQUE_TOKEN_PREFIXES
        );
        assert_eq!(brain_sensitive_keys(), BUILTIN_BRAIN_SENSITIVE_KEYS);
        assert_eq!(
            brain_command_sensitive_patterns(),
            BUILTIN_BRAIN_COMMAND_SENSITIVE_PATTERNS
        );
    }
}
