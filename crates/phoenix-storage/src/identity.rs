//! Identity persistence: user accounts, browser sessions and personal access tokens.
//!
//! Only hashes are stored. Passwords are Argon2id PHC strings; session and personal access
//! tokens are keyed hashes, so a database leak does not hand out usable credentials.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_identity::{SessionId, TokenId, UserId};
use rusqlite::{OptionalExtension, Row, params};

use crate::store::Store;

/// A durable user account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub id: UserId,
    pub email: String,
    pub display_name: Option<String>,
    /// Argon2id PHC string. Never returned by the API layer.
    pub password_hash: String,
    /// Role names granted to the account.
    pub roles: Vec<String>,
    /// `active` or `disabled`.
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_login_at: Option<String>,
}

impl UserRow {
    /// Whether the account may authenticate.
    pub fn is_active(&self) -> bool {
        self.status == "active"
    }
}

/// A browser session.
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

/// A personal access token.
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

/// Summary of a personal access token, safe to return to the API.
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

/// Backend-neutral contract for accounts, sessions, access tokens and the auth key.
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
    async fn claim_legacy_rows(&self, owner: UserId) -> Result<Vec<(crate::OwnedResource, usize)>>;
}

impl Store {
    // ---- users -------------------------------------------------------------

    /// Insert a user account.
    ///
    /// The email is stored twice: as entered for display, and lowercased for uniqueness.
    pub async fn create_user(
        &self,
        id: UserId,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        roles: &[String],
    ) -> Result<()> {
        let normalized = email.trim().to_lowercase();
        let pool = self.pool.clone();
        let email = email.to_string();
        let display_name = display_name.map(str::to_string);
        let password_hash = password_hash.to_string();
        let roles = roles.join(",");
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO users(id, email, email_normalized, display_name, password_hash, roles)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        id,
                        email,
                        normalized,
                        display_name,
                        password_hash,
                        roles
                    ],
                )
                .map_err(|error| {
                    if is_unique_violation(&error) {
                        PhoenixError::Invalid("email is already registered".into())
                    } else {
                        PhoenixError::Storage(error.to_string())
                    }
                })?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Look up a user by id.
    pub async fn get_user(&self, id: UserId) -> Result<Option<UserRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, email, display_name, password_hash, roles, status, created_at,
                            updated_at, last_login_at
                     FROM users WHERE id = ?1",
                    params![id],
                    |row| map_user(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Look up a user by email. Matching is case-insensitive.
    pub async fn get_user_by_email(&self, email: &str) -> Result<Option<UserRow>> {
        let pool = self.pool.clone();
        let normalized = email.trim().to_lowercase();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, email, display_name, password_hash, roles, status, created_at,
                            updated_at, last_login_at
                     FROM users WHERE email_normalized = ?1",
                    params![normalized],
                    |row| map_user(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count the registered users.
    pub async fn count_users(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let count: i64 = conn
                    .query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count as usize)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List every user account, oldest first.
    pub async fn list_users(&self) -> Result<Vec<UserRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, email, display_name, password_hash, roles, status, created_at,
                                updated_at, last_login_at
                         FROM users ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| map_user(row))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Replace a user's password hash.
    pub async fn set_user_password(&self, id: UserId, password_hash: &str) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let password_hash = password_hash.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE users SET password_hash = ?2, updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, password_hash],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::NotFound {
                        entity: "user",
                        id: id.clone(),
                    });
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Replace a user's role set.
    pub async fn set_user_roles(&self, id: UserId, roles: &[String]) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let roles = roles.join(",");
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE users SET roles = ?2, updated_at = datetime('now') WHERE id = ?1",
                        params![id, roles],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::NotFound {
                        entity: "user",
                        id: id.clone(),
                    });
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Enable or disable a user account.
    pub async fn set_user_status(&self, id: UserId, status: &str) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let status = status.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE users SET status = ?2, updated_at = datetime('now') WHERE id = ?1",
                        params![id, status],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::NotFound {
                        entity: "user",
                        id: id.clone(),
                    });
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Replace a user's display name.
    pub async fn set_user_display_name(
        &self,
        id: UserId,
        display_name: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let display_name = display_name.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE users SET display_name = ?2, updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, display_name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::NotFound {
                        entity: "user",
                        id: id.clone(),
                    });
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a successful login.
    pub async fn touch_user_login(&self, id: UserId) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "UPDATE users SET last_login_at = datetime('now') WHERE id = ?1",
                    params![id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- sessions ----------------------------------------------------------

    /// Insert a browser session.
    pub async fn create_session(
        &self,
        id: SessionId,
        user_id: UserId,
        token_hash: &str,
        expires_at: &str,
        user_agent: Option<&str>,
        ip: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let user_id = user_id.to_string();
        let token_hash = token_hash.to_string();
        let expires_at = expires_at.to_string();
        let user_agent = user_agent.map(str::to_string);
        let ip = ip.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO sessions(id, user_id, token_hash, expires_at, user_agent, ip)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![id, user_id, token_hash, expires_at, user_agent, ip],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Look up a session by its token hash.
    pub async fn get_session_by_token_hash(&self, token_hash: &str) -> Result<Option<SessionRow>> {
        let pool = self.pool.clone();
        let token_hash = token_hash.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, user_id, token_hash, created_at, expires_at, revoked_at, user_agent, ip
                     FROM sessions WHERE token_hash = ?1",
                    params![token_hash],
                    |row| {
                        Ok(SessionRow {
                            id: parse_id(&row.get::<_, String>(0)?, "session")?,
                            user_id: parse_id(&row.get::<_, String>(1)?, "user")?,
                            token_hash: row.get(2)?,
                            created_at: row.get(3)?,
                            expires_at: row.get(4)?,
                            revoked_at: row.get(5)?,
                            user_agent: row.get(6)?,
                            ip: row.get(7)?,
                        })
                    },
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Revoke a session.
    pub async fn revoke_session(&self, id: SessionId) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE sessions SET revoked_at = datetime('now')
                         WHERE id = ?1 AND revoked_at IS NULL",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Revoke every session belonging to a user.
    pub async fn revoke_user_sessions(&self, user_id: UserId) -> Result<usize> {
        let pool = self.pool.clone();
        let user_id = user_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE sessions SET revoked_at = datetime('now')
                         WHERE user_id = ?1 AND revoked_at IS NULL",
                        params![user_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete sessions that expired before the given timestamp.
    pub async fn purge_expired_sessions(&self, before: &str) -> Result<usize> {
        let pool = self.pool.clone();
        let before = before.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM sessions WHERE expires_at < ?1",
                        params![before],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- personal access tokens --------------------------------------------

    /// Insert a personal access token.
    pub async fn create_personal_access_token(
        &self,
        id: TokenId,
        user_id: UserId,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let user_id = user_id.to_string();
        let name = name.to_string();
        let token_hash = token_hash.to_string();
        let scopes = scopes.join(",");
        let expires_at = expires_at.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO personal_access_tokens(id, user_id, name, token_hash, scopes, expires_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![id, user_id, name, token_hash, scopes, expires_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Look up a personal access token by its token hash.
    pub async fn get_personal_access_token_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<PersonalAccessTokenRow>> {
        let pool = self.pool.clone();
        let token_hash = token_hash.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, user_id, name, token_hash, scopes, created_at, expires_at,
                            last_used_at, revoked_at
                     FROM personal_access_tokens WHERE token_hash = ?1",
                    params![token_hash],
                    |row| {
                        Ok(PersonalAccessTokenRow {
                            id: parse_id(&row.get::<_, String>(0)?, "token")?,
                            user_id: parse_id(&row.get::<_, String>(1)?, "user")?,
                            name: row.get(2)?,
                            token_hash: row.get(3)?,
                            scopes: split_list(&row.get::<_, String>(4)?),
                            created_at: row.get(5)?,
                            expires_at: row.get(6)?,
                            last_used_at: row.get(7)?,
                            revoked_at: row.get(8)?,
                        })
                    },
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a token use.
    pub async fn touch_personal_access_token(&self, id: TokenId) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "UPDATE personal_access_tokens SET last_used_at = datetime('now') WHERE id = ?1",
                    params![id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a user's personal access tokens.
    pub async fn list_personal_access_tokens(
        &self,
        user_id: UserId,
    ) -> Result<Vec<PersonalAccessTokenSummary>> {
        let pool = self.pool.clone();
        let user_id = user_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, scopes, created_at, expires_at, last_used_at, revoked_at
                         FROM personal_access_tokens WHERE user_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![user_id], |row| {
                        Ok(PersonalAccessTokenSummary {
                            id: parse_id(&row.get::<_, String>(0)?, "token")?,
                            name: row.get(1)?,
                            scopes: split_list(&row.get::<_, String>(2)?),
                            created_at: row.get(3)?,
                            expires_at: row.get(4)?,
                            last_used_at: row.get(5)?,
                            revoked_at: row.get(6)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Revoke a personal access token owned by the given user.
    pub async fn revoke_personal_access_token(&self, id: TokenId, user_id: UserId) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let user_id = user_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE personal_access_tokens SET revoked_at = datetime('now')
                         WHERE id = ?1 AND user_id = ?2 AND revoked_at IS NULL",
                        params![id, user_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

fn map_user(row: &Row<'_>) -> rusqlite::Result<UserRow> {
    Ok(UserRow {
        id: parse_id(&row.get::<_, String>(0)?, "user")?,
        email: row.get(1)?,
        display_name: row.get(2)?,
        password_hash: row.get(3)?,
        roles: split_list(&row.get::<_, String>(4)?),
        status: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        last_login_at: row.get(8)?,
    })
}

fn parse_id<T: std::str::FromStr>(value: &str, kind: &'static str) -> rusqlite::Result<T> {
    value.parse::<T>().map_err(|_| {
        rusqlite::Error::InvalidColumnType(0, kind.to_string(), rusqlite::types::Type::Text)
    })
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_unique_violation(error: &rusqlite::Error) -> bool {
    match error {
        rusqlite::Error::SqliteFailure(inner, _) => {
            inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                || inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
        }
        _ => false,
    }
}

#[async_trait]
impl IdentityRepository for Store {
    async fn create_user(
        &self,
        id: UserId,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        roles: &[String],
    ) -> Result<()> {
        Store::create_user(self, id, email, display_name, password_hash, roles).await
    }
    async fn get_user(&self, id: UserId) -> Result<Option<UserRow>> {
        Store::get_user(self, id).await
    }
    async fn get_user_by_email(&self, email: &str) -> Result<Option<UserRow>> {
        Store::get_user_by_email(self, email).await
    }
    async fn count_users(&self) -> Result<usize> {
        Store::count_users(self).await
    }
    async fn list_users(&self) -> Result<Vec<UserRow>> {
        Store::list_users(self).await
    }
    async fn set_user_password(&self, id: UserId, password_hash: &str) -> Result<()> {
        Store::set_user_password(self, id, password_hash).await
    }
    async fn set_user_roles(&self, id: UserId, roles: &[String]) -> Result<()> {
        Store::set_user_roles(self, id, roles).await
    }
    async fn set_user_status(&self, id: UserId, status: &str) -> Result<()> {
        Store::set_user_status(self, id, status).await
    }
    async fn set_user_display_name(&self, id: UserId, display_name: Option<&str>) -> Result<()> {
        Store::set_user_display_name(self, id, display_name).await
    }
    async fn touch_user_login(&self, id: UserId) -> Result<()> {
        Store::touch_user_login(self, id).await
    }
    async fn create_session(
        &self,
        id: SessionId,
        user_id: UserId,
        token_hash: &str,
        expires_at: &str,
        user_agent: Option<&str>,
        ip: Option<&str>,
    ) -> Result<()> {
        Store::create_session(self, id, user_id, token_hash, expires_at, user_agent, ip).await
    }
    async fn get_session_by_token_hash(&self, token_hash: &str) -> Result<Option<SessionRow>> {
        Store::get_session_by_token_hash(self, token_hash).await
    }
    async fn revoke_session(&self, id: SessionId) -> Result<bool> {
        Store::revoke_session(self, id).await
    }
    async fn revoke_user_sessions(&self, user_id: UserId) -> Result<usize> {
        Store::revoke_user_sessions(self, user_id).await
    }
    async fn purge_expired_sessions(&self, before: &str) -> Result<usize> {
        Store::purge_expired_sessions(self, before).await
    }
    async fn create_personal_access_token(
        &self,
        id: TokenId,
        user_id: UserId,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<&str>,
    ) -> Result<()> {
        Store::create_personal_access_token(self, id, user_id, name, token_hash, scopes, expires_at)
            .await
    }
    async fn get_personal_access_token_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<PersonalAccessTokenRow>> {
        Store::get_personal_access_token_by_hash(self, token_hash).await
    }
    async fn touch_personal_access_token(&self, id: TokenId) -> Result<()> {
        Store::touch_personal_access_token(self, id).await
    }
    async fn list_personal_access_tokens(
        &self,
        user_id: UserId,
    ) -> Result<Vec<PersonalAccessTokenSummary>> {
        Store::list_personal_access_tokens(self, user_id).await
    }
    async fn revoke_personal_access_token(&self, id: TokenId, user_id: UserId) -> Result<bool> {
        Store::revoke_personal_access_token(self, id, user_id).await
    }
    async fn kv_get(&self, key: &str) -> Result<Option<String>> {
        Store::kv_get(self, key).await
    }
    async fn kv_set(&self, key: &str, value: &str) -> Result<()> {
        Store::kv_set(self, key, value).await
    }
    async fn claim_legacy_rows(&self, owner: UserId) -> Result<Vec<(crate::OwnedResource, usize)>> {
        Store::claim_legacy_rows(self, owner).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownership::{LEGACY_OWNER, OwnedResource, Ownership};
    use phoenix_core::ThreadId;
    use phoenix_identity::{Principal, PrincipalKind, Role};
    use std::collections::BTreeSet;
    use tempfile::tempdir;

    async fn test_store() -> Store {
        let dir = tempdir().unwrap();
        let path = dir.path().join("identity.db");
        Store::new(&path).unwrap()
    }

    fn roles() -> Vec<String> {
        vec!["owner".to_string()]
    }

    #[tokio::test]
    async fn user_round_trip_and_email_uniqueness() {
        let store = test_store().await;
        let id = UserId::new();
        store
            .create_user(
                id,
                "Owner@Example.COM",
                Some("Owner"),
                "$argon2id$hash",
                &roles(),
            )
            .await
            .unwrap();

        let found = store.get_user_by_email("owner@example.com").await.unwrap();
        assert!(found.is_some());
        let found = found.unwrap();
        assert_eq!(found.id, id);
        assert_eq!(found.email, "Owner@Example.COM");
        assert_eq!(found.roles, vec!["owner".to_string()]);
        assert!(found.is_active());

        // The normalized email is unique, so a second registration is rejected.
        let error = store
            .create_user(
                UserId::new(),
                "OWNER@example.com",
                None,
                "$argon2id$hash",
                &roles(),
            )
            .await
            .unwrap_err();
        assert!(matches!(error, PhoenixError::Invalid(_)));
    }

    #[tokio::test]
    async fn password_and_roles_can_be_updated() {
        let store = test_store().await;
        let id = UserId::new();
        store
            .create_user(id, "a@b.c", None, "old-hash", &roles())
            .await
            .unwrap();

        store.set_user_password(id, "new-hash").await.unwrap();
        assert_eq!(
            store.get_user(id).await.unwrap().unwrap().password_hash,
            "new-hash"
        );

        store
            .set_user_roles(id, &["operator".to_string()])
            .await
            .unwrap();
        assert_eq!(
            store.get_user(id).await.unwrap().unwrap().roles,
            vec!["operator".to_string()]
        );

        store.set_user_status(id, "disabled").await.unwrap();
        assert!(!store.get_user(id).await.unwrap().unwrap().is_active());
    }

    #[tokio::test]
    async fn sessions_are_found_by_hash_and_can_be_revoked() {
        let store = test_store().await;
        let user = UserId::new();
        store
            .create_user(user, "a@b.c", None, "hash", &roles())
            .await
            .unwrap();

        let session = SessionId::new();
        store
            .create_session(
                session,
                user,
                "session-hash",
                "2099-01-01T00:00:00Z",
                None,
                None,
            )
            .await
            .unwrap();

        let found = store
            .get_session_by_token_hash("session-hash")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, session);
        assert_eq!(found.user_id, user);

        assert!(store.revoke_session(session).await.unwrap());
        // Revoking twice reports that nothing changed.
        assert!(!store.revoke_session(session).await.unwrap());
    }

    #[tokio::test]
    async fn personal_access_tokens_are_listed_and_revoked_per_owner() {
        let store = test_store().await;
        let user = UserId::new();
        let other = UserId::new();
        store
            .create_user(user, "a@b.c", None, "hash", &roles())
            .await
            .unwrap();
        store
            .create_user(other, "d@e.f", None, "hash", &roles())
            .await
            .unwrap();

        let token = TokenId::new();
        store
            .create_personal_access_token(
                token,
                user,
                "ci",
                "pat-hash",
                &["threads:read".to_string()],
                None,
            )
            .await
            .unwrap();

        let found = store
            .get_personal_access_token_by_hash("pat-hash")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, token);
        assert_eq!(found.scopes, vec!["threads:read".to_string()]);

        // A different owner cannot revoke it.
        assert!(
            !store
                .revoke_personal_access_token(token, other)
                .await
                .unwrap()
        );
        assert!(
            store
                .revoke_personal_access_token(token, user)
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn legacy_rows_are_claimed_by_the_first_owner() {
        let store = test_store().await;
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();

        // A row created before identity is marked as legacy.
        let owner = store
            .resource_owner(OwnedResource::Threads, &thread.to_string())
            .await
            .unwrap();
        assert_eq!(owner.as_deref(), Some(LEGACY_OWNER));
        assert!(store.count_legacy_rows().await.unwrap() > 0);

        let user = UserId::new();
        store
            .create_user(user, "a@b.c", None, "hash", &roles())
            .await
            .unwrap();
        store.claim_legacy_rows(user).await.unwrap();

        let owner = store
            .resource_owner(OwnedResource::Threads, &thread.to_string())
            .await
            .unwrap();
        assert_eq!(owner.as_deref(), Some(user.to_string().as_str()));
        assert_eq!(store.count_legacy_rows().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn ownership_distinguishes_owned_foreign_and_missing() {
        let store = test_store().await;
        let owner = UserId::new();
        let stranger = UserId::new();
        let mut owner_roles = BTreeSet::new();
        owner_roles.insert(Role::Owner);
        let mut stranger_roles = BTreeSet::new();
        stranger_roles.insert(Role::Owner);

        let owner_principal = Principal {
            id: owner,
            kind: PrincipalKind::Session,
            email: Some("owner@b.c".into()),
            display_name: None,
            roles: owner_roles,
            scopes: BTreeSet::new(),
            token_id: None,
        };
        let stranger_principal = Principal {
            id: stranger,
            kind: PrincipalKind::Session,
            email: Some("stranger@b.c".into()),
            display_name: None,
            roles: stranger_roles,
            scopes: BTreeSet::new(),
            token_id: None,
        };

        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store
            .set_resource_owner(
                OwnedResource::Threads,
                &thread.to_string(),
                &owner.to_string(),
            )
            .await
            .unwrap();

        assert_eq!(
            store
                .check_ownership(
                    OwnedResource::Threads,
                    &thread.to_string(),
                    &owner_principal
                )
                .await
                .unwrap(),
            Ownership::Owned
        );
        assert_eq!(
            store
                .check_ownership(
                    OwnedResource::Threads,
                    &thread.to_string(),
                    &stranger_principal
                )
                .await
                .unwrap(),
            Ownership::Foreign
        );
        assert_eq!(
            store
                .check_ownership(
                    OwnedResource::Threads,
                    "thr_does_not_exist",
                    &owner_principal
                )
                .await
                .unwrap(),
            Ownership::Missing
        );
    }
}
