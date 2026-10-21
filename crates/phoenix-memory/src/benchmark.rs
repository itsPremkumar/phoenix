//! The retrieval benchmark.
//!
//! The Alpha specification asks for benchmarks of "retrieval quality, latency,
//! storage usage, and memory growth", and none of the ranking constants in this
//! subsystem — the RRF `k`, the conflict threshold, the context weights — are
//! measured. This module is the measuring instrument.
//!
//! The corpus is synthetic and the queries have known answers, which is what makes
//! the numbers repeatable. A synthetic corpus cannot tell you how the retrieval
//! behaves on *your* data; it can tell you that the pipeline finds what it is
//! supposed to find, how long that takes, and what it costs to store. Those are the
//! numbers a change to the ranking can be judged against.

use std::time::Instant;

use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::retrieval::{HybridRetriever, RetrievalOptions};
use crate::service::MemoryService;
use crate::types::MemoryType;

/// How the benchmark should run.
#[derive(Debug, Clone)]
pub struct BenchmarkOptions {
    /// How many records the synthetic corpus holds.
    pub records: usize,
    /// How many topics the corpus is divided into.
    pub topics: usize,
    /// How many queries to run.
    pub queries: usize,
    /// The depth the recall metrics are measured at.
    pub top_k: usize,
    /// The scope the corpus is written to.
    pub scope: String,
    /// Whether the corpus is removed when the benchmark finishes.
    pub cleanup: bool,
}

impl Default for BenchmarkOptions {
    fn default() -> Self {
        BenchmarkOptions {
            records: 200,
            topics: 20,
            queries: 40,
            top_k: 10,
            scope: "benchmark".to_string(),
            cleanup: true,
        }
    }
}

/// The result of one benchmark run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievalBenchmark {
    /// The number of records in the corpus.
    pub records: usize,
    /// The number of queries that were run.
    pub queries: usize,
    /// The fraction of the relevant records that appear in the top `k`.
    pub recall_at_k: f64,
    /// The fraction of the queries whose first result was relevant.
    pub precision_at_1: f64,
    /// The mean reciprocal rank of the first relevant result.
    pub mrr: f64,
    /// The normalized discounted cumulative gain at `k`.
    pub ndcg_at_k: f64,
    /// The median retrieval latency, in milliseconds.
    pub latency_p50_ms: f64,
    /// The ninety-fifth percentile retrieval latency, in milliseconds.
    pub latency_p95_ms: f64,
    /// The median write latency, in milliseconds.
    pub write_latency_p50_ms: f64,
    /// The bytes of content the corpus holds.
    pub corpus_bytes: usize,
    /// The average bytes per record.
    pub bytes_per_record: f64,
    /// The number of records that carried a vector.
    pub embedded: usize,
    /// The number of queries that found nothing at all.
    pub empty_recalls: usize,
    /// The per-query detail, for the cases that went wrong.
    pub cases: Vec<BenchmarkCase>,
}

/// What happened in one query.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkCase {
    pub query: String,
    /// The identifiers of the records that should have been found.
    pub expected: Vec<String>,
    /// The identifiers that were found.
    pub retrieved: Vec<String>,
    /// The rank of the first relevant result, or zero when there was none.
    pub first_relevant_rank: usize,
    pub latency_ms: f64,
    /// Whether the query found anything at all.
    pub hit: bool,
}

/// Run the benchmark.
pub async fn run_benchmark(
    service: &MemoryService,
    options: &BenchmarkOptions,
) -> Result<RetrievalBenchmark> {
    let records = options.records.clamp(10, 5_000);
    let topics = options.topics.clamp(1, 200);
    let queries = options.queries.clamp(1, 500);
    let top_k = options.top_k.clamp(1, 50);

    // A deterministic corpus: the same options always produce the same corpus, so
    // two runs are comparable.
    let mut generator = Generator::new(0x5eed_1234_9abc_def0);
    let mut expected: Vec<Vec<String>> = Vec::with_capacity(topics);
    let mut markers: Vec<String> = Vec::with_capacity(topics);
    let mut write_latencies: Vec<f64> = Vec::with_capacity(records);
    let mut corpus_bytes = 0usize;
    let mut embedded = 0usize;

    for topic in 0..topics {
        // Every topic has one distinctive marker. The queries use the same marker, so
        // the answer to each query is known.
        let marker = generator.token();
        markers.push(marker.clone());
        let mut ids = Vec::new();
        for index in 0..records.div_ceil(topics) {
            let content = format!(
                "the {marker} subsystem handles the {topic} concern of the {index} deployment; \
                 marker {marker} appears in the {topic} runbook and the {topic} checklist"
            );
            corpus_bytes += content.len();
            let started = Instant::now();
            let item = service
                .write(
                    crate::service::MemoryWrite::new(MemoryType::Note, content)
                        .in_scope(options.scope.clone())
                        .with_summary(format!("runbook note {topic}.{index}")),
                )
                .await?;
            write_latencies.push(started.elapsed().as_secs_f64() * 1000.0);
            if item.embedded {
                embedded += 1;
            }
            ids.push(item.id);
        }
        expected.push(ids);
    }

    // The queries ask for one topic each, using the same distinctive marker the
    // records carry, so the answer is known.
    let retriever = HybridRetriever::new(service.clone());
    let mut cases = Vec::with_capacity(queries);
    let mut latencies: Vec<f64> = Vec::with_capacity(queries);
    let mut recall_hits = 0usize;
    let mut recall_total = 0usize;
    let mut reciprocal_ranks = 0usize;
    let mut ndcg_total = 0.0;
    let mut first_relevant = 0usize;
    let mut empty_recalls = 0usize;

    for query in 0..queries {
        let topic = query % topics;
        // The query uses the topic's own marker, so the records that answer it are
        // known in advance.
        let text = format!("{} runbook deployment", markers[topic]);
        let started = Instant::now();
        let hits = retriever
            .retrieve(
                &text,
                Some(&options.scope),
                &RetrievalOptions {
                    limit: top_k,
                    ..RetrievalOptions::default()
                },
            )
            .await?;
        let latency = started.elapsed().as_secs_f64() * 1000.0;
        latencies.push(latency);
        let retrieved: Vec<String> = hits.iter().map(|hit| hit.item.id.clone()).collect();
        let relevant = &expected[topic];
        let relevant_count = relevant.len();
        // The denominator is the total number of relevant records *across the queries*,
        // not across the corpus: every query asks for the same set.
        recall_total += relevant_count;
        let found = retrieved
            .iter()
            .filter(|id| relevant.contains(id))
            .count();
        if found > 0 {
            recall_hits += found;
            first_relevant += 1;
        }
        if retrieved.is_empty() {
            empty_recalls += 1;
        }
        let rank = retrieved
            .iter()
            .position(|id| relevant.contains(id))
            .map(|index| index + 1)
            .unwrap_or(0);
        if rank > 0 {
            reciprocal_ranks += 1;
        }
        let dcg: f64 = retrieved
            .iter()
            .enumerate()
            .map(|(index, id)| {
                if relevant.contains(id) {
                    1.0 / ((index + 2) as f64).log2()
                } else {
                    0.0
                }
            })
            .sum();
        let ideal: f64 = (0..relevant_count.min(top_k))
            .map(|index| 1.0 / ((index + 2) as f64).log2())
            .sum();
        if ideal > 0.0 {
            ndcg_total += dcg / ideal;
        }
        cases.push(BenchmarkCase {
            query: text,
            expected: relevant.clone(),
            retrieved,
            first_relevant_rank: rank,
            latency_ms: latency,
            hit: rank > 0,
        });
    }

    let total_relevant: usize = recall_total;
    let recall_at_k = if total_relevant == 0 {
        0.0
    } else {
        recall_hits as f64 / total_relevant as f64
    };

    let benchmark = RetrievalBenchmark {
        records,
        queries,
        recall_at_k,
        precision_at_1: first_relevant as f64 / queries as f64,
        mrr: reciprocal_ranks as f64 / queries as f64,
        ndcg_at_k: if queries == 0 {
            0.0
        } else {
            ndcg_total / queries as f64
        },
        latency_p50_ms: percentile(&mut latencies, 0.50),
        latency_p95_ms: percentile(&mut latencies, 0.95),
        write_latency_p50_ms: percentile(&mut write_latencies, 0.50),
        corpus_bytes,
        bytes_per_record: if records == 0 {
            0.0
        } else {
            corpus_bytes as f64 / records as f64
        },
        embedded,
        empty_recalls,
        cases,
    };

    if options.cleanup {
        cleanup(service, &options.scope).await?;
    }
    Ok(benchmark)
}

/// Remove the benchmark corpus.
async fn cleanup(service: &MemoryService, scope: &str) -> Result<()> {
    let rows = service
        .store()
        .list_memory_records(
            &phoenix_storage::MemoryRecordFilter {
                scope: Some(scope.to_string()),
                ..phoenix_storage::MemoryRecordFilter::default()
            },
            5_000,
        )
        .await?;
    for row in rows {
        service.store().delete_memory_record(&row.id).await?;
    }
    Ok(())
}

/// A percentile of a sample.
fn percentile(samples: &mut [f64], fraction: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let index = ((samples.len() - 1) as f64 * fraction.clamp(0.0, 1.0)).round() as usize;
    samples[index.min(samples.len() - 1)]
}

/// A deterministic generator of the corpus markers.
///
/// The corpus must be identical between two runs, or the numbers are not comparable.
/// A seeded linear congruential generator is enough for that and needs no dependency.
struct Generator {
    state: u64,
}

impl Generator {
    fn new(seed: u64) -> Self {
        Generator { state: seed }
    }

    fn next(&mut self) -> u64 {
        // The constants are the ones from Numerical Recipes.
        self.state = self
            .state
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.state
    }

    /// A short, pronounceable marker.
    fn token(&mut self) -> String {
        const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
        let mut token = String::with_capacity(8);
        for _ in 0..8 {
            let index = (self.next() % ALPHABET.len() as u64) as usize;
            token.push(ALPHABET[index] as char);
        }
        token
    }
}
