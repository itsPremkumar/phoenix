//! Shared SurrealDB plumbing for the two swarm store layers
//! (`storage::SurrealSwarmStore` and `swarms::store::SurrealSwarmsStore`).
//! Both layers previously carried byte-identical copies of these helpers; the
//! error mapping stays per-layer (each store maps into its own error type).
#![cfg(feature = "surrealdb")]

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde::Serialize;
use surrealdb::types::SurrealValue;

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

/// Raw content upsert by record id; the owning store maps the error type.
pub(crate) async fn upsert_raw<T: Serialize + Clone + SurrealValue>(
    db: &surrealdb::Surreal<surrealdb::engine::any::Any>,
    table: &str,
    id: &str,
    data: &T,
) -> surrealdb::Result<()> {
    let resp = db
        .query("UPSERT type::record($t, $id) CONTENT $data RETURN AFTER")
        .bind(("t", table))
        .bind(("id", id))
        .bind(("data", data.clone()))
        .await?;
    resp.check()?;
    Ok(())
}

/// A prefixed table/index name for the owning store.
pub(crate) fn prefixed(table_prefix: &str, name: &str) -> String {
    format!("{table_prefix}{name}")
}
