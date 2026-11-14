//! User identities, sessions, personal access tokens, and repository contract.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_security::identity::{SessionId, TokenId, UserId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub id: UserId,
    pub email: String,
    pub display_name: Option<String>,
    pub password_hash: String,
    pub roles: Vec<String>,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_login_at: Option<String>,
}

impl UserRow {
    pub fn is_active(&self) -> bool {
        self.status == "active"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub id: SessionId,
    pub user_id: UserId,
    pub token_hash: String,
    pub created_at: String,
    pub expires_at: String,
    pub revoked_at: Option<String>,
    pub user_agent: Option<String>,
    pub ip: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalAccessTokenRow {
    pub id: TokenId,
    pub user_id: UserId,
    pub name: String,
    pub token_hash: String,
    pub scopes: Vec<String>,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalAccessTokenSummary {
    pub id: TokenId,
    pub name: String,
    pub scopes: Vec<String>,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
}

#[async_trait]
pub trait IdentityRepository: Send + Sync {
    async fn create_user(
        &self,
        id: UserId,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        roles: &[String],
    ) -> Result<()>;
    async fn get_user(&self, id: UserId) -> Result<Option<UserRow>>;
    async fn get_user_by_email(&self, email: &str) -> Result<Option<UserRow>>;
    async fn count_users(&self) -> Result<usize>;
    async fn list_users(&self) -> Result<Vec<UserRow>>;
    async fn set_user_password(&self, id: UserId, password_hash: &str) -> Result<()>;
    async fn set_user_roles(&self, id: UserId, roles: &[String]) -> Result<()>;
    async fn set_user_status(&self, id: UserId, status: &str) -> Result<()>;
    async fn set_user_display_name(&self, id: UserId, display_name: Option<&str>) -> Result<()>;
    async fn touch_user_login(&self, id: UserId) -> Result<()>;
    async fn create_session(
        &self,
        id: SessionId,
        user_id: UserId,
        token_hash: &str,
        expires_at: &str,
        user_agent: Option<&str>,
        ip: Option<&str>,
    ) -> Result<()>;
    async fn get_session_by_token_hash(&self, token_hash: &str) -> Result<Option<SessionRow>>;
    async fn revoke_session(&self, id: SessionId) -> Result<bool>;
    async fn revoke_user_sessions(&self, user_id: UserId) -> Result<usize>;
    async fn purge_expired_sessions(&self, before: &str) -> Result<usize>;
    async fn create_personal_access_token(
        &self,
        id: TokenId,
        user_id: UserId,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<&str>,
    ) -> Result<()>;
    async fn get_personal_access_token_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<PersonalAccessTokenRow>>;
    async fn touch_personal_access_token(&self, id: TokenId) -> Result<()>;
    async fn list_personal_access_tokens(
        &self,
        user_id: UserId,
    ) -> Result<Vec<PersonalAccessTokenSummary>>;
    async fn revoke_personal_access_token(&self, id: TokenId, user_id: UserId) -> Result<bool>;
    async fn kv_get(&self, key: &str) -> Result<Option<String>>;
    async fn kv_set(&self, key: &str, value: &str) -> Result<()>;
    /// Remove one key/value row. Returns whether a row was deleted.
    async fn kv_del(&self, key: &str) -> Result<bool>;
    async fn claim_legacy_rows(&self, owner: UserId) -> Result<Vec<(crate::OwnedResource, usize)>>;
}
