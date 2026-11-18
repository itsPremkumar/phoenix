//! Shared SurrealDB plumbing for the two swarm store layers
//! (`storage::SurrealSwarmStore` and `swarms::store::SurrealSwarmsStore`).
//! Both layers previously carried byte-identical copies of these helpers; the
//! error mapping stays per-layer (each store maps into its own error type).
#![cfg(feature = "surrealdb")]

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde::Serialize;
use surrealdb::engine::any::Any;
use surrealdb::types::SurrealValue;
use surrealdb::Surreal;

#[derive(Debug, Clone, Deserialize, Serialize, SurrealValue)]
pub(crate) struct SchemaVersionRecord {
    pub version: u32,
}

/// Raw query-result lift: check + take the first result set.
pub(crate) async fn many_raw<T: DeserializeOwned + SurrealValue>(
    resp: surrealdb::IndexedResults,
) -> surrealdb::Result<Vec<T>> {
    let mut resp = resp.check()?;
    let v: Vec<T> = resp.take(0)?;
    Ok(v)
}

/// Raw optional-single lift over `many_raw`.
pub(crate) async fn one_raw<T: DeserializeOwned + SurrealValue>(
    resp: surrealdb::IndexedResults,
) -> surrealdb::Result<Option<T>> {
    Ok(many_raw::<T>(resp).await?.into_iter().next())
}

/// A prefixed table/index name for the owning store.
pub(crate) fn prefixed(table_prefix: &str, name: &str) -> String {
    format!("{table_prefix}{name}")
}

/// In-memory SurrealDB handle bound to `namespace`/`db_name` (ephemeral by design).
pub(crate) async fn connect_memory_db(
    namespace: &str,
    db_name: &str,
) -> surrealdb::Result<Surreal<Any>> {
    let db = surrealdb::engine::any::connect("mem://").await?;
    db.use_ns(namespace).await?;
    db.use_db(db_name).await?;
    Ok(db)
}
