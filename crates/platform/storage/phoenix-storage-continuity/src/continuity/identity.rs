use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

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

#[derive(Debug, Clone)]
pub struct IdentityResolver {
    users: Arc<RwLock<HashMap<String, CanonicalUser>>>,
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

    pub async fn register_user(&self, user: CanonicalUser) {
        let mut users = self.users.write().await;
        users.insert(user.user_id.clone(), user);
    }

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
        self.link_created_user(platform, external_id, &canonical_id)
            .await;
        new_user
    }

    /// Links a user that [`Self::register_user`] just stored to its external
    /// identity.
    ///
    /// The link cannot fail once the same user id is registered, so this
    /// failure branch is defensive; it is still reported instead of being
    /// discarded. It is deliberately not propagated: [`Self::resolve_or_create`]
    /// returns the created user to an HTTP handler that has no error contract
    /// for it, and the failure would only be reachable through a broken
    /// invariant.
    async fn link_created_user(
        &self,
        platform: PlatformKind,
        external_id: &str,
        canonical_user_id: &str,
    ) {
        if let Err(error) = self
            .link_external_identity(platform, external_id, canonical_user_id)
            .await
        {
            tracing::warn!(
                platform = platform.as_str(),
                external_id,
                canonical_user_id,
                %error,
                "a created canonical user could not be linked to its external identity"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::fmt::MakeWriter;

    /// A [`MakeWriter`] that keeps every formatted event in memory so the test
    /// can assert on what was reported.
    #[derive(Clone, Default)]
    struct CapturedOutput(Arc<Mutex<Vec<u8>>>);

    impl CapturedOutput {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().expect("capture buffer").clone())
                .expect("formatted tracing output is UTF-8")
        }
    }

    impl Write for CapturedOutput {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .expect("capture buffer")
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl MakeWriter<'_> for CapturedOutput {
        type Writer = Self;

        fn make_writer(&self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn identity_link_failures_are_not_discarded() {
        let resolver = IdentityResolver::new();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("current-thread test runtime");
        let output = CapturedOutput::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_writer(output.clone())
            .without_time()
            .finish();
        let guard = tracing::subscriber::set_default(subscriber);

        // The user is deliberately not registered, so the link fails. This is
        // the same branch `resolve_or_create` takes if linking a just-created
        // user ever fails: the failure must be reported, not dropped.
        runtime.block_on(resolver.link_created_user(
            PlatformKind::GitHub,
            "external-42",
            "user_never_registered",
        ));
        drop(guard);

        let text = output.text();
        for expected in [
            "WARN",
            "could not be linked",
            "platform",
            "github",
            "external_id",
            "external-42",
            "canonical_user_id",
            "user_never_registered",
            "does not exist",
        ] {
            assert!(text.contains(expected), "missing `{expected}` in:\n{text}");
        }
    }
}
