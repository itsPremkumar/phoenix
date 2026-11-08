//! SurrealDB as rig's vector/memory backend.
//!
//! [`SurrealVectorStore`] is a native surrealdb-4 implementation of the store
//! that used to come from the external `rig-surrealdb` crate (hard-locked to
//! surrealdb ^3.2.5, which blocked the workspace's surrealdb-4 migration). It
//! is a line-for-line port of `rig-surrealdb` 0.46.0-rc.1: same struct shape,
//! same rig-core trait implementations, same `documents`-table record schema
//! (`document`, `embedded_text`, `embedding`) and the same query text, so
//! tables written by the old crate stay readable and old call sites compile
//! unchanged. The module also keeps its original Phoenix role: wiring the
//! store to Phoenix's engine handle and to a plain URL.
//!
//! The embedding model is supplied by the caller, since embedding always
//! reaches a provider: tests use rig's deterministic mock model
//! (`rig_core::test_utils::MockEmbeddings`) and need no API key.
//!
//! # Deviations from `rig-surrealdb` 0.46.0-rc.1
//!
//! None in behavior. The full surface is carried over verbatim — the five
//! [`SurrealDistanceFunction`] measures, the [`SurrealSearchFilter`] SurrealQL
//! predicate with its verbatim splicing caveats, and the trait methods. Two
//! inherited properties worth restating because they surprise:
//!
//! * [`SurrealDistanceFunction::Knn`] renders `vector::distance::knn`, which
//!   the engine only answers during an index-driven (`<|K|>`) scan; the store
//!   never defines an index, so on a plain table that measure is as degenerate
//!   here as it was in the original crate. Cosine, euclidean, hamming and
//!   jaccard are plain function calls and work everywhere.
//! * Results are thresholded and ordered as if larger values rank better
//!   (`order by distance desc`). That ranks cosine/jaccard *similarity*
//!   correctly and inverts euclidean/hamming *distance* — the original
//!   crate's documented behavior, kept so scores keep their meaning.
//!
//! SurrealDB 4 notes: the dynamic `engine::any` handle still exists in v4, so
//! [`PhoenixVectorStore`] keeps its `Surreal<Any>` shape; the distance
//! functions the old crate rendered all still exist in the v4 engine.

use std::fmt::Display;

use phoenix_storage_surrealdb::engine::SurrealEngine;
// The embedding *operation* the store's model erases to; the embedding data
// type of the same name lives at `rig_core::embeddings::Embedding`.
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

/// A vector store over Phoenix's dynamic engine handle.
pub type PhoenixVectorStore = SurrealVectorStore<surrealdb::engine::any::Any>;

/// Vector store backed by a SurrealDB table.
///
/// Queries are embedded with the same model that populated the table, so
/// results are meaningless under another model.
pub struct SurrealVectorStore<C>
where
    C: Connection,
{
    model: DynModel<EmbeddingOperation>,
    surreal: Surreal<C>,
    documents_table: String,
    distance_function: SurrealDistanceFunction,
}

/// Measure applied to the stored embeddings.
///
/// Results are always thresholded and ordered as if larger values rank better,
/// which holds for the similarity measures but inverts the distance ones.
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

/// One row written by [`InsertDocuments`], holding the document serialized as a
/// JSON string alongside its embedding and source text.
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

/// SurrealQL predicate over the matched record.
///
/// Field names, text queries, and regex patterns are spliced in verbatim, so
/// they must not carry untrusted input; values are rendered through SurrealDB's
/// own SQL escaping.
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

    /// Matches records whose value at `key` contains `val`.
    pub fn contains(key: &str, val: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} CONTAINS {}", val.to_sql()))
    }

    /// Matches records whose value at `key` does not contain `val`.
    pub fn does_not_contain(key: &str, val: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} CONTAINSNOT {}", val.to_sql()))
    }

    /// Matches records whose value at `key` contains every element of the
    /// collection `vals`.
    pub fn all(key: &str, vals: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} CONTAINSALL {}", vals.to_sql()))
    }

    /// Matches records whose value at `key` contains any element of the
    /// collection `vals`.
    pub fn any(key: &str, vals: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} CONTAINSANY {}", vals.to_sql()))
    }

    /// Matches records whose value at `key` is an element of the collection
    /// `vals`.
    pub fn member(key: &str, vals: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} IN {}", vals.to_sql()))
    }

    /// Matches records whose value at `key` is not an element of the collection
    /// `vals`.
    pub fn not_member(key: &str, vals: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} NOTIN {}", vals.to_sql()))
    }

    /// Matches records whose geometry at `key` lies inside `geometry`.
    pub fn inside(key: &str, geometry: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} INSIDE {}", geometry.to_sql()))
    }

    /// Matches records whose geometry at `key` lies outside `geometry`.
    pub fn outside(key: &str, geometry: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} OUTSIDE {}", geometry.to_sql()))
    }

    /// Matches records whose geometry at `key` intersects `geometry`.
    pub fn intersects(key: &str, geometry: &<Self as SearchFilter>::Value) -> Self {
        Self(format!("{key} INTERSECTS {}", geometry.to_sql()))
    }

    /// Full-text search on `key`. `query` is spliced into the predicate verbatim.
    pub fn matches<'a, S: AsRef<&'a str>>(key: &str, query: S) -> Self {
        Self(format!("{key} @@ {}", query.as_ref()))
    }

    /// Matches `key` against the SurrealDB regular expression `pattern`, which is
    /// spliced between delimiters verbatim.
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

    /// Embeds the query and runs the search. The request filter is bound as a
    /// query parameter, defaulting to `true` when absent, and an absent threshold
    /// binds zero.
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

    /// Returns matches scored by distance and keyed by record id, ordered by descending
    /// distance value. Errors when a stored document does not deserialize into `T`.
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

    /// Like `top_n` but returns only scores and record ids, without
    /// deserializing documents.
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

/// Build a vector store over an already-open Phoenix engine.
///
/// The engine's handle is cloned (cheap: it is an `Arc` inside the client);
/// writes and searches go to `documents_table`, which defaults to
/// `documents` when `None` is passed through to the store.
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

/// Open `url` as a SurrealDB connection and build a vector store on it.
///
/// `url` is any address `surrealdb::engine::any::connect` reads — `memory`
/// for an in-process store, `ws://host:8000` for a server (the workspace SDK
/// carries the `kv-mem` and `protocol-ws` features this needs). A raw
/// connection selects no namespace, so `namespace` and `database` are chosen
/// here, before any query runs.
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

#[cfg(test)]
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

    /// A store on a fresh in-memory engine, cosine-scored, over the
    /// `rig_documents` table.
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

    /// The fixed ten-dimension vector the rig mock embeds every text to.
    fn mock_vector() -> Vec<f64> {
        MockEmbeddings::embed(vec!["x".to_string()])
            .embeddings
            .into_iter()
            .next()
            .expect("the mock embeds one text")
            .vec
    }

    /// Store one document with a hand-made embedding; `insert_documents` takes
    /// precomputed embeddings, so no embedding model is involved on the write
    /// path.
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

    /// The full round trip on the in-memory engine: three documents with
    /// hand-made embeddings, then a search ranked by cosine similarity —
    /// the identical query vector first, an orthogonal-ish one in the middle,
    /// the negated one last.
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

    /// `top_n_ids` scores the same rows without deserializing documents, and a
    /// threshold keeps only the rows at or above it.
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

    /// The table schema: one record per embedding, with `document` (the
    /// document serialized as JSON), `embedded_text` and `embedding` fields —
    /// the same shape `rig-surrealdb` wrote, so its tables stay readable.
    #[tokio::test]
    async fn records_carry_the_rig_surrealdb_schema() {
        // surrealdb 4 moved `types::SurrealValue` to the separate
        // `surrealdb-types` crate; the probe reads rows as JSON instead of
        // deriving that type, asserting the same fields.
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

    /// The chosen distance function is rendered into the query, so euclidean
    /// distances come back as distances (larger = farther apart).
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

    /// A store that fails to reach its datastore reports a rig vector-store
    /// error, not a panic — probed with a table on a namespace that was never
    /// selected.
    #[tokio::test]
    async fn search_reports_datastore_errors() {
        let surreal = surrealdb::Surreal::new::<surrealdb::engine::local::Mem>(())
            .await
            .expect("the in-memory client opens");
        // No namespace/database selected: the search must fail, not panic.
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

    /// The URL constructor maps connection failures to the crate error.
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
