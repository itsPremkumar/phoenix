//! Full-text search verification (Task 16).
//!
//! Runs against the isolated external SurrealDB service through
//! `powershell/tests/Run-IsolatedDbTests.ps1`, never an embedded engine. The
//! tests pin the two analyzers defined by the 0104-era schema
//! (`0001_base.surql:4-12`), prove BM25 scoring is monotonic in term frequency,
//! prove a full-text query is planned as a `FullTextScan` over the expected
//! index, and prove the two `memory_item` full-text indexes serve two distinct
//! recall paths (so neither is redundant).
//!
//! Measured write cost of the duplicate FTS indexes (isolated store,
//! 1,000 rows x ~1,000-token text, two runs): no FTS ~0.44 s, `content` only
//! (snowball) ~6.3-6.6 s, `search_text` only (ascii) ~2.7-2.8 s, both
//! ~8.0-8.7 s. The second index costs about what its analyzer costs; both are
//! kept because the paths below need both matching semantics.

use phoenix_storage_surrealdb::{
    value, SurrealConfig, SurrealEndpoint, SurrealEngine, SurrealMemoryStore,
};
use serde::Deserialize;
use surrealdb::types::SurrealValue;

const OWNER: &str = "task16-search-owner";

/// Isolated namespace/database on the external test service. Fails closed when
/// the harness did not provide an endpoint: it must never fall back to the
/// production store from `config/endpoints.json`.
fn isolated_config(tag: &str) -> SurrealConfig {
    let url = std::env::var("PHOENIX_TEST_SURREAL_ENDPOINT")
        .expect("set PHOENIX_TEST_SURREAL_ENDPOINT to an isolated SurrealDB ws:// endpoint");
    SurrealConfig {
        endpoint: SurrealEndpoint::Remote { url },
        namespace: "phoenix_task16_search".to_string(),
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

async fn isolated_store(tag: &str) -> SurrealMemoryStore {
    SurrealMemoryStore::new(isolated_engine(tag).await)
}

#[derive(Debug, Deserialize, SurrealValue)]
struct Tokens {
    tokens: Vec<String>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct AnalyzerDefinition {
    analyzers: std::collections::BTreeMap<String, String>,
}

async fn analyze(engine: &SurrealEngine, analyzer: &str, text: &str) -> Vec<String> {
    let rows: Vec<Tokens> = engine
        .query_with(
            "RETURN { tokens: search::analyze($analyzer, $text) };",
            vec![("analyzer", value(analyzer)), ("text", value(text))],
        )
        .await
        .expect("search::analyze answers");
    rows.into_iter()
        .next()
        .expect("search::analyze returns one row")
        .tokens
}

/// Pins the tokenizer/filter output of both analyzers on English, code and CJK
/// samples. Any analyzer drift (a changed tokenizer, filter or order) changes
/// these vectors and fails here.
#[tokio::test]
async fn analyzers_are_pinned_on_english_code_and_cjk_samples() {
    let engine = isolated_engine("analyzers").await;

    let english = "The Quick brown FOX_jumps over-13 lazy dogs";
    assert_eq!(
        analyze(&engine, "phoenix_prose", english).await,
        ["the", "quick", "brown", "fox", "_", "jumps", "over", "-", "13", "lazy", "dogs",],
        "phoenix_prose tokenizes and lowercases but does not stem"
    );
    assert_eq!(
        analyze(&engine, "memory_text_analyzer", english).await,
        ["the", "quick", "brown", "fox", "_", "jump", "over", "-", "13", "lazi", "dog",],
        "memory_text_analyzer additionally applies the English snowball stemmer"
    );

    let code = "fn main() { println!(\"hello\"); }";
    let expected_code = [
        "fn", "main", "()", "{", "println", "!(\"", "hello", "\");", "}",
    ];
    assert_eq!(
        analyze(&engine, "phoenix_prose", code).await,
        expected_code,
        "code punctuation stays grouped by the class tokenizer"
    );
    assert_eq!(
        analyze(&engine, "memory_text_analyzer", code).await,
        expected_code,
        "stemming does not rewrite code tokens"
    );

    let cjk = "你好，世界。这是测试";
    assert_eq!(
        analyze(&engine, "phoenix_prose", cjk).await,
        ["Ni Hao", "Shi Jie", "Zhe Shi Ce Shi"],
        "phoenix_prose transliterates CJK through its ascii filter"
    );
    assert_eq!(
        analyze(&engine, "memory_text_analyzer", cjk).await,
        ["你好", "世界", "这是测试"],
        "memory_text_analyzer keeps CJK intact and splits on punctuation"
    );

    // The applied definitions are the 0001 source, not a drifted copy: pin
    // the exact filter chain as the server reports it.
    let rows: Vec<AnalyzerDefinition> = engine
        .query("INFO FOR DB;")
        .await
        .expect("INFO FOR DB answers");
    let analyzers = rows
        .into_iter()
        .next()
        .expect("INFO FOR DB returns one row")
        .analyzers;
    assert_eq!(
        analyzers.get("phoenix_prose").map(String::as_str),
        Some("DEFINE ANALYZER phoenix_prose TOKENIZERS BLANK,CLASS FILTERS LOWERCASE, ASCII"),
        "no analyzer drift for phoenix_prose"
    );
    assert_eq!(
        analyzers.get("memory_text_analyzer").map(String::as_str),
        Some(
            "DEFINE ANALYZER memory_text_analyzer TOKENIZERS BLANK,CLASS \
             FILTERS LOWERCASE, SNOWBALL(ENGLISH)"
        ),
        "no analyzer drift for memory_text_analyzer"
    );
}

#[derive(Debug, Deserialize, SurrealValue)]
struct Scored {
    record_id: String,
    score: f64,
}

/// BM25 must rank strictly higher as the query term repeats (equal document
/// lengths, so only term frequency moves) and must only rank matching rows.
#[tokio::test]
async fn full_text_scoring_is_monotonic_in_term_frequency() {
    let store = isolated_store("monotonic").await;
    let engine = store.engine().clone();

    let low = store
        .write_text(
            OWNER,
            "global",
            "semantic",
            "quasar zeta zeta zeta zeta",
            None,
            Vec::new(),
        )
        .await
        .expect("seed low");
    let mid = store
        .write_text(
            OWNER,
            "global",
            "semantic",
            "quasar quasar zeta zeta zeta",
            None,
            Vec::new(),
        )
        .await
        .expect("seed mid");
    let high = store
        .write_text(
            OWNER,
            "global",
            "semantic",
            "quasar quasar quasar zeta zeta",
            None,
            Vec::new(),
        )
        .await
        .expect("seed high");
    let absent = store
        .write_text(
            OWNER,
            "global",
            "semantic",
            "zeta zeta zeta zeta zeta",
            None,
            Vec::new(),
        )
        .await
        .expect("seed non-matching");

    for (field, index) in [
        ("content", "memory_item_text_search"),
        ("search_text", "memory_item_fts"),
    ] {
        let rows: Vec<Scored> = engine
            .query_with(
                &format!(
                    "SELECT record_id, search::score(0) AS score FROM memory_item \
                     WHERE owner_id = $owner AND {field} @0@ $q ORDER BY score DESC;"
                ),
                vec![("owner", value(OWNER)), ("q", value("quasar"))],
            )
            .await
            .expect("the BM25 query answers");

        let ids: Vec<&str> = rows.iter().map(|row| row.record_id.as_str()).collect();
        assert_eq!(
            ids,
            [high.as_str(), mid.as_str(), low.as_str()],
            "{index}: term frequency must order the rows and the non-matching row must be absent"
        );
        assert!(
            rows[0].score > rows[1].score && rows[1].score > rows[2].score && rows[2].score > 0.0,
            "{index}: BM25 must be strictly monotonic in term frequency, got {:?}",
            rows.iter().map(|row| row.score).collect::<Vec<_>>()
        );
    }

    let rows: Vec<Scored> = engine
        .query_with(
            "SELECT record_id, search::score(0) AS score FROM memory_item \
             WHERE owner_id = $owner AND content @0@ $q ORDER BY score DESC;",
            vec![("owner", value(OWNER)), ("q", value("quasar"))],
        )
        .await
        .expect("the BM25 query answers");
    assert!(
        rows.iter().all(|row| row.record_id != absent),
        "a row without the term must not be scored"
    );
}

#[tokio::test]
async fn full_text_queries_are_planned_as_index_scans() {
    let engine = isolated_engine("explain").await;

    for (field, expected_index) in [
        ("content", "memory_item_text_search"),
        ("search_text", "memory_item_fts"),
    ] {
        let plan: String = engine
            .query_with(
                &format!(
                    "EXPLAIN SELECT record_id FROM memory_item \
                     WHERE owner_id = $owner AND {field} @0@ $q ORDER BY search::score(0) DESC;"
                ),
                vec![("owner", value(OWNER)), ("q", value("quasar"))],
            )
            .await
            .expect("EXPLAIN answers")
            .into_iter()
            .next()
            .expect("EXPLAIN returns one plan");

        assert!(
            plan.contains("FullTextScan"),
            "a match must be a full-text scan, got: {plan}"
        );
        assert!(
            plan.contains(expected_index),
            "`{field} @0@` must choose `{expected_index}`, got: {plan}"
        );
        assert!(
            !plan.contains("TableScan"),
            "a full-text match must not fall back to a table scan, got: {plan}"
        );
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
struct MatchRow {
    record_id: String,
}

async fn matching_ids(engine: &SurrealEngine, field: &str, term: &str) -> Vec<String> {
    let rows: Vec<MatchRow> = engine
        .query_with(
            &format!(
                "SELECT record_id FROM memory_item \
                 WHERE owner_id = $owner AND {field} @0@ $q ORDER BY record_id;"
            ),
            vec![("owner", value(OWNER)), ("q", value(term))],
        )
        .await
        .expect("the match query answers");
    rows.into_iter().map(|row| row.record_id).collect()
}

/// The survey's duplicate-FTS finding: `memory_item_fts` (`search_text`,
/// `phoenix_prose`) and `memory_item_text_search` (`content`,
/// `memory_text_analyzer`) are both real. This pins the two capabilities that
/// make them non-redundant: the `search_text` index can match summary/tag-only
/// terms, the `content` index can match stemmed forms. Unifying them would lose
/// one of these.
#[tokio::test]
async fn the_two_memory_full_text_indexes_serve_distinct_capabilities() {
    let store = isolated_store("duplicate-fts").await;
    let engine = store.engine().clone();

    let summarized = store
        .write_text(
            OWNER,
            "global",
            "semantic",
            "xylophone tuning",
            Some("kumquat orchard notes"),
            vec!["maritime".to_string()],
        )
        .await
        .expect("seed a row whose summary carries the term");
    let inflected = store
        .write_text(
            OWNER,
            "global",
            "semantic",
            "the jumping foxes",
            None,
            Vec::new(),
        )
        .await
        .expect("seed an inflected row");

    assert_eq!(
        matching_ids(&engine, "search_text", "kumquat").await,
        [summarized.as_str()],
        "search_text (content + summary + tags) must match a summary-only term"
    );
    assert!(
        matching_ids(&engine, "content", "kumquat").await.is_empty(),
        "content alone must not match a summary-only term"
    );

    assert_eq!(
        matching_ids(&engine, "content", "jump").await,
        [inflected.as_str()],
        "content uses the snowball analyzer, so `jump` matches `jumping`"
    );
    assert!(
        matching_ids(&engine, "search_text", "jump")
            .await
            .is_empty(),
        "search_text uses phoenix_prose without stemming, so `jump` misses `jumping`"
    );

    // 0111: a missing summary must not be indexed as the literal token NONE.
    // The row above has no summary; before 0111 `@0@ 'none'` matched it.
    assert!(
        matching_ids(&engine, "search_text", "none")
            .await
            .is_empty(),
        "a summary-less row must not be indexed with the NONE sentinel"
    );
}
