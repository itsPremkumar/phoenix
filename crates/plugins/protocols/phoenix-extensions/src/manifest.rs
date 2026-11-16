use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::identity::{CredentialName, ExtensionId, VendorId};

pub const MANIFEST_VERSION: u32 = 3;

pub const MAX_SURFACES: usize = 64;
pub const MAX_TOOLS: usize = 256;
pub const MAX_CREDENTIALS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    Tool,
    Channel,
    Auth,
}

impl SurfaceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            SurfaceKind::Tool => "tool",
            SurfaceKind::Channel => "channel",
            SurfaceKind::Auth => "auth",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    FirstParty,
    Wasm,
    Mcp,
}

impl Runtime {
    pub fn as_str(&self) -> &'static str {
        match self {
            Runtime::FirstParty => "first_party",
            Runtime::Wasm => "wasm",
            Runtime::Mcp => "mcp",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audience {
    pub scheme: String,
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Injection {
    Header { name: String },
    PathPlaceholder { parameter: String },
    BodyCredentials { field: String },
    QueryParam { name: String },
    VapidAuthorization,
}

impl Injection {
    pub fn is_host_performed(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialSpec {
    pub name: CredentialName,
    pub vendor: VendorId,
    pub audience: Audience,
    pub injection: Injection,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub path_patterns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDeclaration {
    pub name: String,
    pub description: String,
    pub risk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub version: u32,
    pub id: ExtensionId,
    pub extension_version: String,
    pub runtime: Runtime,
    #[serde(default)]
    pub tools: Vec<ToolDeclaration>,
    #[serde(default)]
    pub channels: Vec<crate::channel::ChannelSurface>,
    #[serde(default)]
    pub auth: Vec<AuthSurface>,
    #[serde(default)]
    pub credentials: Vec<CredentialSpec>,
    #[serde(default)]
    pub required_skills: Vec<String>,
    #[serde(default)]
    pub requested_permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthSurface {
    pub name: String,
    pub credential: CredentialName,
    #[serde(default)]
    pub scopes: Vec<String>,
}

impl ExtensionManifest {
    pub fn new(id: ExtensionId, runtime: Runtime) -> Self {
        Self {
            version: MANIFEST_VERSION,
            id,
            extension_version: "0.1.0".to_string(),
            runtime,
            tools: Vec::new(),
            channels: Vec::new(),
            auth: Vec::new(),
            credentials: Vec::new(),
            required_skills: Vec::new(),
            requested_permissions: Vec::new(),
        }
    }

    pub fn surface_count(&self) -> usize {
        self.tools.len() + self.channels.len() + self.auth.len()
    }

    pub fn credential(&self, name: &str) -> Option<&CredentialSpec> {
        self.credentials
            .iter()
            .find(|spec| spec.name.as_str() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    UnsupportedVersion { found: u32, expected: u32 },
    TooMany {
        field: &'static str,
        count: usize,
        limit: usize,
    },
    UnknownCredential { name: String },
    UnboundCredential { name: String },
    DuplicateSurface { name: String },
    IncompleteAudience { name: String },
    UnboundedAudience { name: String },
    UnknownRisk { tool: String, risk: String },
    MalformedToolName { name: String },
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::UnsupportedVersion { found, expected } => write!(
                formatter,
                "the manifest is version {found}, and this build understands {expected}"
            ),
            ManifestError::TooMany {
                field,
                count,
                limit,
            } => write!(
                formatter,
                "the manifest declares {count} {field}, and the limit is {limit}"
            ),
            ManifestError::UnknownCredential { name } => {
                write!(
                    formatter,
                    "the manifest names the unknown credential `{name}`"
                )
            }
            ManifestError::UnboundCredential { name } => write!(
                formatter,
                "an auth surface binds `{name}`, which the manifest does not declare"
            ),
            ManifestError::DuplicateSurface { name } => {
                write!(formatter, "two surfaces share the name `{name}`")
            }
            ManifestError::IncompleteAudience { name } => write!(
                formatter,
                "the credential `{name}` has an incomplete audience"
            ),
            ManifestError::UnboundedAudience { name } => write!(
                formatter,
                "the credential `{name}` declares no path pattern, so it may be sent to \
                 any path of its host"
            ),
            ManifestError::UnknownRisk { tool, risk } => {
                write!(
                    formatter,
                    "the tool `{tool}` names the unknown risk class `{risk}`"
                )
            }
            ManifestError::MalformedToolName { name } => {
                write!(formatter, "`{name}` is not a usable tool name")
            }
        }
    }
}

impl std::error::Error for ManifestError {}

pub fn admit(manifest: &ExtensionManifest) -> Result<(), ManifestError> {
    if manifest.version != MANIFEST_VERSION {
        return Err(ManifestError::UnsupportedVersion {
            found: manifest.version,
            expected: MANIFEST_VERSION,
        });
    }
    if manifest.surface_count() > MAX_SURFACES {
        return Err(ManifestError::TooMany {
            field: "surfaces",
            count: manifest.surface_count(),
            limit: MAX_SURFACES,
        });
    }
    if manifest.tools.len() > MAX_TOOLS {
        return Err(ManifestError::TooMany {
            field: "tools",
            count: manifest.tools.len(),
            limit: MAX_TOOLS,
        });
    }
    if manifest.credentials.len() > MAX_CREDENTIALS {
        return Err(ManifestError::TooMany {
            field: "credentials",
            count: manifest.credentials.len(),
            limit: MAX_CREDENTIALS,
        });
    }

    let mut names: BTreeMap<&str, ()> = BTreeMap::new();
    for tool in &manifest.tools {
        if tool.name.trim().is_empty() || tool.name.chars().any(char::is_whitespace) {
            return Err(ManifestError::MalformedToolName {
                name: tool.name.clone(),
            });
        }
        if names.insert(tool.name.as_str(), ()).is_some() {
            return Err(ManifestError::DuplicateSurface {
                name: tool.name.clone(),
            });
        }
        if phoenix_core::RiskLevel::parse(&tool.risk).is_none() {
            return Err(ManifestError::UnknownRisk {
                tool: tool.name.clone(),
                risk: tool.risk.clone(),
            });
        }
    }
    for channel in &manifest.channels {
        if names.insert(channel.name.as_str(), ()).is_some() {
            return Err(ManifestError::DuplicateSurface {
                name: channel.name.clone(),
            });
        }
    }
    for auth in &manifest.auth {
        if names.insert(auth.name.as_str(), ()).is_some() {
            return Err(ManifestError::DuplicateSurface {
                name: auth.name.clone(),
            });
        }
    }

    for auth in &manifest.auth {
        if manifest.credential(auth.credential.as_str()).is_none() {
            return Err(ManifestError::UnboundCredential {
                name: auth.credential.as_str().to_string(),
            });
        }
    }

    for credential in &manifest.credentials {
        let name = credential.name.as_str().to_string();
        if credential.audience.scheme.trim().is_empty()
            || credential.audience.host.trim().is_empty()
        {
            return Err(ManifestError::IncompleteAudience { name });
        }
        if credential.path_patterns.is_empty() {
            return Err(ManifestError::UnboundedAudience { name });
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::ChannelSurface;

    fn manifest() -> ExtensionManifest {
        let mut manifest =
            ExtensionManifest::new(ExtensionId::new("telegram"), Runtime::FirstParty);
        manifest.tools.push(ToolDeclaration {
            name: "telegram.send".to_string(),
            description: "Send a message".to_string(),
            risk: "external".to_string(),
        });
        manifest.credentials.push(CredentialSpec {
            name: CredentialName::new("telegram_bot_token"),
            vendor: VendorId::new("telegram"),
            audience: Audience {
                scheme: "https".to_string(),
                host: "api.telegram.org".to_string(),
            },
            injection: Injection::PathPlaceholder {
                parameter: "token".to_string(),
            },
            scopes: Vec::new(),
            path_patterns: vec!["/bot{token}/*".to_string()],
        });
        manifest
    }

    #[test]
    fn a_well_formed_manifest_is_admitted() {
        assert!(admit(&manifest()).is_ok());
    }

    #[test]
    fn an_unknown_manifest_version_is_refused() {
        let mut manifest = manifest();
        manifest.version = 2;
        assert!(matches!(
            admit(&manifest),
            Err(ManifestError::UnsupportedVersion { found: 2, .. })
        ));
    }

    #[test]
    fn an_auth_surface_that_binds_an_undeclared_credential_is_refused() {
        let mut manifest = manifest();
        manifest.auth.push(AuthSurface {
            name: "telegram.login".to_string(),
            credential: CredentialName::new("telegram_session"),
            scopes: Vec::new(),
        });
        assert!(matches!(
            admit(&manifest),
            Err(ManifestError::UnboundCredential { .. })
        ));
    }

    #[test]
    fn a_credential_without_an_audience_is_refused() {
        let mut manifest = manifest();
        manifest.credentials[0].audience.host = String::new();
        assert!(matches!(
            admit(&manifest),
            Err(ManifestError::IncompleteAudience { .. })
        ));
    }

    #[test]
    fn a_credential_without_a_path_pattern_is_refused() {
        let mut manifest = manifest();
        manifest.credentials[0].path_patterns.clear();
        assert!(matches!(
            admit(&manifest),
            Err(ManifestError::UnboundedAudience { .. })
        ));
    }

    #[test]
    fn two_surfaces_with_the_same_name_are_refused() {
        let mut manifest = manifest();
        manifest.channels.push(ChannelSurface::new("telegram.send"));
        assert!(matches!(
            admit(&manifest),
            Err(ManifestError::DuplicateSurface { .. })
        ));
    }

    #[test]
    fn a_tool_with_an_unknown_risk_class_is_refused() {
        let mut manifest = manifest();
        manifest.tools[0].risk = "sort-of-dangerous".to_string();
        assert!(matches!(
            admit(&manifest),
            Err(ManifestError::UnknownRisk { .. })
        ));
    }

    #[test]
    fn a_manifest_may_declare_several_surfaces_of_different_kinds() {
        let mut manifest = manifest();
        manifest
            .channels
            .push(ChannelSurface::new("telegram.channel"));
        manifest.auth.push(AuthSurface {
            name: "telegram.login".to_string(),
            credential: CredentialName::new("telegram_bot_token"),
            scopes: Vec::new(),
        });
        assert!(admit(&manifest).is_ok());
    }
}
