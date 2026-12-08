//! Permission posture of the boot schema.
//!
//! Phoenix has no SurrealDB record-access user: the application signs in as
//! root, which bypasses table permissions, and `$auth.owner` is never bound.
//! Provisioning a record user would mean inventing an access method, so the
//! negative property is asserted from the schema metadata itself: after the
//! real boot migrations run, every table must carry an explicit permission
//! posture and none may keep SurrealDB's implicit or explicit FULL default.
//!
//! Requires the isolated external store: `PHOENIX_TEST_SURREAL_ENDPOINT`
//! plus optional `PHOENIX_SURREAL_USERNAME`/`PHOENIX_SURREAL_PASSWORD`. Run it
//! through `powershell/tests/Run-IsolatedDbTests.ps1`; a missing endpoint is a
//! hard failure, never a skip.

use std::error::Error;

use phoenix_storage_surrealdb::{SurrealConfig, SurrealEndpoint, SurrealEngine};
use serde_json::Value;

type TestResult = Result<(), Box<dyn Error>>;

const OWNER_SCOPED_GRANT: &str =
    "PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner";

/// Highest-risk tables from the permission inventory: pairing and invite
/// tokens, the auth signing key, credential hashes, capability grants and the
/// tables that were explicitly `PERMISSIONS FULL`.
const HIGHEST_RISK_TABLES: &[&str] = &[
    "phoenix_peer_pairing",
    "kv",
    "auth_user",
    "auth_session",
    "personal_access_token",
    "phoenix_peer_invite",
    "phoenix_meta",
    "scope_grant",
    "brain_file",
    "brain_proposal",
    "recipe_runs",
];

fn isolated_config() -> Result<SurrealConfig, String> {
    let url = std::env::var("PHOENIX_TEST_SURREAL_ENDPOINT").map_err(|_| {
        "set PHOENIX_TEST_SURREAL_ENDPOINT to the isolated external SurrealDB ws:// endpoint"
            .to_string()
    })?;
    Ok(SurrealConfig {
        endpoint: SurrealEndpoint::Remote { url },
        // A unique namespace keeps parallel sessions on the shared test store
        // from reading or overwriting each other's schema.
        namespace: format!("phoenix_permissions_{}", uuid::Uuid::new_v4().simple()),
        database: "test".to_string(),
        username: std::env::var("PHOENIX_SURREAL_USERNAME").ok(),
        password: std::env::var("PHOENIX_SURREAL_PASSWORD").ok(),
    })
}

async fn query_one(engine: &SurrealEngine, statement: &str) -> Result<Value, Box<dyn Error>> {
    let value: surrealdb::types::Value = engine
        .db()
        .query(statement)
        .await?
        .check()?
        .take(0)?;
    Ok(value.into_json_value())
}

fn table_definition<'a>(tables: &'a serde_json::Map<String, Value>, table: &str) -> Result<&'a str, String> {
    tables
        .get(table)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("table `{table}` is missing from INFO FOR DB"))
}

#[tokio::test]
async fn no_table_keeps_an_implicit_or_explicit_full_default() -> TestResult {
    let config = isolated_config()?;
    let engine = SurrealEngine::open(&config).await?;
    let info = query_one(&engine, "INFO FOR DB;").await?;
    let Some(tables) = info.get("tables").and_then(Value::as_object) else {
        return Err("INFO FOR DB returned no tables object".into());
    };
    assert!(!tables.is_empty(), "the boot schema defined no tables");

    let mut owner_scoped = 0usize;
    for (table, definition) in tables {
        let Some(definition) = definition.as_str() else {
            return Err(format!("table `{table}` has no textual definition").into());
        };
        assert!(
            !definition.contains("PERMISSIONS FULL"),
            "table `{table}` keeps FULL access: {definition}"
        );
        if definition.contains(OWNER_SCOPED_GRANT) {
            owner_scoped += 1;
        } else {
            assert!(
                definition.contains("PERMISSIONS NONE"),
                "table `{table}` has no explicit permission posture: {definition}"
            );
        }
    }
    assert_eq!(
        owner_scoped, 20,
        "exactly the reviewed owner predicates may stay owner scoped"
    );

    for table in HIGHEST_RISK_TABLES {
        let definition = table_definition(tables, table)?;
        assert!(
            definition.contains("PERMISSIONS NONE"),
            "highest-risk table `{table}` is not deny-by-default: {definition}"
        );
    }

    // 0099 silently changed two changefeeds; 0109 restores the pre-0099
    // values. The pinned SurrealDB normalizes durations (`1w` = 7d,
    // `4w2d` = 30d), so the assertions use the normalized spelling.
    let memory_item = table_definition(tables, "memory_item")?;
    assert!(
        memory_item.contains("CHANGEFEED 1w"),
        "memory_item must keep its original 7d changefeed, not 0099's 30d: {memory_item}"
    );
    let project = table_definition(tables, "project")?;
    assert!(
        project.contains("CHANGEFEED 4w2d"),
        "project must keep the 30d changefeed 0099 dropped: {project}"
    );

    Ok(())
}
