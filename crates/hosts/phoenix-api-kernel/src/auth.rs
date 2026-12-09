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

const SIGNING_KEY_KV: &str = "auth.signing_key";

const REGISTERED_ROLES: &[&str] = &["viewer"];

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

#[derive(Clone)]
pub struct AuthService {
    identity: std::sync::Arc<dyn IdentityRepository>,
    policy: Arc<RbacPolicy>,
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
    pub fn new(store: Store, config: &Config) -> Result<Self> {
        Self::with_identity_repository(store.clone(), config, std::sync::Arc::new(store))
    }

    pub fn with_identity_repository(
        _store: Store,
        config: &Config,
        identity: std::sync::Arc<dyn IdentityRepository>,
    ) -> Result<Self> {
        Self::with_repository(config, identity)
    }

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

    pub fn with_identity_repository_and_signing_key(
        _store: Store,
        config: &Config,
        identity: std::sync::Arc<dyn IdentityRepository>,
        signing_key: impl Into<String>,
    ) -> Result<Self> {
        Self::with_repository_and_signing_key(config, identity, signing_key)
    }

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

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn identity(&self) -> &std::sync::Arc<dyn IdentityRepository> {
        &self.identity
    }

    pub fn allows_registration(&self) -> bool {
        self.enabled && self.allow_registration
    }

    pub fn cookie_name(&self) -> &str {
        &self.cookie_name
    }

    pub fn secure_cookies(&self) -> bool {
        self.secure_cookies
    }

    pub fn policy(&self) -> &RbacPolicy {
        &self.policy
    }

    pub fn allows(&self, principal: &Principal, permission: Permission) -> bool {
        self.policy.allows(principal, permission)
    }

    pub fn require(&self, principal: &Principal, permission: Permission) -> Result<()> {
        if self.policy.allows(principal, permission) {
            Ok(())
        } else {
            Err(AuthError::PermissionDenied(format!("missing permission {permission}")).into())
        }
    }

    /// Resolve the caller's principal from a bearer credential or session
    /// cookie.
    ///
    /// Policy: with no API token configured and auth disabled, a caller that
    /// presents no credential is the local operator. Configuring
    /// `server.api_token` removes that fallback - the token is then mandatory
    /// for every caller, loopback included; the loopback listener is not an
    /// authentication bypass.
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
        if !self.enabled && self.api_token.is_none() {
            return Ok(Principal::local_operator());
        }
        Ok(Principal::anonymous())
    }

    pub async fn resolve_bearer(&self, token: &str) -> Result<Principal> {
        if self.matches_static_token(token) {
            return Ok(Principal::service());
        }
        if token.starts_with("phx1.") {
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
        self.resolve_personal_access_token(token).await
    }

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

    fn matches_static_token(&self, presented: &str) -> bool {
        let Some(configured) = self.api_token.as_ref() else {
            return false;
        };
        phoenix_security::secret::constant_time_eq(
            configured.expose().as_bytes(),
            presented.as_bytes(),
        )
    }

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

    pub async fn needs_setup(&self) -> Result<bool> {
        Ok(self.identity.count_users().await? == 0)
    }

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
        self.identity.claim_legacy_rows(id).await?;
        Ok(id)
    }

    pub async fn register(
        &self,
        email: &str,
        password: &str,
        display_name: Option<&str>,
    ) -> Result<UserId> {
        // The status endpoint and UI gate on enabled && allow_registration;
        // registration must apply the same rule or it stays open when auth is
        // disabled but registration is accidentally left on.
        if !self.enabled || !self.allow_registration {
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

    pub async fn logout(&self, token: &str) -> Result<bool> {
        let hash = hash_token(token);
        let Some(session) = self.identity.get_session_by_token_hash(&hash).await? else {
            return Ok(false);
        };
        self.identity.revoke_session(session.id).await
    }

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
        self.identity.revoke_user_sessions(user.id).await?;
        Ok(())
    }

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

/// Extract the bearer credential from `Authorization`.
///
/// The scheme is matched case-insensitively (RFC 7235) and surrounding
/// whitespace is trimmed; an empty credential is treated as absent.
pub fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, credential) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let credential = credential.trim();
    if credential.is_empty() {
        return None;
    }
    Some(credential.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_security::identity::Resource;
    use tempfile::tempdir;

    async fn service(allow_registration: bool) -> (AuthService, tempfile::TempDir) {
        service_with(|config| config.auth.allow_registration = allow_registration)
    }

    fn service_with(mutate: impl FnOnce(&mut Config)) -> (AuthService, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("auth.db")).unwrap();
        let mut config = Config::default();
        config.auth.enabled = true;
        config.auth.secure_cookies = false;
        mutate(&mut config);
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

    #[tokio::test]
    async fn auth_requires_a_configured_api_token_for_every_caller() {
        let (service, _dir) = service_with(|config| {
            config.auth.enabled = false;
            config.server.api_token = Some(phoenix_security::Secret::new("operator-token"));
        });
        let cookies = BTreeMap::new();

        // No credential: the local-operator fallback must be gone.
        let anonymous = service.resolve(&HeaderMap::new(), &cookies).await.unwrap();
        assert_eq!(anonymous.kind, PrincipalKind::Anonymous);
        assert!(!anonymous.is_authenticated());

        let mut wrong = HeaderMap::new();
        wrong.insert(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("Bearer not-the-token"),
        );
        assert!(service.resolve(&wrong, &cookies).await.is_err());

        let mut correct = HeaderMap::new();
        correct.insert(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("Bearer operator-token"),
        );
        let principal = service.resolve(&correct, &cookies).await.unwrap();
        assert_eq!(principal.kind, PrincipalKind::Service);
        assert!(principal.has_role(Role::Owner));
        assert!(!principal.can_own_resources());
    }

    #[tokio::test]
    async fn auth_off_without_an_api_token_keeps_the_local_operator() {
        let (service, _dir) = service_with(|config| config.auth.enabled = false);
        let principal = service
            .resolve(&HeaderMap::new(), &BTreeMap::new())
            .await
            .unwrap();
        assert_eq!(principal.kind, PrincipalKind::Service);
        assert_eq!(principal.display_name.as_deref(), Some("local operator"));
        assert!(principal.has_role(Role::Owner));
    }

    #[test]
    fn auth_bearer_scheme_is_case_insensitive_and_empty_credentials_are_absent() {
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("bearer operator-token"),
        );
        assert_eq!(bearer_token(&headers).as_deref(), Some("operator-token"));

        headers.insert(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("Basic dXNlcjpwYXNz"),
        );
        assert_eq!(bearer_token(&headers), None);

        headers.insert(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("Bearer   "),
        );
        assert_eq!(bearer_token(&headers), None);
    }
}
