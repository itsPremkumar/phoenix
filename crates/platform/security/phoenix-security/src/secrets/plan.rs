use serde::{Deserialize, Serialize};

use crate::secrets::{is_forbidden_segment, MAX_PLAN_TARGETS};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("the plan version {0} is not supported")]
    UnsupportedVersion(u32),
    #[error("the plan protocol version {0} is not supported")]
    UnsupportedProtocol(u32),
    #[error("the plan holds {0} targets; the maximum is {MAX_PLAN_TARGETS}")]
    TooManyTargets(usize),
    #[error("the target type `{0}` is not recognised")]
    UnknownTargetType(String),
    #[error("the target path `{0}` is empty")]
    EmptyPath(String),
    #[error("the target path segment `{0}` is not allowed")]
    ForbiddenSegment(String),
    #[error("the target path segments do not match the target path")]
    SegmentMismatch,
    #[error("the target path `{path}` does not match the shape of a `{kind}` target")]
    PathShape { path: String, kind: String },
    #[error("the target names the provider `{path}` but the provider id is `{provider}`")]
    ProviderMismatch { path: String, provider: String },
    #[error("a `{0}` target needs a provider id")]
    MissingProvider(&'static str),
    #[error("a `dotenv.value` target needs the file it writes into")]
    MissingFile,
    #[error("the reference source `{0}` is not supported")]
    UnknownRefSource(String),
    #[error("the reference id is empty")]
    EmptyRefId,
    #[error("the reference `{0}` does not resolve")]
    UnresolvedRef(String),
    #[error("the file is not a valid plan: {0}")]
    NotAPlan(String),
    #[error("the reference `{0}` resolves to an empty value")]
    EmptyRefValue(String),
    #[error("the provider upsert `{0}` is not a valid provider definition")]
    InvalidProviderUpsert(String),
    #[error("the provider `{0}` is deleted and also written by a target")]
    ProviderDeletedAndWritten(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefSource {
    Env,
    File,
    Inline,
}

impl RefSource {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RefSource::Env => "env",
            RefSource::File => "file",
            RefSource::Inline => "inline",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretRef {
    pub source: RefSource,
    pub id: String,
}

impl SecretRef {
    pub fn env(name: impl Into<String>) -> Self {
        Self {
            source: RefSource::Env,
            id: name.into(),
        }
    }

    pub fn file(path: impl Into<String>) -> Self {
        Self {
            source: RefSource::File,
            id: path.into(),
        }
    }

    pub fn inline(value: impl Into<String>) -> Self {
        Self {
            source: RefSource::Inline,
            id: value.into(),
        }
    }

    #[must_use]
    pub fn describe(&self) -> String {
        match self.source {
            RefSource::Env => format!("env:{}", self.id),
            RefSource::File => format!("file:{}", self.id),
            RefSource::Inline => "inline".to_string(),
        }
    }

    /// Resolve this reference to its value.
    ///
    /// # Errors
    ///
    /// Returns [`PlanError::EmptyRefValue`] when the resolved value is empty
    /// or the reference cannot be read.
    pub fn resolve(&self) -> Result<String, PlanError> {
        let value = match self.source {
            RefSource::Env => std::env::var(&self.id).unwrap_or_default(),
            RefSource::File => std::fs::read_to_string(&self.id).unwrap_or_default(),
            RefSource::Inline => self.id.clone(),
        };
        if value.trim().is_empty() {
            return Err(PlanError::EmptyRefValue(self.describe()));
        }
        Ok(match self.source {
            RefSource::File => value.trim().to_string(),
            _ => value,
        })
    }

    /// # Errors
    ///
    /// Returns the same errors as [`SecretRef::resolve`].
    pub fn check(&self) -> Result<(), PlanError> {
        self.resolve().map(|_| ())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetType {
    #[serde(rename = "auth-store.apiKey")]
    AuthStoreApiKey,
    #[serde(rename = "dotenv.value")]
    DotenvValue,
}

impl TargetType {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            TargetType::AuthStoreApiKey => "auth-store.apiKey",
            TargetType::DotenvValue => "dotenv.value",
        }
    }

    fn accepts_path(self, segments: &[&str]) -> bool {
        match self {
            TargetType::AuthStoreApiKey => matches!(segments, ["providers", _]),
            TargetType::DotenvValue => matches!(segments, ["dotenv", _]),
        }
    }

    fn provider_from_path(self, segments: &[&str]) -> Option<String> {
        match (self, segments) {
            (TargetType::AuthStoreApiKey, [_, provider]) => Some((*provider).to_string()),
            (TargetType::AuthStoreApiKey | TargetType::DotenvValue, _) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTarget {
    #[serde(rename = "type")]
    pub target_type: TargetType,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_segments: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(rename = "ref")]
    pub reference: SecretRef,
}

impl PlanTarget {
    #[must_use]
    pub fn segments(&self) -> Vec<String> {
        match &self.path_segments {
            Some(segments) => segments.clone(),
            None => self
                .path
                .split('.')
                .map(ToString::to_string)
                .collect(),
        }
    }

    /// Check the target's path and provider against its type.
    ///
    /// # Errors
    ///
    /// Returns [`PlanError`] when the path is empty or has an empty or
    /// forbidden segment, the path shape does not fit the target type, or the
    /// provider is missing or mismatched.
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.path.trim().is_empty() {
            return Err(PlanError::EmptyPath(self.path.clone()));
        }
        let segments = self.segments();
        for segment in &segments {
            if segment.trim().is_empty() {
                return Err(PlanError::EmptyPath(self.path.clone()));
            }
            if is_forbidden_segment(segment) {
                return Err(PlanError::ForbiddenSegment(segment.clone()));
            }
        }
        if let Some(declared) = &self.path_segments {
            let normalized: Vec<String> = declared
                .iter()
                .map(|segment| segment.trim().to_string())
                .collect();
            let from_path: Vec<String> = self
                .path
                .split('.')
                .map(|segment| segment.trim().to_string())
                .collect();
            if normalized != from_path {
                return Err(PlanError::SegmentMismatch);
            }
        }
        let borrowed: Vec<&str> = segments.iter().map(String::as_str).collect();
        if !self.target_type.accepts_path(&borrowed) {
            return Err(PlanError::PathShape {
                path: self.path.clone(),
                kind: self.target_type.as_str().to_string(),
            });
        }
        if let Some(provider) = self.target_type.provider_from_path(&borrowed) {
            match self.provider_id.as_deref() {
                Some(declared) if declared != provider => {
                    return Err(PlanError::ProviderMismatch {
                        path: self.path.clone(),
                        provider: declared.to_string(),
                    })
                }
                None => return Err(PlanError::MissingProvider(self.target_type.as_str())),
                _ => {}
            }
        }
        if self.target_type == TargetType::DotenvValue {
            let file = self.file.as_deref().unwrap_or("").trim();
            if file.is_empty() {
                return Err(PlanError::MissingFile);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_protocol_version")]
    pub protocol_version: u32,
    #[serde(default)]
    pub targets: Vec<PlanTarget>,
    #[serde(default)]
    pub provider_upserts: BTreeMap<String, String>,
    #[serde(default)]
    pub provider_deletes: Vec<String>,
}

fn default_version() -> u32 {
    1
}

fn default_protocol_version() -> u32 {
    1
}

use std::collections::BTreeMap;

impl Plan {
    /// Read and parse a plan file.
    ///
    /// # Errors
    ///
    /// Returns [`PlanError::NotAPlan`] when the file cannot be read, exceeds
    /// [`crate::secrets::MAX_PLAN_BYTES`], or is not valid plan JSON.
    pub fn read(path: &std::path::Path) -> Result<Self, PlanError> {
        let metadata = std::fs::metadata(path)
            .map_err(|error| PlanError::NotAPlan(format!("{}: {error}", path.display())))?;
        if usize::try_from(metadata.len()).unwrap_or(usize::MAX) > crate::secrets::MAX_PLAN_BYTES {
            return Err(PlanError::NotAPlan(format!(
                "{} is larger than {} bytes",
                path.display(),
                crate::secrets::MAX_PLAN_BYTES
            )));
        }
        let text = std::fs::read_to_string(path)
            .map_err(|error| PlanError::NotAPlan(format!("{}: {error}", path.display())))?;
        serde_json::from_str(&text).map_err(|error| {
            PlanError::NotAPlan(format!("{} is not a valid plan: {error}", path.display()))
        })
    }

    /// Parse a plan from JSON text.
    ///
    /// # Errors
    ///
    /// Returns [`PlanError::NotAPlan`] when `text` is not valid plan JSON.
    pub fn parse(text: &str) -> Result<Self, PlanError> {
        serde_json::from_str(text)
            .map_err(|error| PlanError::NotAPlan(format!("not a valid plan: {error}")))
    }

    /// Check the plan's version, protocol, target count and every target.
    ///
    /// # Errors
    ///
    /// Returns a [`PlanError`] describing the first unsupported version,
    /// malformed target, conflicting provider operation, or unresolved
    /// reference.
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.version != 1 {
            return Err(PlanError::UnsupportedVersion(self.version));
        }
        if self.protocol_version != 1 {
            return Err(PlanError::UnsupportedProtocol(self.protocol_version));
        }
        if self.targets.len() > MAX_PLAN_TARGETS {
            return Err(PlanError::TooManyTargets(self.targets.len()));
        }
        for provider in self.provider_upserts.keys() {
            if provider != "env" && provider != "file" {
                return Err(PlanError::InvalidProviderUpsert(provider.clone()));
            }
        }
        for target in &self.targets {
            target.validate()?;
            if let Some(provider) = &target.provider_id {
                if self.provider_deletes.contains(provider) {
                    return Err(PlanError::ProviderDeletedAndWritten(provider.clone()));
                }
            }
        }
        for target in &self.targets {
            target.reference.check()?;
        }
        Ok(())
    }

    #[must_use]
    pub fn auth_store_targets(&self) -> Vec<&PlanTarget> {
        self.targets
            .iter()
            .filter(|target| target.target_type == TargetType::AuthStoreApiKey)
            .collect()
    }

    #[must_use]
    pub fn dotenv_targets(&self) -> Vec<&PlanTarget> {
        self.targets
            .iter()
            .filter(|target| target.target_type == TargetType::DotenvValue)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(path: &str, kind: TargetType, reference: SecretRef) -> PlanTarget {
        PlanTarget {
            target_type: kind,
            path: path.to_string(),
            path_segments: None,
            provider_id: match kind {
                TargetType::AuthStoreApiKey => {
                    Some(path.split('.').nth(1).unwrap_or_default().to_string())
                }
                TargetType::DotenvValue => None,
            },
            file: None,
            reference,
        }
    }

    #[test]
    fn a_valid_plan_passes() {
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![target(
                "providers.openai",
                TargetType::AuthStoreApiKey,
                SecretRef::inline("sk-test"),
            )],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        plan.validate().unwrap();
    }

    #[test]
    fn a_forbidden_path_segment_is_refused() {
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![target(
                "providers.__proto__",
                TargetType::AuthStoreApiKey,
                SecretRef::inline("sk-test"),
            )],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        assert!(matches!(
            plan.validate().unwrap_err(),
            PlanError::ForbiddenSegment(_)
        ));
    }

    #[test]
    fn a_provider_mismatch_is_refused() {
        let mut plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![target(
                "providers.openai",
                TargetType::AuthStoreApiKey,
                SecretRef::inline("sk-test"),
            )],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        plan.targets[0].provider_id = Some("anthropic".into());
        assert!(matches!(
            plan.validate().unwrap_err(),
            PlanError::ProviderMismatch { .. }
        ));
    }

    #[test]
    fn a_path_shape_that_does_not_match_the_type_is_refused() {
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![target(
                "providers",
                TargetType::AuthStoreApiKey,
                SecretRef::inline("sk-test"),
            )],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        assert!(matches!(
            plan.validate().unwrap_err(),
            PlanError::PathShape { .. }
        ));
    }

    #[test]
    fn a_declared_segment_must_match_the_path() {
        let mut plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![target(
                "providers.openai",
                TargetType::AuthStoreApiKey,
                SecretRef::inline("sk-test"),
            )],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        plan.targets[0].path_segments = Some(vec!["providers".into(), "other".into()]);
        assert_eq!(plan.validate().unwrap_err(), PlanError::SegmentMismatch);
    }

    #[test]
    fn a_missing_reference_is_refused_before_anything_is_written() {
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![target(
                "providers.openai",
                TargetType::AuthStoreApiKey,
                SecretRef::env("PHOENIX_TEST_MISSING_CREDENTIAL"),
            )],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        assert!(matches!(
            plan.validate().unwrap_err(),
            PlanError::EmptyRefValue(_)
        ));
    }

    #[test]
    fn an_unknown_version_is_refused() {
        let plan = Plan {
            version: 2,
            protocol_version: 1,
            targets: Vec::new(),
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        assert!(matches!(
            plan.validate().unwrap_err(),
            PlanError::UnsupportedVersion(2)
        ));
    }

    #[test]
    fn a_provider_that_is_both_deleted_and_written_is_refused() {
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![target(
                "providers.openai",
                TargetType::AuthStoreApiKey,
                SecretRef::inline("sk-test"),
            )],
            provider_upserts: BTreeMap::new(),
            provider_deletes: vec!["openai".into()],
        };
        assert!(matches!(
            plan.validate().unwrap_err(),
            PlanError::ProviderDeletedAndWritten(_)
        ));
    }

    #[test]
    fn a_plan_round_trips_through_its_json_form() {
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![
                PlanTarget {
                    target_type: TargetType::AuthStoreApiKey,
                    path: "providers.openai".into(),
                    path_segments: Some(vec!["providers".into(), "openai".into()]),
                    provider_id: Some("openai".into()),
                    file: None,
                    reference: SecretRef::env("OPENAI_API_KEY"),
                },
                PlanTarget {
                    target_type: TargetType::DotenvValue,
                    path: "dotenv.OPENAI_API_KEY".into(),
                    path_segments: Some(vec!["dotenv".into(), "OPENAI_API_KEY".into()]),
                    provider_id: None,
                    file: Some(".env".into()),
                    reference: SecretRef::inline("sk-test"),
                },
            ],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        let text = serde_json::to_string_pretty(&plan).unwrap();
        assert!(text.contains("auth-store.apiKey"));
        assert!(text.contains("dotenv.value"));
        assert!(text.contains("\"ref\""));
        let parsed = Plan::parse(&text).unwrap();
        assert_eq!(parsed, plan);
    }

    #[test]
    fn the_file_format_is_the_one_the_documentation_shows() {
        let text = r#"{
          "version": 1,
          "protocolVersion": 1,
          "targets": [
            {
              "type": "auth-store.apiKey",
              "path": "providers.openai",
              "pathSegments": ["providers", "openai"],
              "providerId": "openai",
              "ref": { "source": "env", "id": "OPENAI_API_KEY" }
            }
          ]
        }"#;
        let plan = Plan::parse(text).unwrap();
        assert_eq!(plan.targets.len(), 1);
        assert_eq!(plan.targets[0].target_type, TargetType::AuthStoreApiKey);
        assert_eq!(plan.targets[0].reference.source, RefSource::Env);
        assert_eq!(plan.targets[0].reference.id, "OPENAI_API_KEY");
    }
}
