//! Authentication and authorization for the HTTP API.
//!
//! The service resolves a [`Principal`] from a presented credential and owns the account
//! lifecycle: registration, login, logout, password change and personal access tokens.
//!
//! Credential resolution order (first match wins):
//!
//! 1. `Authorization: Bearer <token>` — a personal access token.
//! 2. The browser session cookie.
//! 3. The configured static `server.api_token` — a service principal.
//!
//! A credential that is presented but invalid is a hard failure. It never silently falls back
//! to a weaker identity.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::http::HeaderMap;
use chrono::{Duration, Utc};
use phoenix_config::Config;
use phoenix_core::{PhoenixError, Result};
use phoenix_security::identity::token::{hash_token, sign, verify};
use phoenix_security::identity::{
    hash_password, PasswordError, Permission, Principal, PrincipalKind, RbacPolicy, Role,
    SessionId, TokenClaims, TokenId, TokenKind, UserId,
};
use phoenix_storage_surrealdb::{IdentityRepository, Store};

/// Key under which the session signing key is stored in the `kv` table.
const SIGNING_KEY_KV: &str = "auth.signing_key";

/// An account created through self-service registration is a viewer until an owner promotes it.
const REGISTERED_ROLES: &[&str] = &["viewer"];

/// Authentication failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("authentication required")]
    NotAuthenticated,
    #[error("invalid email or password")]
    InvalidCredentials,
    #[error("account is disabled")]
    Disabled,
    #[error("email is already registered")]
    EmailTaken,
    #[error("password does not meet the strength policy: {0}")]
    WeakPassword(String),
    #[error("the current password is incorrect")]
    WrongPassword,
    #[error("setup has already been completed")]
    AlreadyInitialized,
    #[error("registration is disabled")]
    RegistrationDisabled,
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("{0}")]
    Storage(String),
}

impl From<AuthError> for PhoenixError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::NotAuthenticated => {
                PhoenixError::PermissionDenied("authentication required".into())
            }
            AuthError::InvalidCredentials => {
                PhoenixError::PermissionDenied("invalid credentials".into())
            }
            AuthError::Disabled => PhoenixError::PermissionDenied("account is disabled".into()),
            AuthError::EmailTaken => PhoenixError::Invalid("email is already registered".into()),
            AuthError::WeakPassword(message) => PhoenixError::Invalid(message),
            AuthError::WrongPassword => {
                PhoenixError::Invalid("the current password is incorrect".into())
            }
            AuthError::AlreadyInitialized => {
                PhoenixError::Invalid("setup has already been completed".into())
            }
            AuthError::RegistrationDisabled => {
                PhoenixError::PermissionDenied("registration is disabled".into())
            }
            AuthError::PermissionDenied(message) => PhoenixError::PermissionDenied(message),
            AuthError::Storage(message) => PhoenixError::Storage(message),
        }
    }
}

/// Resolves principals and manages accounts.
#[derive(Clone)]
pub struct AuthService {
    identity: std::sync::Arc<dyn IdentityRepository>,
    policy: Arc<RbacPolicy>,
    /// The session signing key, loaded from the database on first use.
    signing_key: Arc<tokio::sync::OnceCell<String>>,
    session_ttl: Duration,
    cookie_name: String,
    secure_cookies: bool,
    enabled: bool,
    allow_registration: bool,
    owner_role: String,
    api_token: Option<phoenix_security::Secret>,
}

impl AuthService {
    /// Build the service.
    ///
    /// The session signing key is generated on first use and persisted in the `kv` table, so
    /// sessions survive a restart and the database must be treated as sensitive at rest. It is
    /// loaded lazily so this constructor stays synchronous.
    pub fn new(store: Store, config: &Config) -> Result<Self> {
        Self::with_identity_repository(store.clone(), config, std::sync::Arc::new(store))
    }

    /// Build the auth service with an explicitly selected persistence backend.
    pub fn with_identity_repository(
        _store: Store,
        config: &Config,
        identity: std::sync::Arc<dyn IdentityRepository>,
    ) -> Result<Self> {
        Self::with_repository(config, identity)
    }

    /// Build the auth service using only the selected identity persistence backend.
    pub fn with_repository(
        config: &Config,
        identity: std::sync::Arc<dyn IdentityRepository>,
    ) -> Result<Self> {
        let policy = build_policy(config)?;
        Ok(Self {
            identity,
            policy: Arc::new(policy),
            signing_key: Arc::new(tokio::sync::OnceCell::new()),
            session_ttl: Duration::hours(config.auth.session_ttl_hours.max(1)),
            cookie_name: config.auth.session_cookie.clone(),
            secure_cookies: config.auth.secure_cookies,
            enabled: config.auth.enabled,
            allow_registration: config.auth.allow_registration,
            owner_role: config.auth.owner_role.clone(),
            api_token: config.server.api_token.clone(),
        })
    }

    /// Build a service with an explicit signing key. Used by tests.
    pub fn with_signing_key(
        store: Store,
        config: &Config,
        signing_key: impl Into<String>,
    ) -> Result<Self> {
        Self::with_identity_repository_and_signing_key(
            store.clone(),
            config,
            std::sync::Arc::new(store),
            signing_key,
        )
    }

    /// Build the service with an explicit repository and signing key. Used by tests
    /// and the local SurrealDB integration.
    pub fn with_identity_repository_and_signing_key(
        _store: Store,
        config: &Config,
        identity: std::sync::Arc<dyn IdentityRepository>,
        signing_key: impl Into<String>,
    ) -> Result<Self> {
        Self::with_repository_and_signing_key(config, identity, signing_key)
    }

    /// Build the auth service using only the selected identity persistence backend and a key.
    pub fn with_repository_and_signing_key(
        config: &Config,
        identity: std::sync::Arc<dyn IdentityRepository>,
        signing_key: impl Into<String>,
    ) -> Result<Self> {
        let policy = build_policy(config)?;
        let cell = tokio::sync::OnceCell::new();
        let _ = cell.set(signing_key.into());
        Ok(Self {
            identity,
            policy: Arc::new(policy),
            signing_key: Arc::new(cell),
            session_ttl: Duration::hours(config.auth.session_ttl_hours.max(1)),
            cookie_name: config.auth.session_cookie.clone(),
            secure_cookies: config.auth.secure_cookies,
            enabled: config.auth.enabled,
            allow_registration: config.auth.allow_registration,
            owner_role: config.auth.owner_role.clone(),
            api_token: config.server.api_token.clone(),
        })
    }

    /// The session signing key, loading or creating it on first use.
    async fn signing_key(&self) -> Result<String> {
        let identity = self.identity.clone();
        self.signing_key
            .get_or_try_init(|| async move {
                match identity.kv_get(SIGNING_KEY_KV).await? {
                    Some(existing) => Ok(existing),
                    None => {
                        let generated = phoenix_security::identity::token::generate_signing_key();
                        identity.kv_set(SIGNING_KEY_KV, &generated).await?;
                        Ok(generated)
                    }
                }
            })
            .await
            .cloned()
    }

    /// Whether authentication is enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Identity persistence used by auth and user management routes.
    pub fn identity(&self) -> &std::sync::Arc<dyn IdentityRepository> {
        &self.identity
    }

    /// Whether self-service registration is open.
    pub fn allows_registration(&self) -> bool {
        self.enabled && self.allow_registration
    }

    /// The name of the session cookie.
    pub fn cookie_name(&self) -> &str {
        &self.cookie_name
    }

    /// Whether session cookies carry the `Secure` attribute.
    pub fn secure_cookies(&self) -> bool {
        self.secure_cookies
    }

    /// The compiled authorization policy.
    pub fn policy(&self) -> &RbacPolicy {
        &self.policy
    }

    /// Whether the principal may perform the action on the resource.
    pub fn allows(&self, principal: &Principal, permission: Permission) -> bool {
        self.policy.allows(principal, permission)
    }

    /// Fail unless the principal holds the permission.
    pub fn require(&self, principal: &Principal, permission: Permission) -> Result<()> {
        if self.policy.allows(principal, permission) {
            Ok(())
        } else {
            Err(AuthError::PermissionDenied(format!("missing permission {permission}")).into())
        }
    }

    /// Resolve the principal behind a request.
    ///
    /// Returns the anonymous principal when no credential is presented. A presented but invalid
    /// credential is an error, never a silent fallback to a weaker identity.
    pub async fn resolve(
        &self,
        headers: &HeaderMap,
        cookies: &BTreeMap<String, String>,
    ) -> Result<Principal> {
        if let Some(presented) = bearer_token(headers) {
            return self.resolve_bearer(&presented).await;
        }
        if let Some(token) = cookies.get(&self.cookie_name) {
            return self.resolve_session(token).await;
        }
        // Authentication disabled and no static token configured: the caller is the
        // operator who started this process, which is what "local-first" promises. Any
        // other combination must stay anonymous - a configured service token means the
        // operator asked for protection, and the middleware rejects the request before
        // it reaches a handler.
        if !self.enabled && self.api_token.is_none() {
            return Ok(Principal::local_operator());
        }
        Ok(Principal::anonymous())
    }

    /// Resolve a principal from a bearer credential.
    ///
    /// A personal access token or session token is tried first. The configured static service
    /// token is the fallback, so an existing single-operator deployment keeps working.
    pub async fn resolve_bearer(&self, token: &str) -> Result<Principal> {
        if self.matches_static_token(token) {
            return Ok(Principal::service());
        }
        if token.starts_with("phx1.") {
            // A signed token: the claim kind decides how it is looked up.
            let claims = verify(
                token,
                self.signing_key().await?.as_bytes(),
                phoenix_security::identity::token::now_secs(),
            )?;
            return match claims.kind {
                TokenKind::Session => self.resolve_session(token).await,
                TokenKind::PersonalAccessToken => self.resolve_personal_access_token(token).await,
            };
        }
        // Any other bearer value can only be an opaque personal access token.
        self.resolve_personal_access_token(token).await
    }

    /// Resolve a principal from a personal access token.
    pub async fn resolve_personal_access_token(&self, token: &str) -> Result<Principal> {
        let hash = hash_token(token);
        let row = self
            .identity
            .get_personal_access_token_by_hash(&hash)
            .await?
            .ok_or_else(|| PhoenixError::from(AuthError::InvalidCredentials))?;
        if row.revoked_at.is_some() {
            return Err(AuthError::InvalidCredentials.into());
        }
        if let Some(expires_at) = row.expires_at.as_deref() {
            if expires_at <= Utc::now().to_rfc3339().as_str() {
                return Err(AuthError::InvalidCredentials.into());
            }
        }
        let user = self
            .identity
            .get_user(row.user_id)
            .await?
            .ok_or_else(|| PhoenixError::from(AuthError::InvalidCredentials))?;
        if !user.is_active() {
            return Err(AuthError::Disabled.into());
        }
        self.identity.touch_personal_access_token(row.id).await.ok();
        Ok(Principal {
            id: user.id,
            kind: PrincipalKind::PersonalAccessToken,
            email: Some(user.email.clone()),
            display_name: user.display_name.clone(),
            roles: roles_of(&user.roles),
            scopes: row.scopes.iter().cloned().collect(),
            token_id: Some(row.id),
        })
    }

    /// Whether a presented bearer value matches the configured static service token.
    ///
    /// The comparison is constant time, so a wrong token cannot be distinguished from a
    /// correct one by timing.
    fn matches_static_token(&self, presented: &str) -> bool {
        let Some(configured) = self.api_token.as_ref() else {
            return false;
        };
        let expected = configured.expose().as_bytes();
        let supplied = presented.as_bytes();
        use subtle::ConstantTimeEq;
        expected.len() == supplied.len() && bool::from(expected.ct_eq(supplied))
    }

    /// Resolve a principal from a browser session token.
    pub async fn resolve_session(&self, token: &str) -> Result<Principal> {
        let hash = hash_token(token);
        let session = self
            .identity
            .get_session_by_token_hash(&hash)
            .await?
            .ok_or_else(|| PhoenixError::from(AuthError::InvalidCredentials))?;
        if session.revoked_at.is_some() {
            return Err(AuthError::InvalidCredentials.into());
        }
        if session.expires_at <= Utc::now().to_rfc3339() {
            return Err(AuthError::InvalidCredentials.into());
        }
        let user = self
            .identity
            .get_user(session.user_id)
            .await?
            .ok_or_else(|| PhoenixError::from(AuthError::InvalidCredentials))?;
        if !user.is_active() {
            return Err(AuthError::Disabled.into());
        }
        Ok(Principal {
            id: user.id,
            kind: PrincipalKind::Session,
            email: Some(user.email.clone()),
            display_name: user.display_name.clone(),
            roles: roles_of(&user.roles),
            scopes: BTreeSet::new(),
            token_id: None,
        })
    }

    /// Whether the installation still needs its first account.
    pub async fn needs_setup(&self) -> Result<bool> {
        Ok(self.identity.count_users().await? == 0)
    }

    /// Create the first owner account and claim any pre-identity rows.
    pub async fn initialize(
        &self,
        email: &str,
        password: &str,
        display_name: Option<&str>,
    ) -> Result<UserId> {
        if !self.needs_setup().await? {
            return Err(AuthError::AlreadyInitialized.into());
        }
        let id = UserId::new();
        let hash = hash_password(password)
            .map_err(|error: PasswordError| AuthError::WeakPassword(error.to_string()))?;
        let roles = vec![self.owner_role.clone()];
        self.identity
            .create_user(id, email, display_name, &hash, &roles)
            .await
            .map_err(|error| match error {
                PhoenixError::Invalid(_) => PhoenixError::from(AuthError::EmailTaken),
                other => other,
            })?;
        // Rows that existed before identity are claimed by the first owner so an existing
        // installation is never orphaned.
        self.identity.claim_legacy_rows(id).await?;
        Ok(id)
    }

    /// Register a new account.
    pub async fn register(
        &self,
        email: &str,
        password: &str,
        display_name: Option<&str>,
    ) -> Result<UserId> {
        if !self.allow_registration {
            return Err(AuthError::RegistrationDisabled.into());
        }
        let id = UserId::new();
        let hash = hash_password(password)
            .map_err(|error: PasswordError| AuthError::WeakPassword(error.to_string()))?;
        let roles: Vec<String> = REGISTERED_ROLES
            .iter()
            .map(|role| (*role).to_string())
            .collect();
        self.identity
            .create_user(id, email, display_name, &hash, &roles)
            .await
            .map_err(|error| match error {
                PhoenixError::Invalid(_) => PhoenixError::from(AuthError::EmailTaken),
                other => other,
            })?;
        Ok(id)
    }

    /// Authenticate with an email and password, returning a session token.
    pub async fn login(&self, email: &str, password: &str) -> Result<(String, UserId)> {
        let user = self
            .identity
            .get_user_by_email(email)
            .await?
            .ok_or_else(|| PhoenixError::from(AuthError::InvalidCredentials))?;
        if !phoenix_security::identity::verify_password(&user.password_hash, password) {
            return Err(AuthError::InvalidCredentials.into());
        }
        if !user.is_active() {
            return Err(AuthError::Disabled.into());
        }
        self.identity.touch_user_login(user.id).await?;
        let session = SessionId::new();
        let claims = TokenClaims {
            sub: user.id.to_string(),
            kind: TokenKind::Session,
            iat: phoenix_security::identity::token::now_secs(),
            exp: phoenix_security::identity::token::now_secs() + self.session_ttl.num_seconds(),
            jti: session.to_string(),
            roles: user.roles.clone(),
            scopes: Vec::new(),
        };
        let token = sign(&claims, self.signing_key().await?.as_bytes())?;
        let expires_at = (Utc::now() + self.session_ttl).to_rfc3339();
        self.identity
            .create_session(
                session,
                user.id,
                &hash_token(&token),
                &expires_at,
                None,
                None,
            )
            .await?;
        Ok((token, user.id))
    }

    /// Revoke a session.
    pub async fn logout(&self, token: &str) -> Result<bool> {
        let hash = hash_token(token);
        let Some(session) = self.identity.get_session_by_token_hash(&hash).await? else {
            return Ok(false);
        };
        self.identity.revoke_session(session.id).await
    }

    /// Change a user's password after verifying the current one.
    pub async fn change_password(
        &self,
        principal: &Principal,
        current_password: &str,
        new_password: &str,
    ) -> Result<()> {
        let user =
            self.identity
                .get_user(principal.id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "user",
                    id: principal.id.to_string(),
                })?;
        if !phoenix_security::identity::verify_password(&user.password_hash, current_password) {
            return Err(AuthError::WrongPassword.into());
        }
        let hash = hash_password(new_password)
            .map_err(|error: PasswordError| AuthError::WeakPassword(error.to_string()))?;
        self.identity.set_user_password(user.id, &hash).await?;
        // Every other session is invalidated: a password change must end other sessions.
        self.identity.revoke_user_sessions(user.id).await?;
        Ok(())
    }

    /// Issue a personal access token, returning the plaintext exactly once.
    pub async fn create_personal_access_token(
        &self,
        principal: &Principal,
        name: &str,
        scopes: &[String],
        expires_in_days: Option<i64>,
    ) -> Result<(String, TokenId)> {
        let id = TokenId::new();
        let claims = TokenClaims {
            sub: principal.id.to_string(),
            kind: TokenKind::PersonalAccessToken,
            iat: phoenix_security::identity::token::now_secs(),
            exp: phoenix_security::identity::token::now_secs()
                + expires_in_days.unwrap_or(365).max(1) * 24 * 60 * 60,
            jti: id.to_string(),
            roles: Vec::new(),
            scopes: scopes.to_vec(),
        };
        let token = sign(&claims, self.signing_key().await?.as_bytes())?;
        let expires_at =
            expires_in_days.map(|days| (Utc::now() + Duration::days(days.max(1))).to_rfc3339());
        self.identity
            .create_personal_access_token(
                id,
                principal.id,
                name,
                &hash_token(&token),
                scopes,
                expires_at.as_deref(),
            )
            .await?;
        Ok((token, id))
    }
}

pub fn build_policy(config: &Config) -> Result<RbacPolicy> {
    if config.auth.roles.is_empty() {
        return Ok(RbacPolicy::default_policy());
    }
    RbacPolicy::from_config(&config.auth.roles)
        .map_err(|error| PhoenixError::Config(error.to_string()))
}

fn roles_of(roles: &[String]) -> BTreeSet<Role> {
    roles
        .iter()
        .filter_map(|role| role.parse::<Role>().ok())
        .collect()
}

pub(crate) fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_security::identity::Resource;
    use tempfile::tempdir;

    async fn service(allow_registration: bool) -> (AuthService, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("auth.db")).unwrap();
        let mut config = Config::default();
        config.auth.enabled = true;
        config.auth.allow_registration = allow_registration;
        config.auth.secure_cookies = false;
        let service = AuthService::with_signing_key(store, &config, "test-signing-key").unwrap();
        (service, dir)
    }

    #[tokio::test]
    async fn setup_state_transitions_from_uninitialized() {
        let (service, _dir) = service(false).await;
        assert!(service.needs_setup().await.unwrap());
        service
            .initialize("owner@example.com", "correct horse battery", Some("Owner"))
            .await
            .unwrap();
        assert!(!service.needs_setup().await.unwrap());
        // A second initialize is rejected.
        assert!(service
            .initialize("other@example.com", "correct horse battery", None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn login_returns_a_usable_session_token() {
        let (service, _dir) = service(false).await;
        service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();

        let (token, user_id) = service
            .login("owner@example.com", "correct horse battery")
            .await
            .unwrap();
        let principal = service.resolve_session(&token).await.unwrap();
        assert_eq!(principal.id, user_id);
        assert_eq!(principal.kind, PrincipalKind::Session);
        assert!(principal.has_role(Role::Owner));
    }

    #[tokio::test]
    async fn login_rejects_a_wrong_password() {
        let (service, _dir) = service(false).await;
        service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        assert!(service
            .login("owner@example.com", "wrong password here")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn registration_is_disabled_by_default() {
        let (service, _dir) = service(false).await;
        assert!(service
            .register("new@example.com", "correct horse battery", None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn registered_account_is_a_viewer_until_promoted() {
        let (service, _dir) = service(true).await;
        service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let id = service
            .register("new@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let user = service.identity().get_user(id).await.unwrap().unwrap();
        assert_eq!(user.roles, vec!["viewer".to_string()]);
    }

    #[tokio::test]
    async fn personal_access_token_resolves_to_its_owner() {
        let (service, _dir) = service(false).await;
        let owner = service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let principal = Principal {
            id: owner,
            kind: PrincipalKind::Session,
            email: Some("owner@example.com".into()),
            display_name: None,
            roles: BTreeSet::from([Role::Owner]),
            scopes: BTreeSet::new(),
            token_id: None,
        };

        let (token, _) = service
            .create_personal_access_token(&principal, "ci", &["threads:read".into()], None)
            .await
            .unwrap();
        let resolved = service.resolve_bearer(&token).await.unwrap();
        assert_eq!(resolved.id, owner);
        assert_eq!(resolved.kind, PrincipalKind::PersonalAccessToken);
        // The scope narrows what the token may do.
        assert!(service.allows(
            &resolved,
            Permission::new(Resource::Threads, phoenix_security::identity::Action::Read)
        ));
        assert!(!service.allows(
            &resolved,
            Permission::new(Resource::Tasks, phoenix_security::identity::Action::Execute)
        ));
    }

    #[tokio::test]
    async fn revoked_token_no_longer_resolves() {
        let (service, _dir) = service(false).await;
        let owner = service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let principal = Principal {
            id: owner,
            kind: PrincipalKind::Session,
            email: Some("owner@example.com".into()),
            display_name: None,
            roles: BTreeSet::from([Role::Owner]),
            scopes: BTreeSet::new(),
            token_id: None,
        };
        let (token, id) = service
            .create_personal_access_token(&principal, "ci", &[], None)
            .await
            .unwrap();
        assert!(service.resolve_bearer(&token).await.is_ok());
        service
            .identity()
            .revoke_personal_access_token(id, owner)
            .await
            .unwrap();
        assert!(service.resolve_bearer(&token).await.is_err());
    }

    #[tokio::test]
    async fn logout_revokes_the_session() {
        let (service, _dir) = service(false).await;
        service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let (token, _) = service
            .login("owner@example.com", "correct horse battery")
            .await
            .unwrap();
        assert!(service.logout(&token).await.unwrap());
        assert!(service.resolve_session(&token).await.is_err());
    }

    #[tokio::test]
    async fn password_change_requires_the_current_password() {
        let (service, _dir) = service(false).await;
        let owner = service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let principal = Principal {
            id: owner,
            kind: PrincipalKind::Session,
            email: Some("owner@example.com".into()),
            display_name: None,
            roles: BTreeSet::from([Role::Owner]),
            scopes: BTreeSet::new(),
            token_id: None,
        };
        assert!(service
            .change_password(&principal, "not the password", "another good password")
            .await
            .is_err());
        service
            .change_password(&principal, "correct horse battery", "another good password")
            .await
            .unwrap();
        assert!(service
            .login("owner@example.com", "another good password")
            .await
            .is_ok());
    }
}
