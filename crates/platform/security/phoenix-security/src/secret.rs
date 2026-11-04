//! Credential handling.
//!
//! Secrets never implement `Display`, never appear in `Debug` output, and serialise as a fixed
//! placeholder. The only way to read the value is an explicit `expose()` call at the point of
//! use (an HTTP header), which makes credential leaks in logs a deliberate act rather than an
//! accident.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A string that must not be printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Read the secret. Call sites should be limited to constructing auth headers.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Resolve a configuration reference.
    ///
    /// Supported forms:
    /// - `env:NAME` or `$NAME` or `${NAME}` — read the environment variable, error if unset
    /// - `file:/path/to/secret` — read a file and trim trailing whitespace
    /// - `phoenix-auth:PROVIDER` — read a credential stored by `phoenix login`
    /// - anything else — treated as a literal value
    pub fn resolve(reference: &str) -> Result<Self, SecretError> {
        let reference = reference.trim();
        if let Some(name) = reference.strip_prefix("env:") {
            return Self::from_env(name);
        }
        if let Some(name) = reference
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
        {
            return Self::from_env(name);
        }
        if let Some(name) = reference.strip_prefix('$') {
            return Self::from_env(name);
        }
        if let Some(path) = reference.strip_prefix("file:") {
            let value = std::fs::read_to_string(path).map_err(|e| SecretError::File {
                path: path.to_string(),
                message: e.to_string(),
            })?;
            return Ok(Self(value.trim().to_string()));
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

    /// A masked hint safe for diagnostics: never more than 4 trailing characters.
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

impl Default for Secret {
    fn default() -> Self {
        Self(String::new())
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
        // Deserialising a placeholder must not resurrect a fake credential.
        let raw = String::deserialize(deserializer)?;
        if raw == "***" || raw.is_empty() {
            return Ok(Self(String::new()));
        }
        Ok(Self(raw))
    }
}

/// Errors raised while resolving a credential reference.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("environment variable `{0}` is not set (or is empty)")]
    MissingEnv(String),
    #[error("cannot read secret file `{path}`: {message}")]
    File { path: String, message: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_display_never_leak() {
        let secret = Secret::new("sk-super-secret-value");
        assert_eq!(format!("{:?}", secret), "Secret(***)");
        assert_eq!(format!("{}", secret), "***");
        assert!(!format!("{:?}", secret).contains("super"));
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
}

/// Where `phoenix login` stores credentials. Mirrors `phoenix-sandbox::phoenix_home()` without
/// taking a dependency on that crate.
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
