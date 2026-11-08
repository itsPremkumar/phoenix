//! The datastore.
//!
//! This is the layer's own engine, and it is deliberately narrow. SurrealDB is a
//! different query language from SQL, so a generic "run this string" abstraction
//! would be a lie. What the layer needs is four things:
//!
//! * a way to open the datastore and select the namespace and the database;
//! * a way to apply the schema, idempotently, on every open;
//! * a way to run a statement and get typed records back;
//! * a way to write and delete one record by its key.
//!
//! That is what this module provides, and the domain code above it never touches
//! a SurrealQL string except through these functions.
//!
//! # Two rules
//!
//! 1. **A record key is never written into a query string.** Phoenix's identifiers
//!    are hexadecimal digests, and a digest is safe to interpolate — but a *label*
//!    is not, and a label is what a caller passes. So the key is always bound as a
//!    parameter or passed through the SDK's typed entry points, which escape it.
//! 2. **A per-statement failure is a failure.** SurrealDB reports a bad statement
//!    in the result set rather than in the outer `Result`, so every query is
//!    checked before its value is read.
//!
//! # Shared primary connection
//!
//! Standalone compatibility commands can still open this adapter from configuration. The
//! server instead wraps the already-open Phoenix SurrealDB handle, so local SurrealKV is opened
//! once and remote connections share the same authenticated session. Letta's tables remain
//! domain-owned and namespaced; the adapter does not open an adjacent database.

use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde_json::Value;
use surrealdb::engine::any::Any;
use surrealdb::opt::auth::Root;
use surrealdb::Surreal;

use crate::letta::config::{SurrealConfig, SurrealEndpoint};
use crate::letta::error::{LettaError, LettaResult};

/// The shared handle to a SurrealDB datastore.
pub type Db = Surreal<Any>;

/// A SurrealDB datastore with the layer's schema applied.
#[derive(Clone)]
pub struct SurrealEngine {
    db: Arc<Db>,
}

impl SurrealEngine {
    /// Wrap the already-selected SurrealDB connection owned by Phoenix's primary storage
    /// engine. The handle retains the namespace/database selected by its owner; this adapter
    /// applies only Letta's idempotent, namespaced schema and never opens another datastore.
    pub fn from_shared_db(db: Db) -> Self {
        Self { db: Arc::new(db) }
    }

    /// Open the datastore described by `config` and bring the schema up to date.
    ///
    /// The schema is applied on every open. Every statement in it is idempotent,
    /// so this is cheap on an existing database and never destroys data.
    pub async fn open(config: &SurrealConfig) -> LettaResult<Self> {
        config.validate()?;
        let db = connect(&config.endpoint).await?;

        if let (Some(username), Some(password)) = (&config.username, &config.password) {
            db.signin(Root {
                username: username.clone(),
                password: password.clone(),
            })
            .await
            .map_err(|error| {
                LettaError::Storage(format!("the datastore refused the sign-in: {error}"))
            })?;
        }

        db.use_ns(config.namespace.clone())
            .use_db(config.database.clone())
            .await
            .map_err(|error| LettaError::Storage(format!("cannot select the database: {error}")))?;

        let engine = Self { db: Arc::new(db) };
        engine.apply_schema().await?;
        Ok(engine)
    }

    /// Open an in-memory datastore. Used by the tests.
    pub async fn open_in_memory() -> LettaResult<Self> {
        Self::open(&SurrealConfig {
            endpoint: SurrealEndpoint::Memory,
            ..SurrealConfig::default()
        })
        .await
    }

    /// The underlying handle, for the code that needs the SDK directly.
    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Apply the layer's schema.
    ///
    /// A statement that fails is an error: a half-applied schema is worse than
    /// none, because the next write would fail against a table that does not exist.
    pub async fn apply_schema(&self) -> LettaResult<()> {
        for statement in crate::letta::schema::all_statements() {
            self.db
                .query(statement)
                .await
                .map_err(|error| {
                    LettaError::Storage(format!("schema statement failed: {error}\n{statement}"))
                })?
                .check()
                .map_err(|error| {
                    LettaError::Storage(format!("schema statement failed: {error}\n{statement}"))
                })?;
        }
        Ok(())
    }

    /// Run a statement and return the records it produced.
    pub async fn query<T>(&self, statement: &str) -> LettaResult<Vec<T>>
    where
        T: DeserializeOwned,
    {
        self.query_with(statement, Value::Null).await
    }

    /// Run a statement with bound parameters and return the records it produced.
    ///
    /// The parameters are a JSON object. A JSON object is bound as the query's
    /// variables, and every value in it is escaped by the engine, so a label that
    /// contains a quote is data and not syntax.
    pub async fn query_with<T>(&self, statement: &str, params: Value) -> LettaResult<Vec<T>>
    where
        T: DeserializeOwned,
    {
        // SurrealDB 4 rejects a Null variables payload ("Invalid variables type:
        // Null"), so a parameterless statement must not bind at all.
        let result = if params.is_null() {
            self.db.query(statement).await
        } else {
            self.db.query(statement).bind(params).await
        };
        let mut response = result.map_err(|error| {
            LettaError::Storage(format!("the query failed: {error}\n{statement}"))
        })?;
        response = response.check().map_err(|error| {
            LettaError::Storage(format!("the query failed: {error}\n{statement}"))
        })?;
        let value: Option<Value> = response.take(0).map_err(|error| {
            LettaError::Storage(format!(
                "the query returned nothing usable: {error}\n{statement}"
            ))
        })?;
        into_rows(value.unwrap_or(Value::Null))
    }

    /// Run a statement and return the first record, if there is one.
    pub async fn query_one<T>(&self, statement: &str, params: Value) -> LettaResult<Option<T>>
    where
        T: DeserializeOwned,
    {
        Ok(self
            .query_with::<T>(statement, params)
            .await?
            .into_iter()
            .next())
    }

    /// Write one record.
    ///
    /// The write is an upsert, so a record written again is updated in place
    /// rather than duplicated.
    pub async fn upsert(&self, table: &str, key: &str, content: Value) -> LettaResult<()> {
        // SurrealDB tells NONE (an omitted field) apart from NULL. A field typed
        // `option<T>` rejects an explicit NULL, so a JSON null in the body is
        // dropped here: under the full-replace `.content()` an absent field is
        // NONE, which is exactly what "no value" must mean.
        let content = match content {
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .filter(|(_, value)| !value.is_null())
                    .collect(),
            ),
            other => other,
        };
        let _: Option<Value> = self
            .db
            .upsert((table, key.to_string()))
            .content(content)
            .await
            .map_err(|error| {
                LettaError::Storage(format!("cannot write a `{table}` record: {error}"))
            })?;
        Ok(())
    }

    /// Read one record.
    pub async fn select_one(&self, table: &str, key: &str) -> LettaResult<Option<Value>> {
        let value: Option<Value> =
            self.db
                .select((table, key.to_string()))
                .await
                .map_err(|error| {
                    LettaError::Storage(format!("cannot read a `{table}` record: {error}"))
                })?;
        Ok(value)
    }

    /// Remove one record.
    pub async fn delete(&self, table: &str, key: &str) -> LettaResult<()> {
        let _: Option<Value> = self
            .db
            .delete((table, key.to_string()))
            .await
            .map_err(|error| {
                LettaError::Storage(format!("cannot delete a `{table}` record: {error}"))
            })?;
        Ok(())
    }

    /// Run a statement for its effect, and ignore the records.
    pub async fn execute(&self, statement: &str) -> LettaResult<()> {
        self.db
            .query(statement)
            .await
            .map_err(|error| {
                LettaError::Storage(format!("the statement failed: {error}\n{statement}"))
            })?
            .check()
            .map_err(|error| {
                LettaError::Storage(format!("the statement failed: {error}\n{statement}"))
            })?;
        Ok(())
    }

    /// Check that the datastore answers.
    pub async fn health_check(&self) -> LettaResult<()> {
        self.query_with::<i64>("RETURN 1;", Value::Null)
            .await
            .map(|_| ())
            .map_err(|error| {
                LettaError::Storage(format!("the datastore is not answering: {error}"))
            })
    }
}

/// Turn a query result into rows.
///
/// A statement that returns a list gives a list, and a statement that returns one
/// thing gives one row. The difference is not worth a separate code path at every
/// call site.
fn into_rows<T>(value: Value) -> LettaResult<Vec<T>>
where
    T: DeserializeOwned,
{
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .into_iter()
            .map(|item| {
                serde_json::from_value(item)
                    .map_err(|error| LettaError::Storage(format!("cannot read a record: {error}")))
            })
            .collect(),
        other => serde_json::from_value(other)
            .map(|row| vec![row])
            .map_err(|error| LettaError::Storage(format!("cannot read a record: {error}"))),
    }
}

/// Open a datastore without selecting a namespace or applying the schema.
async fn connect(endpoint: &SurrealEndpoint) -> LettaResult<Db> {
    use surrealdb::engine::any::connect;

    connect(endpoint.as_url())
        .await
        .map_err(|error| LettaError::Storage(format!("cannot open the datastore: {error}")))
}
