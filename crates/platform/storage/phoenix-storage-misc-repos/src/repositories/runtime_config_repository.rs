use crate::{engine::value, SurrealCoreStore};
use crate::{RuntimeConfigAuditRow, RuntimeConfigRepository, RuntimeConfigRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};
use uuid::Uuid;

const CONFIG_TABLE: &str = "runtime_config";
const AUDIT_TABLE: &str = "runtime_config_audit";
/// One audit page is bounded so a caller cannot ask for an unbounded scan.
pub const MAX_CONFIG_AUDIT_LIMIT: usize = 500;

#[derive(Debug, Clone, SurrealValue)]
struct RuntimeConfigRecord {
    record_id: String,
    owner_id: String,
    section: String,
    value: surrealdb::types::Value,
    version: i64,
    source: String,
    updated_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct RuntimeConfigAuditRecord {
    record_id: String,
    owner_id: String,
    actor: String,
    action: String,
    section: String,
    from_version: i64,
    to_version: i64,
    diff_summary: String,
    at: Datetime,
}

/// SurrealDB runtime-configuration store.
///
/// Writes are optimistic and audited: `put_runtime_config` updates the section
/// and creates its audit row inside one engine transaction, so a committed
/// version always has exactly one audit entry and a rejected stale write leaves
/// neither behind. Audit rows are only ever created (there is no update or
/// delete path).
#[derive(Clone)]
pub struct SurrealRuntimeConfigRepository {
    core: SurrealCoreStore,
}

impl SurrealRuntimeConfigRepository {
    pub fn new(core: SurrealCoreStore) -> Self {
        Self { core }
    }

    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, RecordIdKey::String(key.to_owned()))
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: RuntimeConfigRecord) -> RuntimeConfigRow {
        RuntimeConfigRow {
            record_id: record.record_id,
            owner_id: record.owner_id,
            section: record.section,
            value: record.value.into_json_value(),
            version: record.version,
            source: record.source,
            updated_at: record.updated_at.to_string(),
        }
    }

    fn audit_row(record: RuntimeConfigAuditRecord) -> RuntimeConfigAuditRow {
        RuntimeConfigAuditRow {
            record_id: record.record_id,
            owner_id: record.owner_id,
            actor: record.actor,
            action: record.action,
            section: record.section,
            from_version: record.from_version,
            to_version: record.to_version,
            diff_summary: record.diff_summary,
            at: record.at.to_string(),
        }
    }
}

fn query_error(error: impl std::fmt::Display) -> crate::SurrealError {
    crate::SurrealError::Query(error.to_string())
}

/// A value-free description of what a write changed.
///
/// Only key names and their added/removed/changed direction are recorded, so
/// an audit row can never leak a configuration value.
fn diff_summary(previous: Option<&serde_json::Value>, next: &serde_json::Value) -> String {
    let Some(previous) = previous else {
        return format!("created {}", keys_summary(next));
    };
    let mut changes: Vec<String> = Vec::new();
    match (previous.as_object(), next.as_object()) {
        (Some(previous), Some(next)) => {
            for key in next.keys() {
                match previous.get(key) {
                    None => changes.push(format!("+{key}")),
                    Some(old) if next.get(key) != Some(old) => changes.push(key.clone()),
                    Some(_) => {}
                }
            }
            for key in previous.keys() {
                if !next.contains_key(key) {
                    changes.push(format!("-{key}"));
                }
            }
            changes.sort();
        }
        _ => {
            if previous != next {
                changes.push("value".to_string());
            }
        }
    }
    if changes.is_empty() {
        "value unchanged".to_string()
    } else {
        format!("changed keys [{}]", changes.join(", "))
    }
}

fn keys_summary(value: &serde_json::Value) -> String {
    match value.as_object() {
        Some(object) if !object.is_empty() => {
            let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
            keys.sort_unstable();
            format!("keys [{}]", keys.join(", "))
        }
        _ => "value".to_string(),
    }
}

#[async_trait]
impl RuntimeConfigRepository for SurrealRuntimeConfigRepository {
    async fn list_runtime_config(&self, scope: &str) -> Result<Vec<RuntimeConfigRow>> {
        let rows: Vec<RuntimeConfigRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM runtime_config WHERE owner_id = $owner ORDER BY section ASC;",
                vec![("owner", value(scope.to_owned()))],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn get_runtime_config(
        &self,
        scope: &str,
        section: &str,
    ) -> Result<Option<RuntimeConfigRow>> {
        let rows: Vec<RuntimeConfigRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM runtime_config WHERE owner_id = $owner AND section = $section LIMIT 1;",
                vec![
                    ("owner", value(scope.to_owned())),
                    ("section", value(section.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn put_runtime_config(
        &self,
        scope: &str,
        section: &str,
        new_value: &serde_json::Value,
        expected_version: Option<i64>,
        source: &str,
        actor: &str,
    ) -> Result<RuntimeConfigRow> {
        if !new_value.is_object() {
            return Err(PhoenixError::Invalid(
                "runtime config values must be JSON objects".into(),
            ));
        }
        if scope.is_empty() || section.is_empty() {
            return Err(PhoenixError::Invalid(
                "runtime config scope and section must not be empty".into(),
            ));
        }
        let scope = scope.to_owned();
        let section = section.to_owned();
        let conflict_section = section.clone();
        let new_value = new_value.clone();
        let source = source.to_owned();
        let actor = actor.to_owned();
        let outcome = self
            .core
            .engine()
            .transaction_with_retry(move || {
                let scope = scope.clone();
                let section = section.clone();
                let new_value = new_value.clone();
                let source = source.clone();
                let actor = actor.clone();
                move |transaction| {
                    Box::pin(async move {
                        let record_id = format!("{scope}:{section}");
                        let id = Self::id(CONFIG_TABLE, &record_id);
                        let mut response = transaction
                            .query("SELECT * FROM $id LIMIT 1;")
                            .bind(("id", value(id.clone())))
                            .await
                            .map_err(query_error)?
                            .check()
                            .map_err(query_error)?;
                        let existing = response
                            .take::<Vec<RuntimeConfigRecord>>(0)
                            .map_err(query_error)?
                            .into_iter()
                            .next();
                        let current_version = existing.as_ref().map(|row| row.version).unwrap_or(0);
                        if let Some(expected) = expected_version {
                            if expected != current_version {
                                // Nothing was written; the caller maps this to
                                // `PhoenixError::Conflict` after the commit.
                                return Ok(None);
                            }
                        }
                        let next_version = current_version + 1;
                        let previous_value = existing
                            .as_ref()
                            .map(|row| row.value.clone().into_json_value());
                        let diff_summary = diff_summary(previous_value.as_ref(), &new_value);
                        let now = Datetime::now();
                        let record = RuntimeConfigRecord {
                            record_id: record_id.clone(),
                            owner_id: scope.clone(),
                            section: section.clone(),
                            value: value(new_value.clone()),
                            version: next_version,
                            source: source.clone(),
                            updated_at: now,
                        };
                        transaction
                            .query("UPSERT $id CONTENT $record;")
                            .bind(("id", value(id)))
                            .bind(("record", value(record.clone())))
                            .await
                            .map_err(query_error)?
                            .check()
                            .map_err(query_error)?;
                        let audit_record_id =
                            format!("{record_id}:{next_version}:{}", Uuid::new_v4());
                        let audit = RuntimeConfigAuditRecord {
                            record_id: audit_record_id.clone(),
                            owner_id: scope.clone(),
                            actor: actor.clone(),
                            action: "config.write".into(),
                            section: section.clone(),
                            from_version: current_version,
                            to_version: next_version,
                            diff_summary,
                            at: now,
                        };
                        transaction
                            .query("CREATE $id CONTENT $record;")
                            .bind(("id", value(Self::id(AUDIT_TABLE, &audit_record_id))))
                            .bind(("record", value(audit)))
                            .await
                            .map_err(query_error)?
                            .check()
                            .map_err(query_error)?;
                        Ok(Some(record))
                    })
                }
            })
            .await;
        match outcome {
            Ok(Some(record)) => Ok(Self::row(record)),
            Ok(None) => Err(PhoenixError::Conflict(format!(
                "runtime config `{conflict_section}` changed: expected version {}, current version is newer",
                expected_version.unwrap_or_default()
            ))),
            Err(error) => Err(Self::storage_error(error)),
        }
    }

    async fn append_config_audit(&self, entry: &RuntimeConfigAuditRow) -> Result<()> {
        if entry.owner_id.is_empty() {
            return Err(PhoenixError::Invalid(
                "runtime config audit owner scope must not be empty".into(),
            ));
        }
        let record_id = if entry.record_id.is_empty() {
            format!(
                "{}:{}:{}:{}",
                entry.owner_id,
                entry.section,
                entry.to_version,
                Uuid::new_v4()
            )
        } else {
            entry.record_id.clone()
        };
        let at = if entry.at.is_empty() {
            Datetime::now()
        } else {
            entry.at.parse::<Datetime>().map_err(|error| {
                PhoenixError::Invalid(format!(
                    "invalid runtime config audit timestamp `{}`: {error}",
                    entry.at
                ))
            })?
        };
        let record = RuntimeConfigAuditRecord {
            record_id: record_id.clone(),
            owner_id: entry.owner_id.clone(),
            actor: entry.actor.clone(),
            action: entry.action.clone(),
            section: entry.section.clone(),
            from_version: entry.from_version,
            to_version: entry.to_version,
            diff_summary: entry.diff_summary.clone(),
            at,
        };
        self.core
            .engine()
            .execute_with(
                "CREATE $id CONTENT $record;",
                vec![
                    ("id", value(Self::id(AUDIT_TABLE, &record_id))),
                    ("record", value(record)),
                ],
            )
            .await
            .map_err(Self::storage_error)
    }

    async fn list_config_audit(
        &self,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<RuntimeConfigAuditRow>> {
        let limit = limit.min(MAX_CONFIG_AUDIT_LIMIT) as i64;
        let rows: Vec<RuntimeConfigAuditRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM runtime_config_audit WHERE owner_id = $owner ORDER BY at DESC, record_id DESC LIMIT $limit;",
                vec![
                    ("owner", value(scope.to_owned())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::audit_row).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_surreal_engine::config::DatabaseSettings;
    use phoenix_surreal_engine::SurrealConfig;
    use std::path::Path;

    async fn isolated_repository() -> (
        SurrealRuntimeConfigRepository,
        phoenix_surreal_engine::SurrealEngine,
        String,
    ) {
        let mut settings = DatabaseSettings {
            namespace: "phoenix_test".into(),
            database: format!("runtime_config_{}", uuid::Uuid::new_v4().simple()),
            ..Default::default()
        };
        if settings.endpoint.is_none() && settings.path.is_none() {
            settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
            if settings.endpoint.is_none() {
                let endpoints =
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../config/endpoints.json");
                if let Ok(content) = std::fs::read_to_string(endpoints) {
                    let value: serde_json::Value =
                        serde_json::from_str(&content).expect("endpoints config is valid JSON");
                    let host = value["host"].as_str().expect("endpoint host is configured");
                    let port = value["surreal"]
                        .as_u64()
                        .expect("SurrealDB port is configured");
                    settings.endpoint = Some(format!("ws://{host}:{port}"));
                }
            }
        }
        settings
            .apply_env_overrides()
            .expect("resolve external database settings");
        settings
            .resolve_credentials()
            .expect("resolve database credentials");
        let config =
            SurrealConfig::from_settings(&settings).expect("configured external SurrealDB");
        assert!(
            matches!(
                config.endpoint,
                phoenix_surreal_engine::config::SurrealEndpoint::Remote { .. }
            ),
            "runtime config storage tests require the configured external SurrealDB service"
        );
        let database = settings.database.clone();
        let engine = phoenix_surreal_engine::SurrealEngine::open(&config)
            .await
            .expect("open isolated external database");
        let repository = SurrealRuntimeConfigRepository::new(SurrealCoreStore::new(engine.clone()));
        (repository, engine, database)
    }

    fn audit_entry(index: usize, at: &str) -> RuntimeConfigAuditRow {
        RuntimeConfigAuditRow {
            record_id: format!("audit-{index}"),
            owner_id: "owner-a".into(),
            actor: "operator".into(),
            action: "provider_key.add".into(),
            section: "providers".into(),
            from_version: index as i64,
            to_version: index as i64 + 1,
            diff_summary: format!("entry {index}"),
            at: at.into(),
        }
    }

    #[test]
    fn diff_summary_names_keys_without_values() {
        let previous = serde_json::json!({"model": "old-model", "removed": true});
        let next = serde_json::json!({"model": "new-model", "added": 1});
        let summary = diff_summary(Some(&previous), &next);
        assert_eq!(summary, "changed keys [+added, -removed, model]");
        assert!(!summary.contains("old-model"));
        assert!(!summary.contains("new-model"));

        assert_eq!(diff_summary(None, &next), "created keys [added, model]");
        assert_eq!(diff_summary(Some(&next), &next), "value unchanged");
        assert_eq!(
            diff_summary(Some(&serde_json::json!(1)), &serde_json::json!(2)),
            "changed keys [value]"
        );
    }

    #[tokio::test]
    async fn runtime_config_round_trip_and_stale_version_are_rejected() {
        let (repository, engine, database) = isolated_repository().await;

        let first = repository
            .put_runtime_config(
                "owner-a",
                "models",
                &serde_json::json!({"default": "m1"}),
                None,
                "admin",
                "operator",
            )
            .await
            .expect("first write");
        assert_eq!(first.version, 1);
        assert_eq!(first.owner_id, "owner-a");
        assert_eq!(first.value["default"], "m1");
        assert!(!first.updated_at.is_empty());

        let second = repository
            .put_runtime_config(
                "owner-a",
                "models",
                &serde_json::json!({"default": "m2"}),
                Some(1),
                "admin",
                "operator",
            )
            .await
            .expect("versioned write");
        assert_eq!(second.version, 2);

        let stale = repository
            .put_runtime_config(
                "owner-a",
                "models",
                &serde_json::json!({"default": "stale"}),
                Some(1),
                "admin",
                "operator",
            )
            .await;
        assert!(matches!(stale, Err(PhoenixError::Conflict(_))));

        let loaded = repository
            .get_runtime_config("owner-a", "models")
            .await
            .expect("read")
            .expect("exists");
        assert_eq!(loaded.version, 2);
        assert_eq!(loaded.value["default"], "m2");

        repository
            .put_runtime_config(
                "owner-a",
                "providers",
                &serde_json::json!({"enabled": true}),
                None,
                "file",
                "watcher",
            )
            .await
            .expect("second section");
        let all = repository
            .list_runtime_config("owner-a")
            .await
            .expect("list");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].section, "models");
        assert_eq!(all[1].section, "providers");

        assert!(repository
            .get_runtime_config("owner-a", "missing")
            .await
            .expect("missing read")
            .is_none());
        assert!(repository
            .list_runtime_config("owner-b")
            .await
            .expect("empty list")
            .is_empty());

        // The stale write wrote neither a row nor an audit entry.
        let audit = repository
            .list_config_audit("owner-a", 10)
            .await
            .expect("audit list");
        assert_eq!(audit.len(), 3);
        let version_two = audit
            .iter()
            .find(|row| row.section == "models" && row.to_version == 2)
            .expect("update audit entry");
        assert_eq!(version_two.from_version, 1);
        assert_eq!(version_two.actor, "operator");
        assert_eq!(version_two.action, "config.write");
        assert!(version_two.diff_summary.contains("default"));
        assert!(
            !version_two.diff_summary.contains("m2"),
            "diff summaries must never carry values"
        );
        let created = audit
            .iter()
            .find(|row| row.section == "models" && row.to_version == 1)
            .expect("create audit entry");
        assert_eq!(created.from_version, 0);
        assert!(created.diff_summary.contains("default"));

        engine
            .remove_database(&database)
            .await
            .expect("remove isolated test database");
    }

    #[tokio::test]
    async fn config_audit_is_newest_first_limited_and_scope_isolated() {
        let (repository, engine, database) = isolated_repository().await;

        for (index, at) in [
            "2026-12-06T00:00:01Z",
            "2026-12-06T00:00:02Z",
            "2026-12-06T00:00:03Z",
        ]
        .iter()
        .enumerate()
        {
            repository
                .append_config_audit(&audit_entry(index, at))
                .await
                .expect("append audit entry");
        }
        let mut other_scope = audit_entry(9, "2026-12-06T00:00:09Z");
        other_scope.owner_id = "owner-b".into();
        other_scope.record_id = "audit-other".into();
        repository
            .append_config_audit(&other_scope)
            .await
            .expect("append other scope");

        let page = repository
            .list_config_audit("owner-a", 2)
            .await
            .expect("audit page");
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].record_id, "audit-2");
        assert_eq!(page[1].record_id, "audit-1");

        let all = repository
            .list_config_audit("owner-a", 10)
            .await
            .expect("all audit entries");
        assert_eq!(all.len(), 3);
        assert_eq!(all[2].record_id, "audit-0");
        assert!(repository
            .list_config_audit("owner-a", 0)
            .await
            .expect("empty page")
            .is_empty());

        engine
            .remove_database(&database)
            .await
            .expect("remove isolated test database");
    }
}
