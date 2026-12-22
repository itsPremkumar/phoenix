use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

/// Expand `${VAR}` placeholders using environment variables. Unset variables
/// are left untouched so the caller still reports a clear missing-file error.
/// Used for `file:` references in configuration, allowing portable paths such
/// as `file:${APPDATA}/phoenix/store.pass`.
#[must_use]
pub fn expand_env_placeholders(input: &str) -> String {
    let mut out = input.to_string();
    let mut cursor = 0usize;
    while let Some(relative) = out[cursor..].find("${") {
        let open = cursor + relative;
        let Some(close_relative) = out[open + 2..].find('}') else {
            break;
        };
        let close = open + 2 + close_relative;
        let name = &out[open + 2..close];
        match std::env::var(name) {
            Ok(value) => {
                out.replace_range(open..=close, &value);
                cursor = open + value.len();
            }
            Err(_) => cursor = close + 1,
        }
    }
    out
}

/// A parsed secret reference — the single canonical representation shared by
/// every configuration layer. Existing resolvers can classify a string here
/// and keep their own error wording while delegating the parsing rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretReference {
    /// A literal value (no reference prefix).
    Literal(String),
    /// An environment variable name, from `env:`, `${VAR}` or `$VAR`.
    Environment(String),
    /// An already-expanded file path, from `file:` with `${VAR}` substitution.
    File(String),
}

/// Classify a reference string without touching the filesystem or environment.
#[must_use]
pub fn classify_reference(reference: &str) -> SecretReference {
    let reference = reference.trim();
    if let Some(name) = reference.strip_prefix("env:") {
        return SecretReference::Environment(name.trim().to_string());
    }
    if let Some(name) = reference
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
    {
        return SecretReference::Environment(name.trim().to_string());
    }
    if let Some(name) = reference.strip_prefix('$') {
        return SecretReference::Environment(name.trim().to_string());
    }
    if let Some(path) = reference.strip_prefix("file:") {
        return SecretReference::File(expand_env_placeholders(path.trim()));
    }
    SecretReference::Literal(reference.to_string())
}

/// Compare two credential byte strings without leaking where they differ.
///
/// Both inputs are hashed to a fixed-size digest first, so the comparison is
/// constant time with respect to content *and* length. Use this for operator
/// tokens and other shared secrets; ordinary equality is fine for non-secret
/// identifiers.
#[must_use]
pub fn constant_time_eq(expected: &[u8], provided: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    use subtle::ConstantTimeEq;
    let expected = Sha256::digest(expected);
    let provided = Sha256::digest(provided);
    bool::from(expected.as_slice().ct_eq(provided.as_slice()))
}

/// Resolve a reference to its secret value using the canonical rules.
///
/// # Errors
///
/// Returns [`SecretError`] when an environment variable is missing, a file
/// cannot be read, or a file is empty.
pub fn resolve_reference(reference: &str) -> Result<String, SecretError> {
    match classify_reference(reference) {
        SecretReference::Literal(value) => Ok(value),
        SecretReference::Environment(name) => Secret::from_env(&name).map(|secret| secret.0),
        SecretReference::File(path) => {
            let value = std::fs::read_to_string(&path).map_err(|e| SecretError::File {
                path: path.clone(),
                message: e.to_string(),
            })?;
            let value = value.trim().to_string();
            if value.is_empty() {
                return Err(SecretError::EmptyFile(path));
            }
            Ok(value)
        }
    }
}

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Resolve a reference, including the `phoenix-auth:` provider-store form.
    ///
    /// # Errors
    ///
    /// Returns [`SecretError`] when the reference cannot be resolved or the
    /// auth store cannot be read.
    pub fn resolve(reference: &str) -> Result<Self, SecretError> {
        let reference = reference.trim();
        // Canonical delegation for the common forms. The shim keeps the
        // `phoenix-auth:` provider-store form handled locally below.
        if !reference.starts_with("phoenix-auth:") {
            return Ok(Self(resolve_reference(reference)?));
        }
        if let Some(provider) = reference.strip_prefix("phoenix-auth:") {
            let path = auth_store_path();
            let value = std::fs::read_to_string(&path).map_err(|e| SecretError::File {
                path: path.display().to_string(),
                message: e.to_string(),
            })?;
            let parsed: serde_json::Value =
                serde_json::from_str(&value).map_err(|e| SecretError::File {
                    path: path.display().to_string(),
                    message: e.to_string(),
                })?;
            if let Some(secret) = parsed
                .get("providers")
                .and_then(|providers| providers.get(provider))
                .and_then(|value| value.as_str())
            {
                return Ok(Self(secret.to_string()));
            }
            return Err(SecretError::MissingEnv(provider.to_string()));
        }
        Ok(Self(reference.to_string()))
    }

    fn from_env(name: &str) -> Result<Self, SecretError> {
        match std::env::var(name) {
            Ok(value) if !value.trim().is_empty() => Ok(Self(value)),
            _ => Err(SecretError::MissingEnv(name.to_string())),
        }
    }

    #[must_use]
    pub fn hint(&self) -> String {
        if self.0.len() <= 8 {
            "****".to_string()
        } else {
            format!("****{}", &self.0[self.0.len() - 4..])
        }
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("***")
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        if raw == "***" || raw.is_empty() {
            return Ok(Self(String::new()));
        }
        Ok(Self(raw))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("environment variable `{0}` is not set (or is empty)")]
    MissingEnv(String),
    #[error("cannot read secret file `{path}`: {message}")]
    File { path: String, message: String },
    #[error("secret file `{0}` is empty")]
    EmptyFile(String),
}

#[must_use]
pub fn auth_store_path() -> std::path::PathBuf {
    if let Ok(home) = std::env::var("PHOENIX_HOME") {
        return std::path::PathBuf::from(home).join("auth.json");
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return std::path::PathBuf::from(appdata)
            .join("phoenix")
            .join("auth.json");
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        return std::path::PathBuf::from(xdg)
            .join("phoenix")
            .join("auth.json");
    }
    if let Ok(home) = std::env::var("HOME") {
        return std::path::PathBuf::from(home)
            .join(".config")
            .join("phoenix")
            .join("auth.json");
    }
    std::path::PathBuf::from("phoenix").join("auth.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_classifier_handles_every_reference_form() {
        assert_eq!(
            classify_reference("env:MY_KEY"),
            SecretReference::Environment("MY_KEY".to_string())
        );
        assert_eq!(
            classify_reference("${MY_KEY}"),
            SecretReference::Environment("MY_KEY".to_string())
        );
        assert_eq!(
            classify_reference("$MY_KEY"),
            SecretReference::Environment("MY_KEY".to_string())
        );
        assert_eq!(
            classify_reference("literal-value"),
            SecretReference::Literal("literal-value".to_string())
        );
    }

    #[test]
    fn canonical_classifier_expands_file_paths() {
        std::env::set_var("PHOENIX_TEST_FILE_DIR", "/tmp/keys");
        let classified = classify_reference("file:${PHOENIX_TEST_FILE_DIR}/store.pass");
        std::env::remove_var("PHOENIX_TEST_FILE_DIR");
        assert_eq!(
            classified,
            SecretReference::File("/tmp/keys/store.pass".to_string())
        );
    }

    #[test]
    fn file_paths_expand_environment_placeholders() {
        let key = "PHOENIX_TEST_EXPAND_VAR";
        std::env::set_var(key, "C:/tmp/operator");
        let expanded = expand_env_placeholders("${PHOENIX_TEST_EXPAND_VAR}/phoenix/store.pass");
        std::env::remove_var(key);
        assert_eq!(expanded, "C:/tmp/operator/phoenix/store.pass");
    }

    #[test]
    fn unset_placeholders_are_left_untouched() {
        let expanded = expand_env_placeholders("${PHOENIX_UNSET_VAR_XYZ}/store.pass");
        assert_eq!(expanded, "${PHOENIX_UNSET_VAR_XYZ}/store.pass");
    }

    #[test]
    fn debug_and_display_never_leak() {
        let secret = Secret::new("sk-super-secret-value");
        assert_eq!(format!("{secret:?}"), "Secret(***)");
        assert_eq!(format!("{secret}"), "***");
        assert!(!format!("{secret:?}").contains("super"));
    }

    #[test]
    fn serialization_is_redacted() {
        let secret = Secret::new("tok_live_123456789");
        let json = serde_json::to_string(&secret).unwrap();
        assert_eq!(json, "\"***\"");
        assert!(!json.contains("123456789"));
    }

    #[test]
    fn placeholder_deserializes_to_empty() {
        let secret: Secret = serde_json::from_str("\"***\"").unwrap();
        assert!(secret.is_empty());
    }

    #[test]
    fn hint_exposes_at_most_four_characters() {
        let secret = Secret::new("abcdefghijklmnop");
        assert_eq!(secret.hint(), "****mnop");
        assert_eq!(Secret::new("short").hint(), "****");
    }

    #[test]
    fn env_reference_resolution() {
        std::env::set_var("PHOENIX_TEST_SECRET_XYZ", "value-from-env");
        let secret = Secret::resolve("env:PHOENIX_TEST_SECRET_XYZ").unwrap();
        assert_eq!(secret.expose(), "value-from-env");
        let secret = Secret::resolve("${PHOENIX_TEST_SECRET_XYZ}").unwrap();
        assert_eq!(secret.expose(), "value-from-env");
    }

    #[test]
    fn missing_env_is_an_error_not_an_empty_secret() {
        let err = Secret::resolve("env:PHOENIX_DEFINITELY_NOT_SET_12345").unwrap_err();
        assert!(matches!(err, SecretError::MissingEnv(_)));
    }

    #[test]
    fn literal_values_pass_through() {
        let secret = Secret::resolve("sk-literal").unwrap();
        assert_eq!(secret.expose(), "sk-literal");
    }

    #[test]
    fn constant_time_equality_accepts_only_identical_credentials() {
        assert!(constant_time_eq(b"operator-token", b"operator-token"));
        assert!(!constant_time_eq(b"operator-token", b"operator-tokeN"));
        assert!(!constant_time_eq(b"operator-token", b"operator"));
        assert!(!constant_time_eq(b"operator-token", b""));
        assert!(constant_time_eq(b"", b""));
        // A long shared prefix must not turn into an early match.
        assert!(!constant_time_eq(
            b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaX",
            b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaY"
        ));
    }
}
