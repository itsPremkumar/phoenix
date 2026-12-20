//! SurrealDB provider-key store (CTR6-9).
//!
//! One owner-scoped row per `(owner, provider, key name)`. The secret lives in
//! the row's `secret` column and is only ever read by
//! [`ProviderKeyRepository::get_provider_key`] for a provider call; list and
//! existence queries never select it. No value is logged, and no error message
//! formats one.
//!
//! The table is created implicitly by SurrealDB on first write. A typed
//! `DEFINE TABLE`/field migration belongs to `phoenix-storage-schema`; it is
//! not added here because this lane may not edit the migration authority.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_security::secret_source::Secret;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use super::SurrealCoreStore;
use crate::engine::value;
use crate::repositories::common::storage_error;
use crate::{
    provider_key_fingerprint, provider_key_last4, validate_provider_key_name,
    validate_provider_key_provider, validate_provider_key_secret, ProviderKeyMetadata,
    ProviderKeyRepository,
};

/// Table holding provider API keys.
const PROVIDER_KEY_TABLE: &str = "provider_key";

/// The stored row. Private and never `Debug`: it carries the key material.
#[derive(SurrealValue)]
struct ProviderKeyRecord {
    record_id: String,
    owner_id: String,
    provider: String,
    name: String,
    status: String,
    secret: String,
    last4: String,
    fingerprint: String,
    created_at: Datetime,
    updated_at: Datetime,
}

/// The metadata-only projection. It has no field that could hold the secret.
#[derive(SurrealValue)]
struct ProviderKeyMetadataRecord {
    provider: String,
    name: String,
    status: String,
    last4: String,
    fingerprint: String,
    created_at: Datetime,
    updated_at: Datetime,
}

/// Existence probe: selects the record key only.
#[derive(SurrealValue)]
struct ProviderKeyIdRecord {
    record_id: String,
}

impl ProviderKeyRecord {
    fn into_metadata(self) -> ProviderKeyMetadata {
        ProviderKeyMetadata {
            provider: self.provider,
            name: self.name,
            status: self.status,
            last4: self.last4,
            fingerprint: self.fingerprint,
            created_at: self.created_at.to_string(),
            updated_at: self.updated_at.to_string(),
        }
    }
}

impl ProviderKeyMetadataRecord {
    fn into_metadata(self) -> ProviderKeyMetadata {
        ProviderKeyMetadata {
            provider: self.provider,
            name: self.name,
            status: self.status,
            last4: self.last4,
            fingerprint: self.fingerprint,
            created_at: self.created_at.to_string(),
            updated_at: self.updated_at.to_string(),
        }
    }
}

/// SurrealDB-backed [`ProviderKeyRepository`].
#[derive(Clone)]
pub struct SurrealProviderKeyRepository {
    core: SurrealCoreStore,
}

impl SurrealProviderKeyRepository {
    pub fn new(core: SurrealCoreStore) -> Self {
        Self { core }
    }

    fn id(record_id: &str) -> RecordId {
        RecordId::new(
            PROVIDER_KEY_TABLE,
            RecordIdKey::String(record_id.to_owned()),
        )
    }

    /// Record key names the owner, provider and key: uniqueness and owner
    /// scoping hold in the id itself, not in a query filter alone.
    fn record_key(owner_id: &str, provider: &str, name: &str) -> String {
        format!("{owner_id}\u{1f}{provider}\u{1f}{name}")
    }

    fn validate_owner(owner_id: &str) -> Result<()> {
        if owner_id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "provider key owner scope must not be empty".to_string(),
            ));
        }
        Ok(())
    }

    fn validate_key(owner_id: &str, provider: &str, name: &str) -> Result<()> {
        Self::validate_owner(owner_id)?;
        validate_provider_key_provider(provider)?;
        validate_provider_key_name(name)
    }
}

#[async_trait]
impl ProviderKeyRepository for SurrealProviderKeyRepository {
    async fn set_provider_key(
        &self,
        owner_id: &str,
        provider: &str,
        name: &str,
        secret: &Secret,
    ) -> Result<ProviderKeyMetadata> {
        Self::validate_key(owner_id, provider, name)?;
        let exposed = secret.expose_secret();
        validate_provider_key_secret(exposed)?;
        let record_id = Self::record_key(owner_id, provider, name);
        let rows: Vec<ProviderKeyRecord> = self
            .core
            .engine()
            .query_with(
                "UPSERT $id SET record_id = $record_id, owner_id = $owner, provider = $provider, \
                 name = $name, status = 'active', secret = $secret, last4 = $last4, \
                 fingerprint = $fingerprint, created_at = created_at ?? time::now(), \
                 updated_at = time::now() RETURN AFTER;",
                vec![
                    ("id", value(Self::id(&record_id))),
                    ("record_id", value(record_id)),
                    ("owner", value(owner_id.to_owned())),
                    ("provider", value(provider.to_owned())),
                    ("name", value(name.to_owned())),
                    ("secret", value(exposed.to_owned())),
                    ("last4", value(provider_key_last4(exposed))),
                    ("fingerprint", value(provider_key_fingerprint(exposed))),
                ],
            )
            .await
            .map_err(storage_error)?;
        rows.into_iter()
            .next()
            .map(ProviderKeyRecord::into_metadata)
            .ok_or_else(|| PhoenixError::Storage("provider key write returned no row".to_string()))
    }

    async fn get_provider_key(
        &self,
        owner_id: &str,
        provider: &str,
        name: &str,
    ) -> Result<Option<Secret>> {
        Self::validate_key(owner_id, provider, name)?;
        let rows: Vec<ProviderKeyRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;",
                vec![
                    (
                        "id",
                        value(Self::id(&Self::record_key(owner_id, provider, name))),
                    ),
                    ("owner", value(owner_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .next()
            .map(|record| Secret::new(record.secret)))
    }

    async fn list_provider_keys(
        &self,
        owner_id: &str,
        provider: &str,
    ) -> Result<Vec<ProviderKeyMetadata>> {
        Self::validate_owner(owner_id)?;
        validate_provider_key_provider(provider)?;
        let rows: Vec<ProviderKeyMetadataRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT provider, name, status, last4, fingerprint, created_at, updated_at \
                 FROM provider_key WHERE owner_id = $owner AND provider = $provider \
                 ORDER BY name ASC;",
                vec![
                    ("owner", value(owner_id.to_owned())),
                    ("provider", value(provider.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .map(ProviderKeyMetadataRecord::into_metadata)
            .collect())
    }

    async fn delete_provider_key(
        &self,
        owner_id: &str,
        provider: &str,
        name: &str,
    ) -> Result<bool> {
        Self::validate_key(owner_id, provider, name)?;
        let rows: Vec<ProviderKeyRecord> = self
            .core
            .engine()
            .query_with(
                "DELETE $id RETURN BEFORE;",
                vec![(
                    "id",
                    value(Self::id(&Self::record_key(owner_id, provider, name))),
                )],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn has_provider_key(&self, owner_id: &str, provider: &str, name: &str) -> Result<bool> {
        Self::validate_key(owner_id, provider, name)?;
        let rows: Vec<ProviderKeyIdRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT record_id FROM $id WHERE owner_id = $owner LIMIT 1;",
                vec![
                    (
                        "id",
                        value(Self::id(&Self::record_key(owner_id, provider, name))),
                    ),
                    ("owner", value(owner_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_surreal_engine::{SurrealConfig, SurrealEngine};

    async fn isolated_repository() -> (SurrealProviderKeyRepository, SurrealEngine, String) {
        let config = SurrealConfig::isolated_for_tests().expect(
            "an isolated external SurrealDB test store is required; \
             run through powershell/tests/Run-IsolatedDbTests.ps1",
        );
        let database = config.database.clone();
        let engine = SurrealEngine::open(&config)
            .await
            .expect("open the isolated external database");
        let repository = SurrealProviderKeyRepository::new(SurrealCoreStore::new(engine.clone()));
        (repository, engine, database)
    }

    /// Negative first: another owner sees nothing, not even metadata.
    #[tokio::test]
    async fn provider_keys_are_owner_scoped_and_metadata_never_carries_the_secret() {
        let (repository, engine, database) = isolated_repository().await;
        let secret = Secret::new("sk-live-round-trip-9876");

        let stored = repository
            .set_provider_key("owner-a", "openai", "primary", &secret)
            .await
            .expect("store the key");
        assert_eq!(stored.provider, "openai");
        assert_eq!(stored.name, "primary");
        assert_eq!(stored.status, "active");
        assert_eq!(stored.last4, "9876");
        assert!(!stored.fingerprint.contains("sk-live"));
        assert!(!stored.created_at.is_empty());
        let rendered = format!("{stored:?}");
        assert!(!rendered.contains("sk-live"), "{rendered}");

        // Owner B sees neither metadata nor the value and cannot delete A's key.
        assert!(repository
            .list_provider_keys("owner-b", "openai")
            .await
            .expect("list for b")
            .is_empty());
        assert!(repository
            .get_provider_key("owner-b", "openai", "primary")
            .await
            .expect("get for b")
            .is_none());
        assert!(!repository
            .has_provider_key("owner-b", "openai", "primary")
            .await
            .expect("has for b"));
        assert!(!repository
            .delete_provider_key("owner-b", "openai", "primary")
            .await
            .expect("delete for b"));

        // A resolves its own value and lists metadata only.
        let resolved = repository
            .get_provider_key("owner-a", "openai", "primary")
            .await
            .expect("get for a")
            .expect("exists");
        assert_eq!(resolved.expose_secret(), secret.expose_secret());
        assert!(repository
            .has_provider_key("owner-a", "openai", "primary")
            .await
            .expect("has for a"));
        let listed = repository
            .list_provider_keys("owner-a", "openai")
            .await
            .expect("list for a");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "primary");
        assert_eq!(listed[0].last4, "9876");

        // Delete is durable and idempotent.
        assert!(repository
            .delete_provider_key("owner-a", "openai", "primary")
            .await
            .expect("delete for a"));
        assert!(repository
            .get_provider_key("owner-a", "openai", "primary")
            .await
            .expect("get after delete")
            .is_none());
        assert!(repository
            .list_provider_keys("owner-a", "openai")
            .await
            .expect("list after delete")
            .is_empty());

        engine
            .remove_database(&database)
            .await
            .expect("remove isolated test database");
    }

    #[tokio::test]
    async fn re_setting_a_key_keeps_created_at_and_refreshes_the_value() {
        let (repository, engine, database) = isolated_repository().await;
        let first = repository
            .set_provider_key("owner", "openai", "rotating", &Secret::new("sk-first-0001"))
            .await
            .expect("first write");
        let second = repository
            .set_provider_key(
                "owner",
                "openai",
                "rotating",
                &Secret::new("sk-second-0002"),
            )
            .await
            .expect("second write");
        assert_eq!(second.created_at, first.created_at);
        assert_eq!(second.last4, "0002");
        assert_ne!(second.fingerprint, first.fingerprint);
        let resolved = repository
            .get_provider_key("owner", "openai", "rotating")
            .await
            .expect("resolve")
            .expect("exists");
        assert_eq!(resolved.expose_secret(), "sk-second-0002");

        // Unknown provider/name are empty answers, never errors.
        assert!(repository
            .list_provider_keys("owner", "not-a-provider")
            .await
            .expect("unknown provider list")
            .is_empty());
        assert!(!repository
            .delete_provider_key("owner", "openai", "missing")
            .await
            .expect("unknown name delete"));

        engine
            .remove_database(&database)
            .await
            .expect("remove isolated test database");
    }

    #[tokio::test]
    async fn invalid_input_is_rejected_before_it_touches_the_store() {
        let (repository, engine, database) = isolated_repository().await;
        for outcome in [
            repository
                .set_provider_key("", "openai", "name", &Secret::new("sk-x-0001"))
                .await,
            repository
                .set_provider_key("owner", "", "name", &Secret::new("sk-x-0001"))
                .await,
            repository
                .set_provider_key("owner", "openai", "", &Secret::new("sk-x-0001"))
                .await,
            repository
                .set_provider_key("owner", "openai", "name", &Secret::new("  "))
                .await,
        ] {
            assert!(
                matches!(&outcome, Err(PhoenixError::Invalid(_))),
                "{outcome:?}"
            );
        }
        engine
            .remove_database(&database)
            .await
            .expect("remove isolated test database");
    }
}
