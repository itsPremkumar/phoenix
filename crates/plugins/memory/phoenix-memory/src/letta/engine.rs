use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde_json::Value;
use surrealdb::engine::any::Any;
use surrealdb::opt::auth::Root;
use surrealdb::Surreal;

use crate::letta::config::{SurrealConfig, SurrealEndpoint};
use crate::letta::error::{LettaError, LettaResult};

pub type Db = Surreal<Any>;

#[derive(Clone)]
pub struct SurrealEngine {
    db: Arc<Db>,
}

impl SurrealEngine {
    pub fn from_shared_db(db: Db) -> Self {
        Self { db: Arc::new(db) }
    }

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

    pub async fn open_in_memory() -> LettaResult<Self> {
        Self::open(&SurrealConfig {
            endpoint: SurrealEndpoint::Memory,
            ..SurrealConfig::default()
        })
        .await
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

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

    pub async fn query<T>(&self, statement: &str) -> LettaResult<Vec<T>>
    where
        T: DeserializeOwned,
    {
        self.query_with(statement, Value::Null).await
    }

    pub async fn query_with<T>(&self, statement: &str, params: Value) -> LettaResult<Vec<T>>
    where
        T: DeserializeOwned,
    {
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

    pub async fn upsert(&self, table: &str, key: &str, content: Value) -> LettaResult<()> {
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

    pub async fn health_check(&self) -> LettaResult<()> {
        self.query_with::<i64>("RETURN 1;", Value::Null)
            .await
            .map(|_| ())
            .map_err(|error| {
                LettaError::Storage(format!("the datastore is not answering: {error}"))
            })
    }
}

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

async fn connect(endpoint: &SurrealEndpoint) -> LettaResult<Db> {
    use surrealdb::engine::any::connect;

    connect(endpoint.as_url())
        .await
        .map_err(|error| LettaError::Storage(format!("cannot open the datastore: {error}")))
}
