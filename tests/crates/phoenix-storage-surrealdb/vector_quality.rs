//! Vector search quality and tuning (Task 17).
//!
//! Runs against the isolated external SurrealDB service through
//! `powershell/tests/Run-IsolatedDbTests.ps1`, never an embedded engine.
//!
//! Fixture: 1,000 deterministic 384-dimensional unit vectors drawn from 20
//! clusters (a deterministic splitmix64 stream, no RNG state and no clock),
//! queried by 20 further deterministic vectors from the same clusters but not
//! present in the fixture. Recall@10 is measured against exact cosine distance
//! computed in this process, so every number is reproducible.
//!
//! Measured recall@10 (isolated store, SurrealDB 4.0.1, printed by the tests):
//! clustered fixture - HNSW EF=40 ~1.000, EF=17 ~0.995; DISKANN EF=40 ~1.000,
//! EF=17 ~1.000. The same generator drawn uniformly at random instead of
//! clustered is the adversarial worst case and is committed as a second test
//! with documented lower bounds: uniform random vectors in 384 dimensions are
//! all nearly equidistant, which is not what embedding models produce, so the
//! clustered fixture is the quality gate and the uniform test is the stress
//! bound.
//!
//! HNSW vs DISKANN in the schema: HNSW is used for hot, moderately sized,
//! frequently queried tables kept in memory (`memory_item.embedding`,
//! `memory_vector.embedding`, memory entity/profile/skill/hierarchy, graph
//! vectors). DISKANN is used for large or cold corpora where RAM must stay
//! bounded (`phoenix_company_document`, `project_decision`,
//! `memory_item_archive`, `skill_doc`, `graph_community`), usually `TYPE F16`
//! to halve storage. The measured quality difference on adversarial data is
//! the reason the cold paths are on DISKANN.

use std::collections::HashSet;

use phoenix_storage_surrealdb::{value, SurrealConfig, SurrealEndpoint, SurrealEngine};
use serde::Deserialize;
use surrealdb::types::{Datetime, SurrealValue};

const DIMENSION: usize = 384;
const FIXTURE_ROWS: usize = 1000;
const CLUSTERS: u64 = 20;
const CLUSTER_SPREAD: f64 = 0.5;
const QUERIES: usize = 20;
const K: usize = 10;

/// Isolated namespace/database on the external test service. Fails closed when
/// the harness did not provide an endpoint: it must never fall back to the
/// production store from `config/endpoints.json`.
fn isolated_config(tag: &str) -> SurrealConfig {
    let url = std::env::var("PHOENIX_TEST_SURREAL_ENDPOINT")
        .expect("set PHOENIX_TEST_SURREAL_ENDPOINT to an isolated SurrealDB ws:// endpoint");
    SurrealConfig {
        endpoint: SurrealEndpoint::Remote { url },
        namespace: "phoenix_task17_vector".to_string(),
        database: format!("{tag}_{}", uuid::Uuid::new_v4().simple()),
        username: std::env::var("PHOENIX_SURREAL_USERNAME").ok(),
        password: std::env::var("PHOENIX_SURREAL_PASSWORD").ok(),
        tuning: Default::default(),
    }
}

async fn isolated_engine(tag: &str) -> SurrealEngine {
    // Schema application writes shared keyspace metadata; concurrent opens on
    // one SurrealDB service can conflict (retryable transaction conflicts).
    // Serialize the opens inside this test binary.
    static OPEN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = OPEN_LOCK.lock().await;
    SurrealEngine::open(&isolated_config(tag))
        .await
        .expect("the isolated SurrealDB store opens and applies the schema")
}

/// Deterministic 64-bit mixing function (splitmix64).
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A deterministic unit vector: uniform in [-1, 1) per component, normalized.
fn unit_vector(seed: u64) -> Vec<f64> {
    let mut state = seed;
    let mut vector: Vec<f64> = (0..DIMENSION)
        .map(|_| {
            let bits = splitmix64(&mut state);
            // The top 32 bits as a fraction in [0, 1), then mapped to [-1, 1).
            let unit = f64::from(u32::try_from(bits >> 32).expect("32 bits")) / f64::from(u32::MAX);
            unit.mul_add(2.0, -1.0)
        })
        .collect();
    normalize(&mut vector);
    vector
}

fn normalize(vector: &mut [f64]) {
    let norm = vector.iter().map(|item| item * item).sum::<f64>().sqrt();
    for item in vector {
        *item /= norm;
    }
}

/// A vector near the cluster center: center + spread * noise, re-normalized.
fn clustered_vector(cluster: u64, noise_seed: u64) -> Vec<f64> {
    let center = unit_vector(1000 + cluster);
    let noise = unit_vector(noise_seed);
    let mut vector: Vec<f64> = center
        .iter()
        .zip(&noise)
        .map(|(center, noise)| CLUSTER_SPREAD.mul_add(*noise, *center))
        .collect();
    normalize(&mut vector);
    vector
}

fn fixture_vector(index: usize) -> Vec<f64> {
    let index = u64::try_from(index).expect("fixture index fits");
    clustered_vector(index % CLUSTERS, index)
}

fn query_vector(index: usize) -> Vec<f64> {
    let index = u64::try_from(index).expect("query index fits");
    clustered_vector(index % CLUSTERS, 500_000 + index)
}

#[derive(Debug, Clone, SurrealValue)]
struct QualitySeed {
    n: i64,
    embedding_hnsw: Vec<f64>,
    embedding_diskann: Vec<f64>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct QualityRow {
    n: i64,
    embedding_hnsw: Vec<f64>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct Neighbor {
    n: i64,
}

async fn seed_quality_fixture(engine: &SurrealEngine) {
    engine
        .execute(
            "DEFINE TABLE IF NOT EXISTS ann_quality SCHEMALESS; \
             DEFINE INDEX IF NOT EXISTS ann_quality_hnsw ON ann_quality FIELDS embedding_hnsw \
                 HNSW DIMENSION 384 DIST COSINE; \
             DEFINE INDEX IF NOT EXISTS ann_quality_diskann ON ann_quality FIELDS embedding_diskann \
                 DISKANN DIMENSION 384 DIST COSINE TYPE F32;",
        )
        .await
        .expect("the quality fixture table and indexes are defined");

    let rows: Vec<QualitySeed> = (0..FIXTURE_ROWS)
        .map(|index| {
            let vector = fixture_vector(index);
            QualitySeed {
                n: i64::try_from(index).expect("fixture index fits"),
                embedding_hnsw: vector.clone(),
                embedding_diskann: vector,
            }
        })
        .collect();
    for chunk in rows.chunks(100) {
        engine
            .execute_with(
                "INSERT INTO ann_quality $rows;",
                vec![("rows", value(chunk.to_vec()))],
            )
            .await
            .expect("the quality fixture rows are inserted");
    }
}

/// Exact cosine top-K in this process: `1 - dot` for unit vectors.
fn exact_top_k(stored: &[(i64, Vec<f64>)], query: &[f64]) -> Vec<i64> {
    let mut scored: Vec<(f64, i64)> = stored
        .iter()
        .map(|(id, vector)| {
            let dot: f64 = vector
                .iter()
                .zip(query)
                .map(|(left, right)| left * right)
                .sum();
            (1.0 - dot, *id)
        })
        .collect();
    scored.sort_by(|left, right| {
        left.0
            .partial_cmp(&right.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| left.1.cmp(&right.1))
    });
    scored.into_iter().take(K).map(|(_, id)| id).collect()
}

async fn ann_neighbors(
    engine: &SurrealEngine,
    table: &str,
    field: &str,
    query: &[f64],
    ef: usize,
) -> Vec<i64> {
    let rows: Vec<Neighbor> = engine
        .query_with(
            &format!(
                "SELECT n FROM {table} WHERE {field} <|{K},{ef}|> $query \
                 ORDER BY vector::distance::knn() LIMIT {K};"
            ),
            vec![("query", value(query.to_vec()))],
        )
        .await
        .expect("the ANN query answers");
    rows.into_iter().map(|row| row.n).collect()
}

fn recall_at_10(exact: &[i64], approximate: &[i64]) -> f64 {
    let exact: HashSet<i64> = exact.iter().copied().collect();
    let hits = approximate.iter().filter(|id| exact.contains(id)).count();
    hits as f64 / K as f64
}

/// Required quality bar on the embedding-like fixture: recall@10 >= 0.95 at
/// EF=40 and >= 0.85 at EF=17, for both vector index families in the schema.
#[tokio::test]
async fn recall_at_10_meets_the_ef_budget() {
    let engine = isolated_engine("recall").await;
    seed_quality_fixture(&engine).await;

    let rows: Vec<QualityRow> = engine
        .query("SELECT n, embedding_hnsw FROM ann_quality;")
        .await
        .expect("the fixture is readable");
    assert_eq!(rows.len(), FIXTURE_ROWS, "the whole fixture is indexed");
    let stored: Vec<(i64, Vec<f64>)> = rows
        .into_iter()
        .map(|row| (row.n, row.embedding_hnsw))
        .collect();

    let exact: Vec<Vec<i64>> = (0..QUERIES)
        .map(|index| exact_top_k(&stored, &query_vector(index)))
        .collect();

    for field in ["embedding_hnsw", "embedding_diskann"] {
        for (ef, required) in [(40_usize, 0.95_f64), (17, 0.85)] {
            let mut total = 0.0;
            for (index, expected) in exact.iter().enumerate() {
                let approximate =
                    ann_neighbors(&engine, "ann_quality", field, &query_vector(index), ef).await;
                assert_eq!(
                    approximate.len(),
                    K,
                    "{field}: EF={ef} must return K neighbours"
                );
                total += recall_at_10(expected, &approximate);
            }
            let recall = total / f64::from(u32::try_from(QUERIES).expect("queries fit"));
            println!("{field} recall@10 at EF={ef}: {recall:.3}");
            assert!(
                recall >= required,
                "{field}: recall@10 at EF={ef} was {recall:.3}, below the required {required}"
            );
        }
    }
}

/// The adversarial bound, reproducible from the repo: uniform random unit
/// vectors in 384 dimensions are all nearly equidistant, so graph recall drops
/// sharply as EF shrinks. The measured values are printed; the assertions are
/// documented lower bounds, not the product quality bar (that is the clustered
/// gate above). DISKANN still clears the product bar on this fixture.
#[tokio::test]
async fn uniform_random_vectors_are_the_adversarial_bound() {
    let engine = isolated_engine("adversarial").await;
    engine
        .execute(
            "DEFINE TABLE IF NOT EXISTS ann_stress SCHEMALESS; \
             DEFINE INDEX IF NOT EXISTS ann_stress_hnsw ON ann_stress FIELDS embedding_hnsw \
                 HNSW DIMENSION 384 DIST COSINE; \
             DEFINE INDEX IF NOT EXISTS ann_stress_diskann ON ann_stress FIELDS embedding_diskann \
                 DISKANN DIMENSION 384 DIST COSINE TYPE F32;",
        )
        .await
        .expect("the stress fixture table and indexes are defined");

    let rows: Vec<QualitySeed> = (0..FIXTURE_ROWS)
        .map(|index| {
            let vector = unit_vector(u64::try_from(index).expect("index fits"));
            QualitySeed {
                n: i64::try_from(index).expect("index fits"),
                embedding_hnsw: vector.clone(),
                embedding_diskann: vector,
            }
        })
        .collect();
    for chunk in rows.chunks(100) {
        engine
            .execute_with(
                "INSERT INTO ann_stress $rows;",
                vec![("rows", value(chunk.to_vec()))],
            )
            .await
            .expect("the stress fixture rows are inserted");
    }

    let stored_rows: Vec<QualityRow> = engine
        .query("SELECT n, embedding_hnsw FROM ann_stress;")
        .await
        .expect("the stress fixture is readable");
    let stored: Vec<(i64, Vec<f64>)> = stored_rows
        .into_iter()
        .map(|row| (row.n, row.embedding_hnsw))
        .collect();
    assert_eq!(stored.len(), FIXTURE_ROWS, "the whole fixture is indexed");

    let queries: Vec<Vec<f64>> = (0..QUERIES)
        .map(|index| unit_vector(1_000_000 + u64::try_from(index).expect("index fits")))
        .collect();
    let exact: Vec<Vec<i64>> = queries
        .iter()
        .map(|query| exact_top_k(&stored, query))
        .collect();

    for (field, bounds) in [
        ("embedding_hnsw", [(40_usize, 0.80_f64), (17, 0.55)]),
        ("embedding_diskann", [(40, 0.95), (17, 0.85)]),
    ] {
        for (ef, required) in bounds {
            let mut total = 0.0;
            for (index, expected) in exact.iter().enumerate() {
                let approximate =
                    ann_neighbors(&engine, "ann_stress", field, &queries[index], ef).await;
                total += recall_at_10(expected, &approximate);
            }
            let recall = total / QUERIES as f64;
            println!("{field} (uniform) recall@10 at EF={ef}: {recall:.3}");
            assert!(
                recall >= required,
                "{field}: adversarial recall@10 at EF={ef} was {recall:.3}, \
                 below the documented bound {required}"
            );
        }
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct VectorSeed {
    record_id: String,
    owner_id: String,
    scope: String,
    embedding: Vec<f64>,
    embedding_dim: i64,
    updated_at: Datetime,
}

fn seed_row(id: String, owner: &str, embedding: Vec<f64>) -> VectorSeed {
    VectorSeed {
        record_id: id,
        owner_id: owner.to_string(),
        scope: "global".to_string(),
        embedding,
        embedding_dim: DIMENSION as i64,
        updated_at: Datetime::now(),
    }
}

async fn insert_rows(engine: &SurrealEngine, table: &str, rows: Vec<VectorSeed>) {
    for chunk in rows.chunks(100) {
        engine
            .execute_with(
                &format!("INSERT INTO {table} $rows;"),
                vec![("rows", value(chunk.to_vec()))],
            )
            .await
            .expect("the fixture rows are inserted");
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
struct AnnRow {
    record_id: String,
}

async fn ann_top_k(
    engine: &SurrealEngine,
    owner: &str,
    query: &[f64],
    k: usize,
    ef: usize,
) -> Vec<String> {
    let rows: Vec<AnnRow> = engine
        .query_with(
            &format!(
                "SELECT record_id, vector::distance::knn() AS distance FROM memory_vector \
                 WHERE owner_id = $owner AND embedding <|{k},{ef}|> $query \
                 ORDER BY distance LIMIT {k};"
            ),
            vec![("owner", value(owner)), ("query", value(query.to_vec()))],
        )
        .await
        .expect("the ANN query answers");
    rows.into_iter().map(|row| row.record_id).collect()
}

/// M12 owner-filter bound. ANN candidates are retrieved by distance; `owner_id`
/// is a filter on that candidate stream. The measured behavior on the pinned
/// server is that the owner equality is pushed into the ANN scan (a small owner
/// still receives its nearest rows even when they are far from the query), but
/// any *residual* predicate after the scan can only shrink the pool: asking for
/// K rows and then filtering can return fewer than K. Over-fetching K is the
/// only remedy that does not need a server-side filtered index.
#[tokio::test]
async fn owner_filter_is_applied_inside_the_ann_scan_and_residuals_shrink_the_pool() {
    let engine = isolated_engine("owner-filter").await;
    let near = unit_vector(7);
    let far: Vec<f64> = near.iter().map(|item| -item).collect();

    let mut rows = Vec::new();
    for index in 0..990 {
        rows.push(seed_row(
            format!("majority-{index}"),
            "owner-a",
            near.clone(),
        ));
    }
    for index in 0..10 {
        rows.push(seed_row(format!("small-{index}"), "owner-b", far.clone()));
    }
    insert_rows(&engine, "memory_vector", rows).await;

    // A post-filter implementation would return zero: the ten global nearest
    // are all owner-a. The owner equality is applied during the scan instead.
    let hits = ann_top_k(&engine, "owner-b", &near, K, 10).await;
    assert_eq!(
        hits.len(),
        K,
        "the small owner must still receive its rows even when they are far from the query"
    );
    assert!(hits.iter().all(|id| id.starts_with("small-")), "{hits:?}");

    // Residual predicates run after the ANN scan, so the returned pool can be
    // smaller than requested even though the owner has enough rows.
    let rows: Vec<AnnRow> = engine
        .query_with(
            "SELECT record_id FROM memory_vector \
             WHERE owner_id = $owner AND math::abs(embedding_dim) = 384 \
               AND embedding <|10,40|> $query \
             ORDER BY vector::distance::knn() LIMIT 10;",
            vec![("owner", value("owner-b")), ("query", value(near.clone()))],
        )
        .await
        .expect("the residual query answers");
    assert_eq!(
        rows.len(),
        K,
        "a non-selective residual predicate keeps the whole pool"
    );

    // A residual predicate is planned as a Filter above the KnnScan, so it can
    // only shrink the ANN pool after the scan; it is not a pre-filter and a
    // LIMIT of K can therefore return fewer than K rows. The plan is the proof:
    // a bare count assertion would hold whether the predicate ran before or
    // after the scan.
    let plan: String = engine
        .query_with(
            "EXPLAIN SELECT record_id FROM memory_vector \
             WHERE owner_id = $owner AND record_id IN $wanted \
               AND embedding <|10,40|> $query \
             ORDER BY vector::distance::knn() LIMIT 10;",
            vec![
                ("owner", value("owner-b")),
                ("query", value(near)),
                ("wanted", value(vec!["small-0".to_string()])),
            ],
        )
        .await
        .expect("EXPLAIN answers")
        .into_iter()
        .next()
        .expect("EXPLAIN returns one plan");
    let filter_at = plan
        .find("Filter")
        .expect("the residual query has a filter node");
    let knn_at = plan
        .find("KnnScan")
        .expect("the residual query has a KNN scan");
    assert!(
        filter_at < knn_at,
        "the residual predicate must be applied by a Filter above the KnnScan: {plan}"
    );
    assert!(
        plan[filter_at..knn_at].contains("record_id"),
        "the residual predicate must be the one in the filter above the scan: {plan}"
    );
}
