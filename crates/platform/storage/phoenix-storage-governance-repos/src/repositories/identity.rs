use crate::{
    IdentityRepository, OwnedResource, Ownership, OwnershipRepository, PersonalAccessTokenRow,
    PersonalAccessTokenSummary, SessionRow, UserRow, LEGACY_OWNER, LOCAL_OWNER_SCOPE,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result};
use phoenix_security::identity::{SessionId, TokenId, UserId};
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use super::common::storage_error;
use crate::engine::{value, SurrealEngine};
use crate::error::SurrealError;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct UserRecord {
    id: RecordId,
    record_id: String,
    email: String,
    email_normalized: String,
    display_name: Option<String>,
    password_hash: String,
    roles: String,
    status: String,
    created_at: Datetime,
    updated_at: Datetime,
    last_login_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SessionRecord {
    id: RecordId,
    record_id: String,
    user_id: RecordId,
    token_hash: String,
    created_at: Datetime,
    expires_at: Datetime,
    revoked_at: Option<Datetime>,
    user_agent: Option<String>,
    ip: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct TokenRecord {
    id: RecordId,
    record_id: String,
    user_id: RecordId,
    name: String,
    token_hash: String,
    scopes: String,
    created_at: Datetime,
    expires_at: Option<Datetime>,
    last_used_at: Option<Datetime>,
    revoked_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct KvRecord {
    id: RecordId,
    key: String,
    value: String,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct OwnerRecord {
    id: RecordId,
    record_id: String,
    owner_id: Option<String>,
}

#[derive(Clone)]
pub struct SurrealIdentityRepository {
    engine: SurrealEngine,
}

impl SurrealIdentityRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, key)
    }
    fn key(key: &RecordIdKey) -> String {
        super::common::record_key_from_key_ref(key)
    }
    fn dt(s: &str) -> std::result::Result<Datetime, PhoenixError> {
        s.parse()
            .map_err(|e| PhoenixError::Storage(format!("invalid identity timestamp {s:?}: {e}")))
    }
    fn ts(d: Datetime) -> String {
        DateTime::<Utc>::from(d).to_rfc3339()
    }
    fn parse_id<T: std::str::FromStr>(value: &str) -> std::result::Result<T, PhoenixError>
    where
        T::Err: std::fmt::Display,
    {
        value.parse().map_err(|error| {
            PhoenixError::Storage(format!("invalid identity record id {value:?}: {error}"))
        })
    }
    fn user(r: UserRecord) -> std::result::Result<UserRow, PhoenixError> {
        Ok(UserRow {
            id: Self::parse_id(&r.record_id)?,
            email: r.email,
            display_name: r.display_name,
            password_hash: r.password_hash,
            roles: r
                .roles
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            status: r.status,
            created_at: Self::ts(r.created_at),
            updated_at: Self::ts(r.updated_at),
            last_login_at: r.last_login_at.map(Self::ts),
        })
    }
    fn session(r: SessionRecord) -> std::result::Result<SessionRow, PhoenixError> {
        Ok(SessionRow {
            id: Self::parse_id(&r.record_id)?,
            user_id: Self::parse_id(&Self::key(&r.user_id.key))?,
            token_hash: r.token_hash,
            created_at: Self::ts(r.created_at),
            expires_at: Self::ts(r.expires_at),
            revoked_at: r.revoked_at.map(Self::ts),
            user_agent: r.user_agent,
            ip: r.ip,
        })
    }
    fn token(r: TokenRecord) -> std::result::Result<PersonalAccessTokenRow, PhoenixError> {
        Ok(PersonalAccessTokenRow {
            id: Self::parse_id(&r.record_id)?,
            user_id: Self::parse_id(&Self::key(&r.user_id.key))?,
            name: r.name,
            token_hash: r.token_hash,
            scopes: r
                .scopes
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            created_at: Self::ts(r.created_at),
            expires_at: r.expires_at.map(Self::ts),
            last_used_at: r.last_used_at.map(Self::ts),
            revoked_at: r.revoked_at.map(Self::ts),
        })
    }

    /// Claims every legacy-owned row for `owner` in ONE transaction.
    ///
    /// The nine per-resource updates used to run one after another on the bare
    /// connection, so a failure halfway left the earlier tables claimed by the
    /// new owner while the caller only saw an error. Sharing one transaction
    /// makes the claim all-or-nothing, and a concurrent claim that hits a
    /// write conflict is replayed instead of half-applied. Both
    /// `IdentityRepository` and `OwnershipRepository` expose this behaviour
    /// through the same implementation.
    async fn claim_legacy_rows_transactional(
        &self,
        owner: UserId,
    ) -> Result<Vec<(OwnedResource, usize)>> {
        let owner = owner.to_string();
        self.engine
            .transaction_with_retry(move || {
                let owner = owner.clone();
                move |transaction| {
                    let owner = owner.clone();
                    Box::pin(async move {
                        let mut claimed = Vec::new();
                        for resource in [
                            OwnedResource::Threads,
                            OwnedResource::Goals,
                            OwnedResource::Tasks,
                            OwnedResource::Bots,
                            OwnedResource::Swarms,
                            OwnedResource::Memories,
                            OwnedResource::Runs,
                            OwnedResource::Approvals,
                            OwnedResource::Automations,
                        ] {
                            let table = surreal_owner_table(resource);
                            let statement = format!(
                                "UPDATE {table} SET owner_id = $owner \
                                 WHERE owner_id = NONE OR owner_id = $legacy RETURN AFTER"
                            );
                            let mut response = transaction
                                .query(statement)
                                .bind(("owner", value(owner.clone())))
                                .bind(("legacy", value(LEGACY_OWNER.to_owned())))
                                .await
                                .map_err(|error| SurrealError::Query(error.to_string()))?
                                .check()
                                .map_err(|error| SurrealError::Query(error.to_string()))?;
                            let rows: Vec<OwnerRecord> = response
                                .take(0)
                                .map_err(|error| SurrealError::Query(error.to_string()))?;
                            if !rows.is_empty() {
                                claimed.push((resource, rows.len()));
                            }
                        }
                        Ok(claimed)
                    })
                }
            })
            .await
            .map_err(storage_error)
    }
}

#[async_trait]
impl IdentityRepository for SurrealIdentityRepository {
    async fn create_user(
        &self,
        id: UserId,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        roles: &[String],
    ) -> Result<()> {
        let now = Datetime::from(Utc::now());
        let row = UserRecord {
            id: Self::id("auth_user", &id.to_string()),
            record_id: id.to_string(),
            email: email.to_owned(),
            email_normalized: email.trim().to_lowercase(),
            display_name: display_name.map(str::to_owned),
            password_hash: password_hash.to_owned(),
            roles: roles.join(","),
            status: "active".into(),
            created_at: now,
            updated_at: now,
            last_login_at: None,
        };
        let _: Option<UserRecord> = self
            .engine
            .db()
            .upsert(Self::id("auth_user", &id.to_string()))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn get_user(&self, id: UserId) -> Result<Option<UserRow>> {
        let row: Option<UserRecord> = self
            .engine
            .db()
            .select(Self::id("auth_user", &id.to_string()))
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        row.map(Self::user).transpose()
    }
    async fn get_user_by_email(&self, email: &str) -> Result<Option<UserRow>> {
        let rows: Vec<UserRecord> = self
            .engine
            .query_with(
                "SELECT * FROM auth_user WHERE email_normalized = $email LIMIT 1",
                vec![("email", value(email.trim().to_lowercase()))],
            )
            .await
            .map_err(storage_error)?;
        rows.into_iter().next().map(Self::user).transpose()
    }
    async fn count_users(&self) -> Result<usize> {
        let rows: Vec<serde_json::Value> = self
            .engine
            .query("SELECT count() AS count FROM auth_user GROUP ALL")
            .await
            .map_err(storage_error)?;
        Ok(rows
            .first()
            .and_then(|r| r.get("count"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize)
    }
    async fn list_users(&self) -> Result<Vec<UserRow>> {
        let rows = self
            .engine
            .query::<UserRecord>("SELECT * FROM auth_user ORDER BY created_at")
            .await
            .map_err(storage_error)?;
        rows.into_iter().map(Self::user).collect()
    }
    async fn set_user_password(&self, id: UserId, password_hash: &str) -> Result<()> {
        self.engine
            .query_with::<UserRecord>(
                "UPDATE $id SET password_hash = $hash, updated_at = time::now() RETURN AFTER",
                vec![
                    ("id", value(Self::id("auth_user", &id.to_string()))),
                    ("hash", value(password_hash.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(())
    }
    async fn set_user_roles(&self, id: UserId, roles: &[String]) -> Result<()> {
        self.engine
            .query_with::<UserRecord>(
                "UPDATE $id SET roles = $roles, updated_at = time::now() RETURN AFTER",
                vec![
                    ("id", value(Self::id("auth_user", &id.to_string()))),
                    ("roles", value(roles.join(","))),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(())
    }
    async fn set_user_status(&self, id: UserId, status: &str) -> Result<()> {
        self.engine
            .query_with::<UserRecord>(
                "UPDATE $id SET status = $status, updated_at = time::now() RETURN AFTER",
                vec![
                    ("id", value(Self::id("auth_user", &id.to_string()))),
                    ("status", value(status.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(())
    }
    async fn set_user_display_name(&self, id: UserId, name: Option<&str>) -> Result<()> {
        self.engine
            .query_with::<UserRecord>(
                "UPDATE $id SET display_name = $name, updated_at = time::now() RETURN AFTER",
                vec![
                    ("id", value(Self::id("auth_user", &id.to_string()))),
                    ("name", crate::engine::optional(name.map(str::to_owned))),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(())
    }
    async fn touch_user_login(&self, id: UserId) -> Result<()> {
        self.engine
            .query_with::<UserRecord>(
                "UPDATE $id SET last_login_at = time::now(), updated_at = time::now() RETURN AFTER",
                vec![("id", value(Self::id("auth_user", &id.to_string())))],
            )
            .await
            .map_err(storage_error)?;
        Ok(())
    }
    async fn create_session(
        &self,
        id: SessionId,
        user_id: UserId,
        hash: &str,
        expires: &str,
        agent: Option<&str>,
        ip: Option<&str>,
    ) -> Result<()> {
        let row = SessionRecord {
            id: Self::id("auth_session", &id.to_string()),
            record_id: id.to_string(),
            user_id: Self::id("auth_user", &user_id.to_string()),
            token_hash: hash.into(),
            created_at: Datetime::from(Utc::now()),
            expires_at: Self::dt(expires)?,
            revoked_at: None,
            user_agent: agent.map(str::to_owned),
            ip: ip.map(str::to_owned),
        };
        let _: Option<SessionRecord> = self
            .engine
            .db()
            .upsert(Self::id("auth_session", &id.to_string()))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn get_session_by_token_hash(&self, hash: &str) -> Result<Option<SessionRow>> {
        let rows = self.engine.query_with::<SessionRecord>("SELECT * FROM auth_session WHERE token_hash = $hash AND revoked_at = NONE AND expires_at > time::now() LIMIT 1", vec![("hash", value(hash.to_owned()))]).await.map_err(storage_error)?;
        rows.into_iter().next().map(Self::session).transpose()
    }
    async fn revoke_session(&self, id: SessionId) -> Result<bool> {
        let rows = self
            .engine
            .query_with::<SessionRecord>(
                "UPDATE $id SET revoked_at = time::now() WHERE revoked_at = NONE RETURN AFTER",
                vec![("id", value(Self::id("auth_session", &id.to_string())))],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn revoke_user_sessions(&self, user_id: UserId) -> Result<usize> {
        let rows = self.engine.query_with::<SessionRecord>("UPDATE auth_session SET revoked_at = time::now() WHERE user_id = $user AND revoked_at = NONE RETURN AFTER", vec![("user", value(Self::id("auth_user", &user_id.to_string())))]).await.map_err(storage_error)?;
        Ok(rows.len())
    }
    async fn purge_expired_sessions(&self, before: &str) -> Result<usize> {
        let rows = self.engine.query_with::<SessionRecord>("DELETE auth_session WHERE expires_at < $before OR revoked_at < $before RETURN BEFORE", vec![("before", value(Self::dt(before)?))]).await.map_err(storage_error)?;
        Ok(rows.len())
    }
    async fn create_personal_access_token(
        &self,
        id: TokenId,
        user_id: UserId,
        name: &str,
        hash: &str,
        scopes: &[String],
        expires: Option<&str>,
    ) -> Result<()> {
        let row = TokenRecord {
            id: Self::id("personal_access_token", &id.to_string()),
            record_id: id.to_string(),
            user_id: Self::id("auth_user", &user_id.to_string()),
            name: name.into(),
            token_hash: hash.into(),
            scopes: scopes.join(","),
            created_at: Datetime::from(Utc::now()),
            expires_at: expires.map(Self::dt).transpose()?,
            last_used_at: None,
            revoked_at: None,
        };
        let _: Option<TokenRecord> = self
            .engine
            .db()
            .upsert(Self::id("personal_access_token", &id.to_string()))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn get_personal_access_token_by_hash(
        &self,
        hash: &str,
    ) -> Result<Option<PersonalAccessTokenRow>> {
        let rows = self.engine.query_with::<TokenRecord>("SELECT * FROM personal_access_token WHERE token_hash = $hash AND revoked_at = NONE AND (expires_at = NONE OR expires_at > time::now()) LIMIT 1", vec![("hash", value(hash.to_owned()))]).await.map_err(storage_error)?;
        rows.into_iter().next().map(Self::token).transpose()
    }
    async fn touch_personal_access_token(&self, id: TokenId) -> Result<()> {
        self.engine
            .query_with::<TokenRecord>(
                "UPDATE $id SET last_used_at = time::now() RETURN AFTER",
                vec![(
                    "id",
                    value(Self::id("personal_access_token", &id.to_string())),
                )],
            )
            .await
            .map_err(storage_error)?;
        Ok(())
    }
    async fn list_personal_access_tokens(
        &self,
        user_id: UserId,
    ) -> Result<Vec<PersonalAccessTokenSummary>> {
        let rows = self
            .engine
            .query_with::<TokenRecord>(
                "SELECT * FROM personal_access_token WHERE user_id = $user ORDER BY created_at",
                vec![("user", value(Self::id("auth_user", &user_id.to_string())))],
            )
            .await
            .map_err(storage_error)?;
        rows.into_iter()
            .map(Self::token)
            .map(|row| {
                let r = row?;
                Ok(PersonalAccessTokenSummary {
                    id: r.id,
                    name: r.name,
                    scopes: r.scopes,
                    created_at: r.created_at,
                    expires_at: r.expires_at,
                    last_used_at: r.last_used_at,
                    revoked_at: r.revoked_at,
                })
            })
            .collect()
    }
    async fn revoke_personal_access_token(&self, id: TokenId, user_id: UserId) -> Result<bool> {
        let rows = self.engine.query_with::<TokenRecord>("UPDATE $id SET revoked_at = time::now() WHERE user_id = $user AND revoked_at = NONE RETURN AFTER", vec![("id", value(Self::id("personal_access_token", &id.to_string()))), ("user", value(Self::id("auth_user", &user_id.to_string())))]).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn kv_get(&self, key: &str) -> Result<Option<String>> {
        let rows = self
            .engine
            .query_with::<KvRecord>(
                "SELECT * FROM kv WHERE key = $key LIMIT 1",
                vec![("key", value(key.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(|r| r.value))
    }
    async fn kv_set(&self, key: &str, v: &str) -> Result<()> {
        let id = Self::id("kv", key);
        self.engine
            .query_with::<KvRecord>(
                "UPSERT $id SET key = $key, value = $value, updated_at = time::now() RETURN AFTER",
                vec![
                    ("id", value(id)),
                    ("key", value(key.to_owned())),
                    ("value", value(v.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(())
    }
    async fn kv_del(&self, key: &str) -> Result<bool> {
        let rows = self
            .engine
            .query_with::<KvRecord>(
                "DELETE FROM kv WHERE key = $key RETURN BEFORE",
                vec![("key", value(key.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn claim_legacy_rows(&self, owner: UserId) -> Result<Vec<(OwnedResource, usize)>> {
        self.claim_legacy_rows_transactional(owner).await
    }
}

#[async_trait]
impl OwnershipRepository for SurrealIdentityRepository {
    async fn resource_owner(&self, resource: OwnedResource, id: &str) -> Result<Option<String>> {
        let table = surreal_owner_table(resource);
        let q = format!("SELECT * FROM {table} WHERE record_id = $id LIMIT 1");
        let rows = self
            .engine
            .query_with::<OwnerRecord>(&q, vec![("id", value(id.to_owned()))])
            .await
            .map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .next()
            .map(|r| r.owner_id.unwrap_or_else(|| LEGACY_OWNER.to_owned())))
    }
    async fn check_ownership(
        &self,
        resource: OwnedResource,
        id: &str,
        principal: &phoenix_security::identity::Principal,
    ) -> Result<Ownership> {
        match self.resource_owner(resource, id).await? {
            None => Ok(Ownership::Missing),
            Some(owner) if owner == LEGACY_OWNER => Ok(Ownership::Owned),
            Some(owner) if principal.can_own_resources() && owner == principal.id.to_string() => {
                Ok(Ownership::Owned)
            }
            Some(owner) if !principal.can_own_resources() && owner == LOCAL_OWNER_SCOPE => {
                Ok(Ownership::Owned)
            }
            Some(_) => Ok(Ownership::Foreign),
        }
    }
    async fn set_resource_owner(
        &self,
        resource: OwnedResource,
        id: &str,
        owner: &str,
    ) -> Result<bool> {
        let table = surreal_owner_table(resource);
        let q = format!("UPDATE {table} SET owner_id = $owner WHERE record_id = $id RETURN AFTER");
        let rows = self
            .engine
            .query_with::<OwnerRecord>(
                &q,
                vec![
                    ("owner", value(owner.to_owned())),
                    ("id", value(id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn claim_legacy_rows(&self, owner: UserId) -> Result<Vec<(OwnedResource, usize)>> {
        self.claim_legacy_rows_transactional(owner).await
    }
    async fn count_legacy_rows(&self) -> Result<usize> {
        let mut total = 0;
        for resource in [
            OwnedResource::Threads,
            OwnedResource::Goals,
            OwnedResource::Tasks,
            OwnedResource::Bots,
            OwnedResource::Swarms,
            OwnedResource::Memories,
            OwnedResource::Runs,
            OwnedResource::Approvals,
            OwnedResource::Automations,
        ] {
            let table = surreal_owner_table(resource);
            let q = format!("SELECT * FROM {table} WHERE owner_id = NONE OR owner_id = $legacy");
            total += self
                .engine
                .query_with::<OwnerRecord>(&q, vec![("legacy", value(LEGACY_OWNER.to_owned()))])
                .await
                .map_err(storage_error)?
                .len();
        }
        Ok(total)
    }
    async fn list_owned_ids(
        &self,
        resource: OwnedResource,
        owner: &str,
        limit: usize,
    ) -> Result<Vec<String>> {
        let table = surreal_owner_table(resource);
        let q = format!(
            "SELECT * FROM {table} WHERE owner_id = $owner OR owner_id = NONE LIMIT $limit"
        );
        let rows = self
            .engine
            .query_with::<OwnerRecord>(
                &q,
                vec![
                    ("owner", value(owner.to_owned())),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(|r| r.record_id).collect())
    }
}

fn surreal_owner_table(resource: OwnedResource) -> &'static str {
    match resource {
        OwnedResource::Threads => "thread",
        OwnedResource::Goals => "goal",
        OwnedResource::Tasks => "task",
        OwnedResource::Bots => "bot",
        OwnedResource::Swarms => "swarm",
        OwnedResource::Memories => "memory_item",
        OwnedResource::Runs => "run",
        OwnedResource::Approvals => "approval",
        OwnedResource::Automations => "automation",
        OwnedResource::Projects => "project",
    }
}

#[cfg(test)]
mod ownership_check_tests {
    use super::*;
    use crate::LOCAL_OWNER_SCOPE;
    use phoenix_security::identity::{Principal, Role, UserId};
    use std::collections::BTreeSet;

    struct TestRepositories {
        core: crate::SurrealCoreStore,
        ownership: SurrealIdentityRepository,
    }

    async fn repositories() -> TestRepositories {
        let engine = crate::SurrealEngine::open_isolated()
            .await
            .expect("SurrealDB test repositories");
        TestRepositories {
            core: crate::SurrealCoreStore::new(engine.clone()),
            ownership: SurrealIdentityRepository::new(engine),
        }
    }

    fn user(email: &str) -> Principal {
        let mut roles = BTreeSet::new();
        roles.insert(Role::Operator);
        Principal::user(UserId::from_uuid(uuid::Uuid::new_v4()), email, roles)
    }

    fn thread_record_id(label: &str) -> String {
        let mut hash: u64 = 1469598103934665603;
        for byte in label.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(1099511628211);
        }
        let bytes = hash.to_be_bytes();
        let mut raw = [0u8; 16];
        raw[..8].copy_from_slice(&bytes);
        raw[6] = (raw[6] & 0x0f) | 0x50;
        raw[8] = (raw[8] & 0x3f) | 0x80;
        phoenix_core::ThreadId::from_uuid(uuid::Uuid::from_bytes(raw)).to_string()
    }

    async fn thread_with_owner(repos: &TestRepositories, label: &str, owner: &str) {
        let record_id = thread_record_id(label);
        repos
            .core
            .create_thread(&crate::ThreadRecord {
                id: RecordId::new("thread", record_id.clone()),
                record_id: record_id.clone(),
                owner_id: LOCAL_OWNER_SCOPE.to_string(),
                title: Some("ownership test".to_string()),
                workspace: None,
                mode: "chat".to_string(),
                session_name: None,
                forked_from: None,
                forked_at_message_id: None,
                created_at: Datetime::now(),
                updated_at: Datetime::now(),
                history_seq: 0,
            })
            .await
            .expect("thread row");
        let recorded = repos
            .ownership
            .set_resource_owner(OwnedResource::Threads, &record_id, owner)
            .await
            .expect("owner recorded");
        assert!(recorded, "the thread row exists, so the owner can be set");
    }

    #[tokio::test]
    async fn the_local_operator_owns_resources_recorded_in_the_local_scope() {
        let repos = repositories().await;
        let record = thread_record_id("thr_owner_local");
        thread_with_owner(&repos, "thr_owner_local", LOCAL_OWNER_SCOPE).await;
        for principal in [Principal::local_operator(), Principal::anonymous()] {
            assert_eq!(
                repos
                    .ownership
                    .check_ownership(OwnedResource::Threads, &record, &principal)
                    .await
                    .expect("ownership"),
                Ownership::Owned
            );
        }
    }

    /// Failure atomicity: the claim touches nine tables, so a rejected update on
    /// one of them must roll back the rows already claimed in the same call.
    /// `task` is the third table the claim reaches; its owner update is
    /// rejected by a field assertion, after the `goal` update has run.
    #[tokio::test]
    async fn a_failed_legacy_claim_rolls_back_every_table() {
        let repos = repositories().await;
        let owner = UserId::new();
        repos
            .core
            .engine()
            .query::<serde_json::Value>(&format!(
                "CREATE goal CONTENT {{ record_id: 'goal-claim-rollback', owner_id: '{LEGACY_OWNER}', \
                 title: 'legacy goal', state: 'active', created_at: time::now(), updated_at: time::now() }};"
            ))
            .await
            .expect("legacy goal");
        repos
            .core
            .engine()
            .query::<serde_json::Value>(&format!(
                "CREATE task CONTENT {{ record_id: 'task-claim-rollback', owner_id: '{LEGACY_OWNER}', \
                 title: 'legacy task', state: 'pending', created_at: time::now(), updated_at: time::now() }};"
            ))
            .await
            .expect("legacy task");
        repos
            .core
            .engine()
            .query::<serde_json::Value>(&format!(
                "DEFINE FIELD OVERWRITE owner_id ON TABLE task TYPE string ASSERT $value != '{owner}';"
            ))
            .await
            .expect("claim guard");

        for claimed in [
            IdentityRepository::claim_legacy_rows(&repos.ownership, owner).await,
            OwnershipRepository::claim_legacy_rows(&repos.ownership, owner).await,
        ] {
            assert!(
                claimed.is_err(),
                "the guarded task update must fail the claim: {claimed:?}"
            );
        }

        assert_eq!(
            repos
                .ownership
                .resource_owner(OwnedResource::Goals, "goal-claim-rollback")
                .await
                .expect("goal owner"),
            Some(LEGACY_OWNER.to_owned()),
            "the earlier goal claim must roll back with the failed task claim"
        );
        assert_eq!(
            repos
                .ownership
                .resource_owner(OwnedResource::Tasks, "task-claim-rollback")
                .await
                .expect("task owner"),
            Some(LEGACY_OWNER.to_owned()),
            "the rejected task keeps its legacy owner"
        );
    }

    #[tokio::test]
    async fn user_accounts_stay_isolated_from_the_local_scope_and_each_other() {
        let repos = repositories().await;
        let user_a = user("a@example.test");
        let user_b = user("b@example.test");
        let local_record = thread_record_id("thr_owner_local2");
        thread_with_owner(&repos, "thr_owner_local2", LOCAL_OWNER_SCOPE).await;
        let owned_record = thread_record_id("thr_owner_user_a");
        thread_with_owner(&repos, "thr_owner_user_a", &user_a.id.to_string()).await;

        assert_eq!(
            repos
                .ownership
                .check_ownership(OwnedResource::Threads, &local_record, &user_a)
                .await
                .expect("ownership"),
            Ownership::Foreign
        );
        assert_eq!(
            repos
                .ownership
                .check_ownership(OwnedResource::Threads, &owned_record, &user_a)
                .await
                .expect("ownership"),
            Ownership::Owned
        );
        assert_eq!(
            repos
                .ownership
                .check_ownership(OwnedResource::Threads, &owned_record, &user_b)
                .await
                .expect("ownership"),
            Ownership::Foreign
        );
    }
}
