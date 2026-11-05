//! Canonical Identity and External Identity Mapping.
//!
//! Maps disparate external IDs (Feishu open_id, GitHub username, Slack user_id)
//! into canonical Phoenix user and workspace identities.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// External platform kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformKind {
    GitHub,
    GitLab,
    Feishu,
    Slack,
    Discord,
    MicrosoftTeams,
    Email,
    Calendar,
    Linear,
    Jira,
    Notion,
    GoogleDrive,
    LocalFiles,
    PhoenixChat,
    McpResource,
}

impl PlatformKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::GitLab => "gitlab",
            Self::Feishu => "feishu",
            Self::Slack => "slack",
            Self::Discord => "discord",
            Self::MicrosoftTeams => "ms_teams",
            Self::Email => "email",
            Self::Calendar => "calendar",
            Self::Linear => "linear",
            Self::Jira => "jira",
            Self::Notion => "notion",
            Self::GoogleDrive => "google_drive",
            Self::LocalFiles => "local_files",
            Self::PhoenixChat => "phoenix_chat",
            Self::McpResource => "mcp_resource",
        }
    }
}

/// A mapping from a third-party platform identity to a canonical Phoenix identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalIdentityMapping {
    pub platform: PlatformKind,
    pub external_id: String,
    pub external_username: Option<String>,
    pub external_email: Option<String>,
    pub canonical_user_id: String,
    pub workspace_id: String,
    pub verified: bool,
    pub linked_at: DateTime<Utc>,
}

/// A canonical Phoenix identity profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanonicalUser {
    pub user_id: String,
    pub display_name: String,
    pub primary_email: Option<String>,
    pub default_workspace: String,
    pub roles: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Thread-safe in-memory Identity Resolver with external mappings.
#[derive(Debug, Clone)]
pub struct IdentityResolver {
    users: Arc<RwLock<HashMap<String, CanonicalUser>>>,
    // key: (platform, external_id) -> canonical_user_id
    mappings: Arc<RwLock<HashMap<(PlatformKind, String), String>>>,
}

impl Default for IdentityResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityResolver {
    pub fn new() -> Self {
        Self {
            users: Arc::new(RwLock::new(HashMap::new())),
            mappings: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Registers a canonical user.
    pub async fn register_user(&self, user: CanonicalUser) {
        let mut users = self.users.write().await;
        users.insert(user.user_id.clone(), user);
    }

    /// Maps an external identity to a canonical user.
    pub async fn link_external_identity(
        &self,
        platform: PlatformKind,
        external_id: &str,
        canonical_user_id: &str,
    ) -> Result<(), String> {
        let users = self.users.read().await;
        if !users.contains_key(canonical_user_id) {
            return Err(format!("Canonical user {canonical_user_id} does not exist"));
        }
        drop(users);

        let mut mappings = self.mappings.write().await;
        mappings.insert(
            (platform, external_id.to_string()),
            canonical_user_id.to_string(),
        );
        Ok(())
    }

    /// Resolves an external identity to a canonical Phoenix user ID.
    pub async fn resolve(
        &self,
        platform: PlatformKind,
        external_id: &str,
    ) -> Option<CanonicalUser> {
        let mappings = self.mappings.read().await;
        let canonical_id = mappings.get(&(platform, external_id.to_string()))?.clone();
        drop(mappings);

        let users = self.users.read().await;
        users.get(&canonical_id).cloned()
    }

    /// Resolves or automatically maps an entity based on username/email heuristic.
    pub async fn resolve_or_create(
        &self,
        platform: PlatformKind,
        external_id: &str,
        display_name: &str,
        workspace_id: &str,
    ) -> CanonicalUser {
        if let Some(user) = self.resolve(platform, external_id).await {
            return user;
        }

        let canonical_id = format!("user_{}", uuid::Uuid::now_v7());
        let new_user = CanonicalUser {
            user_id: canonical_id.clone(),
            display_name: display_name.to_string(),
            primary_email: None,
            default_workspace: workspace_id.to_string(),
            roles: vec!["member".to_string()],
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };

        self.register_user(new_user.clone()).await;
        let _ = self
            .link_external_identity(platform, external_id, &canonical_id)
            .await;
        new_user
    }
}
