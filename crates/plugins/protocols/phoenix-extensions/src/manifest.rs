//! The extension manifest, version 3.
//!
//! The design decision that makes version 3 different from version 2 is this: **a
//! manifest declares surfaces, not a kind.**
//!
//! An older manifest said `kind = "telegram"` or `kind = "slack"`. That made the
//! taxonomy a list of products, and every new product needed a new kind. A manifest
//! that says "this extension has a tool surface, a channel surface and an auth surface"
//! says something about *shape*, and the shape does not change when a product is added.
//!
//! The second decision is that the **runtime is implementation, never taxonomy**. An
//! extension may be `first_party`, `wasm` or `mcp`. That is how the extension is
//! executed, not what it is. A Slack extension written in Rust and the same extension
//! running as a WASM component have the same manifest shape.
//!
//! The third is that credentials are **declared with an audience and an injection**,
//! so the secret bytes never have to reach the adapter that uses them. The host
//! performs the injection; the extension sees a handle.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::identity::{CredentialName, ExtensionId, VendorId};

/// The manifest version this build understands.
pub const MANIFEST_VERSION: u32 = 3;

/// The most surfaces one extension may declare.
pub const MAX_SURFACES: usize = 64;
/// The most tools one extension may declare.
pub const MAX_TOOLS: usize = 256;
/// The most credentials one extension may declare.
pub const MAX_CREDENTIALS: usize = 32;

/// What kind of surface a declaration is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    /// A callable tool.
    Tool,
    /// A conversation channel: a way in and a way out.
    Channel,
    /// An authentication flow.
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

/// How an extension is executed.
///
/// The runtime is implementation, not identity. It is deliberately *not* part of the
/// surface taxonomy, and a manifest may declare the same surface under any runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    /// Phoenix code, compiled in. The highest trust.
    FirstParty,
    /// A WebAssembly component, executed in the WASM lane.
    Wasm,
    /// A remote MCP server.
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

/// The scheme and host a credential may be sent to.
///
/// The audience is what stops a credential from being sent somewhere it was not
/// issued for. A token issued for `api.telegram.org` is not sent to
/// `evil.example.com`, and the audience is how that is enforced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audience {
    /// The URL scheme, for example `https`.
    pub scheme: String,
    /// The host the credential may be sent to.
    pub host: String,
}

/// How a credential reaches the request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Injection {
    /// The credential is a header, named by `name`.
    Header { name: String },
    /// The credential is substituted into a path segment, named by `parameter`.
    ///
    /// The host performs the substitution, so the secret never reaches the adapter.
    PathPlaceholder { parameter: String },
    /// The credential is a field in the request body, named by `field`.
    BodyCredentials { field: String },
    /// The credential is a query parameter, named by `name`.
    QueryParam { name: String },
    /// The credential is a VAPID authorization header, computed by the host.
    VapidAuthorization,
}

impl Injection {
    /// Whether the injection is performed by the host rather than the extension.
    ///
    /// Every injection is host-performed. The distinction is kept because a future
    /// injection that is *not* host-performed would be a hole, and this is the place
    /// that says so.
    pub fn is_host_performed(&self) -> bool {
        true
    }
}

/// A credential the extension needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialSpec {
    /// The name of the secret.
    pub name: CredentialName,
    /// The credential authority that issues it.
    pub vendor: VendorId,
    /// Where the credential may be sent.
    pub audience: Audience,
    /// How it reaches the request.
    pub injection: Injection,
    /// The scopes the extension needs.
    #[serde(default)]
    pub scopes: Vec<String>,
    /// The path patterns the credential may appear in.
    ///
    /// A credential that is sent to any path of a host is a credential that leaks to
    /// any path of a host. The patterns narrow it.
    #[serde(default)]
    pub path_patterns: Vec<String>,
}

/// A tool the extension provides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDeclaration {
    /// The tool's name, namespaced by the extension.
    pub name: String,
    /// The tool's description, which the model sees.
    pub description: String,
    /// The risk class the tool carries.
    pub risk: String,
}

/// The manifest of an extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    /// The manifest version.
    pub version: u32,
    /// The extension's product identity.
    pub id: ExtensionId,
    /// The extension's own version.
    pub extension_version: String,
    /// How the extension is executed.
    pub runtime: Runtime,
    /// The surfaces the extension provides.
    #[serde(default)]
    pub tools: Vec<ToolDeclaration>,
    /// The channels the extension provides.
    #[serde(default)]
    pub channels: Vec<crate::channel::ChannelSurface>,
    /// The auth surfaces the extension provides.
    #[serde(default)]
    pub auth: Vec<AuthSurface>,
    /// The credentials the extension needs.
    #[serde(default)]
    pub credentials: Vec<CredentialSpec>,
    /// The skills the extension requires.
    #[serde(default)]
    pub required_skills: Vec<String>,
    /// The capabilities the extension asks for.
    #[serde(default)]
    pub requested_permissions: Vec<String>,
}

/// An authentication surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthSurface {
    /// The surface's name.
    pub name: String,
    /// The credential the surface binds.
    pub credential: CredentialName,
    /// The scopes the surface requests.
    #[serde(default)]
    pub scopes: Vec<String>,
}

impl ExtensionManifest {
    /// A manifest with nothing but an identity.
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

    /// The number of surfaces the manifest declares.
    pub fn surface_count(&self) -> usize {
        self.tools.len() + self.channels.len() + self.auth.len()
    }

    /// The credentials the extension needs, by name.
    pub fn credential(&self, name: &str) -> Option<&CredentialSpec> {
        self.credentials
            .iter()
            .find(|spec| spec.name.as_str() == name)
    }
}

/// Why a manifest was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// The manifest is a version this build does not understand.
    UnsupportedVersion { found: u32, expected: u32 },
    /// The manifest declares too many of something.
    TooMany {
        field: &'static str,
        count: usize,
        limit: usize,
    },
    /// The manifest names a credential that no auth surface binds and no credential
    /// spec declares.
    UnknownCredential { name: String },
    /// An auth surface binds a credential the manifest does not declare.
    UnboundCredential { name: String },
    /// Two surfaces share a name.
    DuplicateSurface { name: String },
    /// A credential's audience is incomplete.
    IncompleteAudience { name: String },
    /// A credential declares no path pattern, so it may be sent to any path.
    UnboundedAudience { name: String },
    /// A tool declaration names a risk class that does not exist.
    UnknownRisk { tool: String, risk: String },
    /// A tool name is empty or has whitespace.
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

/// The manifest's admission check.
///
/// The check is **fail-closed** and it is the host's, not the extension's. A manifest
/// that does not satisfy it is not installed, is not loaded, and grants nothing.
///
/// The rules, and why each exists:
///
/// * The version must be one this build understands. A newer manifest may mean
///   something different by the same field.
/// * Every credential an auth surface binds must be declared. A surface that binds an
///   undeclared credential is asking for a secret the host does not know about.
/// * Every credential must declare an audience with a scheme and a host. A credential
///   without an audience is a credential that may be sent anywhere.
/// * Every credential must declare at least one path pattern. A credential scoped to a
///   host but not to a path leaks to every path on that host, and a host can have a
///   path that echoes the token back.
/// * Surface names must be unique, or one surface silently replaces another.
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

    // Surface names are unique across every kind.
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

    // Every auth surface binds a declared credential.
    for auth in &manifest.auth {
        if manifest.credential(auth.credential.as_str()).is_none() {
            return Err(ManifestError::UnboundCredential {
                name: auth.credential.as_str().to_string(),
            });
        }
    }

    // Every credential is bounded.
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
        // A credential scoped to a host but not to a path leaks to every path of it.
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
