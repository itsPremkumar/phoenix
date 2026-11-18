use std::fmt::Display;

use phoenix_storage_surrealdb::engine::SurrealEngine;
use rig_core::DynModel;
use rig_core::operation::Embedding as EmbeddingOperation;
use rig_core::{
    Embed,
    embeddings::Embedding,
    vector_store::{
        InsertDocuments, VectorSearchIdResult, VectorSearchResult, VectorStoreError,
        VectorStoreIndex,
        request::{DynamicSearchFilter, Filter, FilterError, SearchFilter, VectorSearchRequest},
    },
    wasm_compat::WasmCompatSend,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use surrealdb::{
    Connection, Surreal,
    types::{RecordId, RecordIdKey, SurrealValue, ToSql, Value},
};

pub type PhoenixVectorStore = SurrealVectorStore<surrealdb::engine::any::Any>;

pub struct SurrealVectorStore<C>
where
    C: Connection,
{
    model: DynModel<EmbeddingOperation>,
    surreal: Surreal<C>,
    documents_table: String,
    distance_function: SurrealDistanceFunction,
}

pub enum SurrealDistanceFunction {
    Knn,
    Hamming,
    Euclidean,
    Cosine,
    Jaccard,
}

impl Display for SurrealDistanceFunction {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            SurrealDistanceFunction::Cosine => write!(f, "vector::similarity::cosine"),
            SurrealDistanceFunction::Knn => write!(f, "vector::distance::knn"),
            SurrealDistanceFunction::Euclidean => write!(f, "vector::distance::euclidean"),
            SurrealDistanceFunction::Hamming => write!(f, "vector::distance::hamming"),
            SurrealDistanceFunction::Jaccard => write!(f, "vector::similarity::jaccard"),
        }
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
struct SearchResult {
    id: RecordId,
    document: String,
    distance: f64,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
pub struct CreateRecord {
    document: String,
    embedded_text: String,
    embedding: Vec<f64>,
}

#[derive(Debug, Deserialize, SurrealValue)]
pub struct SearchResultOnlyId {
    id: RecordId,
    distance: f64,
}

impl SearchResult {
    pub fn into_result<T: DeserializeOwned>(
        self,
    ) -> Result<VectorSearchResult<T>, VectorStoreError> {
        Ok(VectorSearchResult {
            score: self.distance,
            id: record_key_to_string(&self.id.key),
            document: serde_json::from_str(&self.document).map_err(VectorStoreError::JsonError)?,
        })
    }
}

fn record_key_to_string(key: &RecordIdKey) -> String {
    match key {
        RecordIdKey::Number(value) => value.to_string(),
        RecordIdKey::String(value) => value.clone(),
        RecordIdKey::Uuid(value) => value.to_string(),
        RecordIdKey::Array(_) | RecordIdKey::Object(_) | RecordIdKey::Range(_) => key.to_sql(),
    }
}

impl<C> InsertDocuments for SurrealVectorStore<C>
where
    C: Connection,
{
    async fn insert_documents<Doc: Serialize + Embed + WasmCompatSend>(
        &self,
        documents: Vec<(Doc, Vec<Embedding>)>,
    ) -> Result<(), VectorStoreError> {
        let records =
            rig_core::vector_store::flatten_embedded(documents, |json_document, embedding| {
                Ok(CreateRecord {
                    document: serde_json::to_string(json_document)?,
                    embedded_text: embedding.document,
                    embedding: embedding.vec,
                })
            })?;

        for record in records {
            self.surreal
                .create::<Option<CreateRecord>>(self.documents_table.as_str())
                .content(record)
                .await
                .map_err(VectorStoreError::datastore)?;
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurrealSearchFilter(String);

impl SurrealSearchFilter {
    fn inner(self) -> String {
        self.0
    }
}

impl DynamicSearchFilter for SurrealSearchFilter {
    fn from_dynamic_filter(filter: Filter<serde_json::Value>) -> Result<Self, FilterError> {
        filter.try_interpret(|v| Ok(Value::from_t(v)))
    }
}

impl std::fmt::Display for SurrealSearchFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl SearchFilter for SurrealSearchFilter {
    type Value = Value;

    fn eq(key: impl AsRef<str>, value: Self::Value) -> Self {
        Self(format!("{} = {}", key.as_ref(), value.to_sql()))
    }

    fn gt(key: impl AsRef<str>, value: Self::Value) -> Self {
        Self(format!("{} > {}", key.as_ref(), value.to_sql()))
    }

    fn lt(key: impl AsRef<str>, value: Self::Value) -> Self {
        Self(format!("{} < {}", key.as_ref(), value.to_sql()))
    }

    fn and(self, rhs: Self) -> Self {
        Self(format!("({self}) AND ({rhs})"))
    }

    fn or(self, rhs: Self) -> Self {
        Self(format!("({self}) OR ({rhs})"))
    }
}

impl SurrealSearchFilter {
    pub fn not(self) -> Self {
        Self(format!("NOT ({self})"))
    }

    pub fn contains(key: &str, val: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} CONTAINS {}", val.to_sql()))
    }

    pub fn does_not_contain(key: &str, val: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} CONTAINSNOT {}", val.to_sql()))
    }

    pub fn all(key: &str, vals: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} CONTAINSALL {}", vals.to_sql()))
    }

    pub fn any(key: &str, vals: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} CONTAINSANY {}", vals.to_sql()))
    }

    pub fn member(key: &str, vals: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} IN {}", vals.to_sql()))
    }

    pub fn not_member(key: &str, vals: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} NOTIN {}", vals.to_sql()))
    }

    pub fn inside(key: &str, geometry: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} INSIDE {}", geometry.to_sql()))
    }

    pub fn outside(key: &str, geometry: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} OUTSIDE {}", geometry.to_sql()))
    }

    pub fn intersects(key: &str, geometry: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} INTERSECTS {}", geometry.to_sql()))
    }

    pub fn matches<'a, S: AsRef<&'a str>>(key: &str, query: S) -> Self {
        Self(format!("{key} @@ {}", query.as_ref()))
    }

    pub fn regex<'a, S: AsRef<&'a str>>(key: &str, pattern: S) -> Self {
        Self(format!("{key} = /{}/", pattern.as_ref()))
    }
}

impl<C> SurrealVectorStore<C>
where
    C: Connection,
{
    pub fn new(
        model: impl Into<DynModel<EmbeddingOperation>>,
        surreal: Surreal<C>,
        documents_table: Option<String>,
        distance_function: SurrealDistanceFunction,
    ) -> Self {
        Self {
            model: model.into(),
            surreal,
            documents_table: documents_table.unwrap_or_else(|| String::from("documents")),
            distance_function,
        }
    }

    pub fn inner_client(&self) -> &Surreal<C> {
        &self.surreal
    }

    pub fn with_defaults(
        model: impl Into<DynModel<EmbeddingOperation>>,
        surreal: Surreal<C>,
    ) -> Self {
        Self::new(model, surreal, None, SurrealDistanceFunction::Cosine)
    }

    async fn run_search_query(
        &self,
        req: &VectorSearchRequest<SurrealSearchFilter>,
        with_document: bool,
    ) -> Result<surrealdb::IndexedResults, VectorStoreError> {
        let embedded_query: Vec<f64> = self.model.embed_text(req.query()).await?.vec;

        self.surreal
            .query(self.search_query(with_document).as_str())
            .bind(("vec", embedded_query))
            .bind(("tablename", self.documents_table.clone()))
            .bind(("threshold", req.threshold().unwrap_or(0.)))
            .bind(("limit", req.samples() as usize))
            .bind((
                "filter",
                req.filter()
                    .cloned()
                    .map_or("true".into(), SurrealSearchFilter::inner),
            ))
            .await
            .map_err(VectorStoreError::datastore)
    }

    fn search_query(&self, with_document: bool) -> String {
        let document = if with_document { ", document" } else { "" };
        let embedded_text = if with_document { ", embedded_text" } else { "" };

        let Self {
            distance_function, ..
        } = self;

        format!(
            "
            SELECT id {document} {embedded_text}, {distance_function}($vec, embedding) as distance \
              from type::table($tablename) \
              where ($threshold <= 0 OR {distance_function}($vec, embedding) >= $threshold) AND $filter \
            order by distance desc \
            LIMIT $limit",
        )
    }
}

impl<C> VectorStoreIndex for SurrealVectorStore<C>
where
    C: Connection,
{
    type Filter = SurrealSearchFilter;

    async fn top_n<T: DeserializeOwned + WasmCompatSend>(
        &self,
        req: VectorSearchRequest<SurrealSearchFilter>,
    ) -> Result<Vec<VectorSearchResult<T>>, VectorStoreError> {
        let mut response = self.run_search_query(&req, true).await?;

        let rows: Vec<SearchResult> = response.take(0).map_err(VectorStoreError::datastore)?;

        let rows: Vec<VectorSearchResult<T>> = rows
            .into_iter()
            .map(SearchResult::into_result)
            .collect::<Result<Vec<_>, _>>()?;

        Ok(rows)
    }

    async fn top_n_ids(
        &self,
        req: VectorSearchRequest<SurrealSearchFilter>,
    ) -> Result<Vec<VectorSearchIdResult>, VectorStoreError> {
        let mut response = self.run_search_query(&req, false).await?;

        let rows: Vec<SearchResultOnlyId> = response
            .take::<Vec<SearchResultOnlyId>>(0)
            .map_err(VectorStoreError::datastore)?;

        let rows: Vec<VectorSearchIdResult> = rows
            .into_iter()
            .map(|row| VectorSearchIdResult {
                score: row.distance,
                id: record_key_to_string(&row.id.key),
            })
            .collect();

        Ok(rows)
    }
}

pub fn vector_store_from_engine(
    engine: &SurrealEngine,
    embedding_model: impl Into<DynModel<EmbeddingOperation>>,
    documents_table: Option<String>,
    distance: SurrealDistanceFunction,
) -> PhoenixVectorStore {
    SurrealVectorStore::new(
        embedding_model,
        engine.db().clone(),
        documents_table,
        distance,
    )
}

pub async fn open_vector_store_from_url(
    url: &str,
    namespace: &str,
    database: &str,
    embedding_model: impl Into<DynModel<EmbeddingOperation>>,
    documents_table: Option<String>,
    distance: SurrealDistanceFunction,
) -> Result<PhoenixVectorStore, crate::RigAgentError> {
    let db = surrealdb::engine::any::connect(url)
        .await
        .map_err(|error| {
            crate::RigAgentError::Database(format!("cannot connect to {url}: {error}"))
        })?;
    db.use_ns(namespace)
        .use_db(database)
        .await
        .map_err(|error| {
            crate::RigAgentError::Database(format!(
                "cannot select {namespace}/{database} on {url}: {error}"
            ))
        })?;
    Ok(SurrealVectorStore::new(
        embedding_model,
        db,
        documents_table,
        distance,
    ))
}

// These tests use SurrealDB's in-process `memory` engine, which requires the
// `kv-mem` feature. Gate them behind the crate's opt-in feature so the default
// `--all-targets` check stays external-DB / ws-only. Run with:
//   cargo test -p phoenix-rig-agent --features surreal-mem-tests
#[cfg(all(test, feature = "surreal-mem-tests"))]
mod tests {
    use super::{SurrealDistanceFunction, SurrealSearchFilter, SurrealVectorStore};
    use crate::RigAgentError;
    use rig_core::embeddings::Embedding;
    use rig_core::test_utils::MockEmbeddings;
    use rig_core::vector_store::{
        InsertDocuments, VectorStoreIndex,
        request::{DynamicSearchFilter, Filter, VectorSearchRequest},
    };
    use serde_json::json;

    async fn cosine_store(table: &str) -> SurrealVectorStore<surrealdb::engine::any::Any> {
        open(table, SurrealDistanceFunction::Cosine).await
    }

    async fn open(
        table: &str,
        distance: SurrealDistanceFunction,
    ) -> SurrealVectorStore<surrealdb::engine::any::Any> {
        crate::vector_store::open_vector_store_from_url(
            "memory",
            "phoenix",
            "rig_vector_test",
            MockEmbeddings::model(),
            Some(table.to_string()),
            distance,
        )
        .await
        .expect("the in-memory vector store opens")
    }

    fn mock_vector() -> Vec<f64> {
        MockEmbeddings::embed(vec!["x".to_string()])
            .embeddings
            .into_iter()
            .next()
            .expect("the mock embeds one text")
            .vec
    }

    async fn insert_with_vector(
        store: &SurrealVectorStore<surrealdb::engine::any::Any>,
        document: &str,
        vector: Vec<f64>,
    ) {
        let embedding = Embedding {
            document: document.to_string(),
            vec: vector,
        };
        store
            .insert_documents(vec![(document.to_string(), vec![embedding])])
            .await
            .expect("the document inserts");
    }

    #[allow(clippy::panic)]
    #[test]
    fn filter_from_json_preserves_nested_values() {
        let filter = match SurrealSearchFilter::from_dynamic_filter(Filter::Eq(
            "metadata".to_string(),
            json!({
                "name": "rig",
                "flags": { "native": true },
                "tags": ["surreal", "json"]
            }),
        )) {
            Ok(filter) => filter,
            Err(err) => panic!("unexpected surreal filter conversion failure: {err}"),
        };

        let sql = filter.to_string();

        assert!(sql.starts_with("metadata = {"));
        assert!(sql.contains("name: 'rig'"));
        assert!(sql.contains("flags: { native: true }"));
        assert!(sql.contains("tags: ['surreal', 'json']"));
    }

    #[allow(clippy::panic)]
    #[tokio::test]
    async fn surreal_vector_store_supports_type_erased_queries() {
        fn assert_dyn<T: VectorStoreIndex + Send + Sync + 'static>(_: T) {}

        let surreal = match surrealdb::Surreal::new::<surrealdb::engine::local::Mem>(()).await {
            Ok(surreal) => surreal,
            Err(err) => panic!("failed to create in-memory surreal client: {err}"),
        };
        let vector_store = SurrealVectorStore::with_defaults(MockEmbeddings::model(), surreal);

        assert_dyn(vector_store);
    }

    #[tokio::test]
    async fn cosine_search_ranks_by_similarity() {
        let store = cosine_store("rig_documents_order").await;
        let query = mock_vector();
        let negated: Vec<f64> = query.iter().map(|v| -v).collect();
        let reversed: Vec<f64> = query.iter().rev().copied().collect();

        for (name, vector) in [
            ("negated", negated),
            ("identical", query.clone()),
            ("reversed", reversed),
        ] {
            insert_with_vector(&store, name, vector).await;
        }

        let request = VectorSearchRequest::builder()
            .query("anything")
            .samples(10)
            .build();
        let hits = store
            .top_n::<String>(request)
            .await
            .expect("the search runs");

        assert_eq!(hits.len(), 3, "all three stored documents rank");
        let names: Vec<&str> = hits.iter().map(|hit| hit.document.as_str()).collect();
        assert_eq!(
            names,
            ["identical", "reversed", "negated"],
            "cosine similarity ranks the identical vector first and the negated one last"
        );
        let scores: Vec<f64> = hits.iter().map(|hit| hit.score).collect();
        assert!(
            scores[0] > 0.99 && scores[1] > 0.4 && scores[1] < 0.45 && scores[2] < -0.99,
            "the scores are the cosine similarities: {scores:?}"
        );
        assert!(
            scores.windows(2).all(|pair| pair[0] >= pair[1]),
            "results are ordered by descending score: {scores:?}"
        );
        for hit in &hits {
            assert!(!hit.id.is_empty(), "every hit carries its record id");
        }
    }

    #[tokio::test]
    async fn top_n_ids_matches_top_n_and_threshold_filters() {
        let store = cosine_store("rig_documents_ids").await;
        let query = mock_vector();
        let negated: Vec<f64> = query.iter().map(|v| -v).collect();

        insert_with_vector(&store, "identical", query.clone()).await;
        insert_with_vector(&store, "negated", negated).await;

        let request = VectorSearchRequest::builder()
            .query("anything")
            .samples(10)
            .build();
        let ids = store
            .top_n_ids(request.clone())
            .await
            .expect("the id search runs");
        assert_eq!(ids.len(), 2, "both rows rank");
        assert!(
            ids[0].score > 0.99 && ids[1].score < -0.99,
            "the id search scores like the document search: {ids:?}"
        );

        let thresholded = VectorSearchRequest::builder()
            .query("anything")
            .samples(10)
            .threshold(0.9)
            .build();
        let ids = store
            .top_n_ids(thresholded)
            .await
            .expect("the id search runs");
        assert_eq!(
            ids.len(),
            1,
            "only the identical vector clears a 0.9 threshold"
        );
        assert!(
            ids[0].score > 0.99,
            "the surviving row is the identical one"
        );
    }

    #[tokio::test]
    async fn records_carry_the_rig_surrealdb_schema() {
        let store = cosine_store("rig_documents_schema").await;
        let query = mock_vector();
        insert_with_vector(&store, "alpha document", query).await;

        let stored: Vec<serde_json::Value> = store
            .inner_client()
            .query("SELECT * FROM type::table($tablename)")
            .bind(("tablename", "rig_documents_schema".to_string()))
            .await
            .expect("the schema probe runs")
            .take(0)
            .expect("the rows read back");
        assert_eq!(stored.len(), 1, "one record per embedding");
        assert_eq!(
            stored[0]["document"].as_str(),
            Some("\"alpha document\""),
            "the document is stored serialized as JSON"
        );
        assert_eq!(stored[0]["embedded_text"].as_str(), Some("alpha document"));
        assert_eq!(
            stored[0]["embedding"].as_array().map(Vec::len),
            Some(10),
            "the embedding is stored"
        );
    }

    #[tokio::test]
    async fn euclidean_distance_orders_by_distance() {
        let store = open(
            "rig_documents_euclidean",
            SurrealDistanceFunction::Euclidean,
        )
        .await;
        let query = mock_vector();

        insert_with_vector(&store, "far", query.iter().map(|v| v + 3.0).collect()).await;
        insert_with_vector(&store, "near", query.iter().map(|v| v + 0.5).collect()).await;

        let request = VectorSearchRequest::builder()
            .query("anything")
            .samples(10)
            .build();
        let hits = store
            .top_n::<String>(request)
            .await
            .expect("the search runs");
        assert_eq!(hits.len(), 2);
        assert!(
            hits[0].score > hits[1].score,
            "descending order puts the larger euclidean distance first: {:?}",
            hits.iter().map(|hit| hit.score).collect::<Vec<_>>()
        );
        assert_eq!(hits[0].document, "far");
        assert_eq!(hits[1].document, "near");
    }

    #[tokio::test]
    async fn search_reports_datastore_errors() {
        let surreal = surrealdb::Surreal::new::<surrealdb::engine::local::Mem>(())
            .await
            .expect("the in-memory client opens");
        let store = SurrealVectorStore::with_defaults(MockEmbeddings::model(), surreal);
        let request = VectorSearchRequest::builder()
            .query("anything")
            .samples(5)
            .build();
        let result = store.top_n::<String>(request).await;
        assert!(
            result.is_err(),
            "a search without a selected database fails"
        );
    }

    #[tokio::test]
    async fn url_constructor_reports_connection_failures() {
        let result = crate::vector_store::open_vector_store_from_url(
            "definitely-not-a-scheme://nope",
            "phoenix",
            "rig_vector_test",
            MockEmbeddings::model(),
            None,
            SurrealDistanceFunction::Cosine,
        )
        .await;
        match result {
            Ok(_) => panic!("expected a database error, but the store connected"),
            Err(RigAgentError::Database(message)) => {
                assert!(
                    message.contains("cannot connect"),
                    "the error names the connection failure: {message}"
                );
            }
            Err(other) => panic!("expected a database error, got: {other}"),
        }
    }
}
