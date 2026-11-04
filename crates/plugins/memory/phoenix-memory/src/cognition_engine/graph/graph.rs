//! The bi-temporal entity knowledge graph: fact extraction, ingestion and fuzzy
//! entity matching.
//!
//! Fact extraction turns unstructured turn text into typed subject-object edges.
//! The heuristic pass is deterministic and always available; an optional LLM pass
//! above it raises recall and falls back to the heuristic on any failure, so a
//! degraded model can never leave the graph empty when prose was available. Fuzzy
//! matching uses character-trigram similarity because identity in conversation is
//! noisy — "the phoenix project", "Phoenix Project" and "phoenix projct" should
//! resolve to one node rather than fragmenting the graph the way exact-key lookup
//! would.

use std::collections::{HashMap, HashSet};

use surrealdb::types::{Datetime, SurrealValue};

use phoenix_storage_surrealdb::engine::value;

use crate::cognition_engine::repo::{normalize_name, CognitionRepo};
use crate::cognition_engine::types::*;

/// The LLM port the extractor uses when one is configured.
///
/// The port is deliberately minimal — one completion call returning text — so any
/// model backend can implement it, and the cognition layer stays free of model
/// client dependencies.
#[async_trait::async_trait]
pub trait CognitionLlm: Send + Sync {
    /// Complete one prompt and return the raw text of the reply.
    async fn complete(&self, system: &str, user: &str) -> Result<String, String>;
}

/// Character-trigram similarity between two names: the Jaccard overlap of the
/// lowercased character trigram sets.
///
/// Trigrams tolerate the small edit distances real conversation produces (typos,
/// articles, plural forms) without committing to a heavyweight string metric.
/// Identical names (after lowercasing) score 1.0; names too short to form any
/// trigram score 0.0 unless they are equal.
pub fn trigram_similarity(a: &str, b: &str) -> f32 {
    let a = a.to_lowercase();
    let b = b.to_lowercase();
    if a == b {
        return 1.0;
    }
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    if a_chars.len() < 3 || b_chars.len() < 3 {
        return 0.0;
    }
    let trigrams = |chars: &[char]| -> HashSet<Vec<char>> {
        chars.windows(3).map(|window| window.to_vec()).collect()
    };
    let (left, right) = (trigrams(&a_chars), trigrams(&b_chars));
    let intersection = left.intersection(&right).count();
    let union = left.len() + right.len() - intersection;
    if union == 0 {
        0.0
    } else {
        intersection as f32 / union as f32
    }
}

/// A batch of extracted facts, before they are related into the graph.
///
/// Extraction is decoupled from relation so callers can inspect, cap or log what
/// the extractor believed before anything is written.
#[derive(Debug, Clone)]
pub struct Extraction {
    /// The facts, in extraction order.
    pub facts: Vec<FactInput>,
}

/// Confidence the heuristic assigns to an explicit pattern match.
const PATTERN_CONFIDENCE: f64 = 0.55;
/// Confidence the heuristic assigns to a mere co-occurrence of two candidates.
const COOCCURRENCE_CONFIDENCE: f64 = 0.35;
/// The total fact cap per extraction: a long transcript must not flood the graph.
const MAX_FACTS: usize = 16;
/// Sentences longer than this are skipped: they are usually code or prose blobs
/// whose subject-object structure is not recoverable by pattern.
const MAX_SENTENCE_CHARS: usize = 400;

/// Words that can never carry entity identity on their own. A phrase made only of
/// these is dropped rather than minted into a node.
const PHRASE_STOPWORDS: &[&str] = &[
    "about", "after", "again", "all", "also", "always", "and", "any", "are", "because", "been",
    "before", "being", "both", "but", "can", "could", "did", "does", "done", "down", "each",
    "every", "for", "from", "had", "has", "have", "here", "how", "into", "is", "it", "its",
    "itself", "just", "like", "made", "make", "many", "may", "might", "more", "most", "much",
    "must", "not", "now", "of", "off", "on", "once", "only", "other", "our", "out", "over",
    "own", "same", "shall", "should", "so", "some", "such", "than", "that", "the", "their",
    "them", "then", "there", "these", "they", "this", "those", "through", "too", "under",
    "until", "up", "use", "used", "using", "very", "was", "way", "we", "well", "were", "what",
    "when", "where", "which", "while", "who", "whom", "why", "will", "with", "would", "you",
    "your",
];

/// Clause connectives that end an object phrase: everything after one belongs to
/// the next clause, not to the entity name.
const CLAUSE_CONNECTIVES: &[&str] = &[
    "and", "but", "or", "because", "which", "that", "who", "whom", "whose", "while", "when",
    "however",
];

/// Extract facts from prose with deterministic patterns: no model, no network, no
/// surprise. Sentences split on `.`, `!`, `?`, `;` and newlines; each may yield one
/// explicit pattern fact (confidence 0.55) plus at most one co-occurrence fact
/// between the two most salient capitalized phrases (confidence 0.35), capped at 16
/// facts overall.
///
/// Salience for candidates is phrase length: multi-word runs of capitalized tokens
/// ("Project Phoenix") beat single tokens ("Alice") because a longer name is a
/// stronger signal of a deliberate entity mention than a sentence-initial word.
pub fn extract_heuristic(text: &str, source_ref: Option<String>) -> Vec<FactInput> {
    let source_refs: Vec<String> = source_ref
        .filter(|reference| !reference.is_empty())
        .map(|reference| vec![reference])
        .unwrap_or_default();
    let mut facts: Vec<FactInput> = Vec::new();
    for sentence in text.split(|c: char| matches!(c, '.' | '!' | '?' | ';' | '\n')) {
        if facts.len() >= MAX_FACTS {
            break;
        }
        let sentence = sentence.trim();
        if sentence.is_empty() || sentence.chars().count() > MAX_SENTENCE_CHARS {
            continue;
        }
        let (raw, lower) = tokenize(sentence);
        // Explicit pattern first; its subject-object pair also seeds the
        // co-occurrence dedupe for this sentence.
        let mut pattern_pairs: Vec<(String, String)> = Vec::new();
        if let Some((subject_end, object_start, kind)) = match_pattern(&lower) {
            let subject_end = subject_range(&raw, subject_end);
            let object_end = object_range(&raw, &lower, object_start);
            if let (Some(from), Some(to)) = (
                clean_name(&raw[..subject_end]),
                clean_name(&raw[object_start..object_end]),
            ) {
                let (from_name, to_name) = (normalize_name(&from), normalize_name(&to));
                if !from_name.is_empty() && !to_name.is_empty() && from_name != to_name {
                    pattern_pairs.push((from_name.clone(), to_name.clone()));
                    facts.push(FactInput {
                        from_name,
                        to_name,
                        kind,
                        fact_text: sentence.to_string(),
                        confidence: PATTERN_CONFIDENCE,
                        t_valid: None,
                        source_refs: source_refs.clone(),
                    });
                }
            }
        }
        // One co-occurrence fact per sentence, between the two highest-salience
        // candidates, unless a pattern already relates that same pair.
        if let Some((first, second)) = top_two_candidates(&raw) {
            let (from, to) = if first.0 <= second.0 {
                (&first.1, &second.1)
            } else {
                (&second.1, &first.1)
            };
            let (from_name, to_name) = (normalize_name(from), normalize_name(to));
            let duplicated = pattern_pairs.iter().any(|(left, right)| {
                (left == &from_name && right == &to_name)
                    || (left == &to_name && right == &from_name)
            });
            if !duplicated && !from_name.is_empty() && !to_name.is_empty() && from_name != to_name
            {
                facts.push(FactInput {
                    from_name,
                    to_name,
                    kind: FactKind::Related,
                    fact_text: sentence.to_string(),
                    confidence: COOCCURRENCE_CONFIDENCE,
                    t_valid: None,
                    source_refs: source_refs.clone(),
                });
            }
        }
    }
    facts.truncate(MAX_FACTS);
    facts
}

/// Split a sentence into its raw tokens and a punctuation-stripped lowercase copy
/// for pattern matching.
fn tokenize(sentence: &str) -> (Vec<String>, Vec<String>) {
    let raw: Vec<String> = sentence.split_whitespace().map(str::to_string).collect();
    let lower: Vec<String> = raw
        .iter()
        .map(|token| {
            token
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .collect();
    (raw, lower)
}

/// The first index where `pattern` occurs in `lower`.
fn find_sequence(lower: &[String], pattern: &[&str]) -> Option<usize> {
    if pattern.is_empty() || pattern.len() > lower.len() {
        return None;
    }
    (0..=lower.len() - pattern.len()).find(|&start| {
        lower[start..start + pattern.len()]
            .iter()
            .zip(pattern)
            .all(|(token, expected)| token == expected)
    })
}

/// Match the explicit subject-object patterns against one sentence's tokens.
///
/// Returns `(subject_end, object_start, kind)` — the subject is everything before
/// the marker, the object everything after it. Longer markers are checked first so
/// "happened before" wins over a bare "before" and "is located in" wins over the
/// weaker copula patterns.
fn match_pattern(lower: &[String]) -> Option<(usize, usize, FactKind)> {
    if let Some(index) = find_sequence(lower, &["is", "located", "in"]) {
        return Some((index, index + 3, FactKind::LocatedIn));
    }
    if let Some(index) = find_sequence(lower, &["is", "a"]) {
        return Some((index, index + 2, FactKind::PartOf));
    }
    if let Some(index) = find_sequence(lower, &["is", "an"]) {
        return Some((index, index + 2, FactKind::PartOf));
    }
    if let Some(index) = find_sequence(lower, &["are"]) {
        return Some((index, index + 1, FactKind::PartOf));
    }
    for marker in ["caused", "causes"] {
        if let Some(index) = find_sequence(lower, &[marker]) {
            return Some((index, index + 1, FactKind::Causes));
        }
    }
    if let Some(index) = find_sequence(lower, &["prefers"]) {
        return Some((index, index + 1, FactKind::Prefers));
    }
    if let Some(index) = find_sequence(lower, &["owns"]) {
        return Some((index, index + 1, FactKind::Owns));
    }
    if let Some(index) = find_sequence(lower, &["works", "on"]) {
        return Some((index, index + 2, FactKind::WorksOn));
    }
    if let Some(index) = find_sequence(lower, &["happened", "before"]) {
        return Some((index, index + 2, FactKind::Precedes));
    }
    if let Some(index) = find_sequence(lower, &["before"]) {
        return Some((index, index + 1, FactKind::Precedes));
    }
    if let Some(index) = find_sequence(lower, &["uses"]) {
        return Some((index, index + 1, FactKind::Related));
    }
    None
}

/// Where the subject phrase ends: at the first comma, whichever comes first.
fn subject_range(raw: &[String], end: usize) -> usize {
    (0..end)
        .find(|&index| raw[index].ends_with(','))
        .unwrap_or(end)
}

/// Where the object phrase ends: at the first comma or clause connective.
fn object_range(raw: &[String], lower: &[String], start: usize) -> usize {
    (start..raw.len())
        .find(|&index| raw[index].ends_with(',') || CLAUSE_CONNECTIVES.contains(&lower[index].as_str()))
        .unwrap_or(raw.len())
}

/// Clean a raw token span into an entity name: edge punctuation stripped, leading
/// articles dropped, stopword-only phrases rejected.
///
/// Returns `None` when nothing nameable remains — an empty span, an article like
/// "The", or a phrase built entirely of stopwords.
fn clean_name(tokens: &[String]) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for token in tokens {
        let trimmed = token.trim_matches(|c: char| !c.is_alphanumeric());
        if trimmed.is_empty() {
            continue;
        }
        // Strip leading articles only: "The Phoenix Project" is "Phoenix Project",
        // but a "the" inside a name is part of it.
        if words.is_empty() && matches!(trimmed.to_lowercase().as_str(), "the" | "a" | "an") {
            continue;
        }
        words.push(trimmed.to_string());
    }
    if words.is_empty() {
        return None;
    }
    if words
        .iter()
        .all(|word| PHRASE_STOPWORDS.contains(&word.to_lowercase().as_str()))
    {
        return None;
    }
    Some(words.join(" "))
}

/// The maximal runs of capitalized tokens in a sentence, cleaned, with their start
/// position. These are the sentence's candidate entities.
fn capitalized_phrases(raw: &[String]) -> Vec<(usize, String)> {
    let mut phrases: Vec<(usize, String)> = Vec::new();
    let mut run: Vec<String> = Vec::new();
    let mut run_start = 0usize;
    for (index, token) in raw.iter().enumerate() {
        let capitalized = token.chars().next().is_some_and(|c| c.is_uppercase());
        if capitalized {
            if run.is_empty() {
                run_start = index;
            }
            run.push(token.clone());
        } else if !run.is_empty() {
            if let Some(name) = clean_name(&run) {
                phrases.push((run_start, name));
            }
            run.clear();
        }
    }
    if let Some(name) = clean_name(&run) {
        phrases.push((run_start, name));
    }
    phrases
}

/// The two highest-salience candidate phrases of a sentence: longer phrases first,
/// ties broken by order of appearance.
fn top_two_candidates(raw: &[String]) -> Option<((usize, String), (usize, String))> {
    let mut phrases = capitalized_phrases(raw);
    // One mention per distinct name: repeated mentions of the same entity must not
    // crowd out a second entity.
    let mut seen: HashSet<String> = HashSet::new();
    phrases.retain(|(_, name)| seen.insert(normalize_name(name)));
    if phrases.len() < 2 {
        return None;
    }
    phrases.sort_by(|left, right| {
        let left_score = left.1.split_whitespace().count();
        let right_score = right.1.split_whitespace().count();
        right_score.cmp(&left_score).then(left.0.cmp(&right.0))
    });
    Some((phrases[0].clone(), phrases[1].clone()))
}

/// One fact as the LLM extraction schema describes it.
#[derive(Debug, serde::Deserialize)]
struct LlmFact {
    #[serde(default)]
    from: String,
    #[serde(default)]
    to: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    confidence: f64,
}

/// Ask the LLM for facts and parse them into an [`Extraction`].
///
/// Any failure — transport, non-JSON reply, unusable shape — returns `None` and the
/// caller falls back to the heuristic, because a heuristic graph beats an empty one.
async fn llm_extraction(
    llm: &dyn CognitionLlm,
    text: &str,
    source_ref: Option<String>,
) -> Option<Extraction> {
    let system = "You extract subject-object facts from text for an agent's knowledge graph. \
        Reply with JSON only, no prose: \
        {\"facts\":[{\"from\":\"entity name\",\"to\":\"entity name\",\
        \"kind\":\"related|causes|part_of|prefers|owns|located_in|works_on|precedes|contradicts|supports\",\
        \"text\":\"the fact in one sentence\",\"confidence\":0.0}]} \
        Both names must be short noun phrases drawn from the text.";
    let raw = match llm.complete(system, text).await {
        Ok(raw) => raw,
        Err(error) => {
            tracing::warn!(error = %error, "cognition: llm extraction failed, falling back to heuristics");
            return None;
        }
    };
    // Models fence JSON in code blocks often enough that the fences are stripped
    // before parsing instead of failing the whole pass.
    let trimmed = raw.trim();
    let trimmed = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .unwrap_or(trimmed)
        .trim();
    let trimmed = trimmed.strip_suffix("```").unwrap_or(trimmed).trim();
    let value: serde_json::Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(error = %error, "cognition: llm extraction was not valid JSON, falling back to heuristics");
            return None;
        }
    };
    let items: Vec<serde_json::Value> = match &value {
        serde_json::Value::Array(items) => items.clone(),
        serde_json::Value::Object(map) => map
            .get("facts")
            .and_then(|facts| facts.as_array())
            .cloned()
            .unwrap_or_default(),
        _ => return None,
    };
    let mut facts = Vec::new();
    for item in items {
        let Ok(fact) = serde_json::from_value::<LlmFact>(item) else {
            continue;
        };
        let Some(kind) = FactKind::parse(&fact.kind) else {
            // An unknown kind cannot cross the schema's ASSERT list; skip the fact.
            continue;
        };
        let from = fact.from.trim();
        let to = fact.to.trim();
        if from.is_empty() || to.is_empty() {
            continue;
        }
        let fact_text = fact.text.trim();
        facts.push(FactInput {
            from_name: normalize_name(from),
            to_name: normalize_name(to),
            kind,
            fact_text: if fact_text.is_empty() {
                format!("{from} {} {to}", kind.as_str())
            } else {
                fact_text.to_string()
            },
            confidence: fact.confidence.clamp(0.0, 1.0),
            t_valid: None,
            source_refs: source_ref
                .clone()
                .filter(|reference| !reference.is_empty())
                .map(|reference| vec![reference])
                .unwrap_or_default(),
        });
    }
    Some(Extraction { facts })
}

/// Ingest prose into the knowledge graph: extract facts, then relate each one.
///
/// With an LLM the extraction prompt runs first and the heuristic is the fallback
/// on any failure; without one the heuristic runs alone. Individual facts that the
/// store refuses are logged and skipped — one malformed sentence must not lose the
/// rest of the turn's knowledge.
pub async fn ingest_text(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    text: &str,
    source_ref: Option<String>,
    llm: Option<&dyn CognitionLlm>,
) -> CognitionResult<Vec<FactRecord>> {
    let extraction = match llm {
        Some(llm) => llm_extraction(llm, text, source_ref.clone()).await,
        None => None,
    }
    .unwrap_or_else(|| Extraction {
        facts: extract_heuristic(text, source_ref),
    });
    let mut records = Vec::with_capacity(extraction.facts.len());
    for input in extraction.facts {
        match repo.relate_fact(owner, &input).await {
            Ok(record) => records.push(record),
            Err(error) => {
                tracing::warn!(
                    error = %error,
                    from = %input.from_name,
                    to = %input.to_name,
                    kind = input.kind.as_str(),
                    "cognition: fact skipped during ingestion"
                );
            }
        }
    }
    Ok(records)
}

/// Resolve an entity by name, falling back to fuzzy trigram matching.
///
/// Exact (normalized) identity wins so a precise mention is never shadowed by a
/// similar one; otherwise the best candidate above `threshold` is returned, so
/// "phoenix projct" still reaches the right node instead of minting a duplicate.
pub async fn fuzzy_find_entity(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    name: &str,
    threshold: f32,
) -> CognitionResult<Option<EntityRecord>> {
    if normalize_name(name).is_empty() {
        return Ok(None);
    }
    if let Some(exact) = repo.get_entity_by_name(owner, name).await? {
        return Ok(Some(exact));
    }
    let candidates = repo.search_entities(owner, name, 8).await?;
    let mut best: Option<(f32, EntityRecord)> = None;
    for candidate in candidates {
        let score = trigram_similarity(name, &candidate.name_normalized);
        if score >= threshold && best.as_ref().is_none_or(|(top, _)| score > *top) {
            best = Some((score, candidate));
        }
    }
    Ok(best.map(|(_, entity)| entity))
}

/// The stored entity row shape, mirroring `repo`'s projection of `memory_entity`.
#[derive(Debug, Clone, SurrealValue, serde::Serialize, serde::Deserialize)]
struct EntityRow {
    pub record_id: String,
    pub name: String,
    pub name_normalized: String,
    pub entity_type: String,
    pub summary: Option<String>,
    pub aliases: Vec<String>,
    pub observation_count: i64,
    pub salience: f64,
    pub first_seen_at: Datetime,
    pub last_seen_at: Datetime,
}

fn storage(error: phoenix_storage_surrealdb::error::SurrealError) -> CognitionError {
    CognitionError::Storage(error.to_string())
}

fn entity_from_row(row: EntityRow) -> EntityRecord {
    EntityRecord {
        record_id: row.record_id,
        name: row.name,
        name_normalized: row.name_normalized,
        entity_type: EntityType::parse(&row.entity_type).unwrap_or(EntityType::Other),
        summary: row.summary,
        aliases: row.aliases,
        observation_count: row.observation_count,
        salience: row.salience,
        first_seen_at: row.first_seen_at.to_string(),
        last_seen_at: row.last_seen_at.to_string(),
    }
}

/// The one-hop neighborhood of an entity: its outgoing facts with each target
/// entity resolved.
///
/// One hop is what a recall context can afford and what a reader can follow;
/// multi-hop structure is `hippo`'s job. All targets are resolved in a single
/// engine query so a hub node does not turn into a query storm.
pub async fn entity_neighborhood(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    entity_record_id: &str,
    max_neighbors: usize,
) -> CognitionResult<Vec<(FactRecord, EntityRecord)>> {
    if max_neighbors == 0 {
        return Ok(Vec::new());
    }
    let facts = repo.outgoing_facts(owner, entity_record_id).await?;
    if facts.is_empty() {
        return Ok(Vec::new());
    }
    let mut ids: Vec<String> = Vec::new();
    for fact in &facts {
        if !ids.contains(&fact.to_entity) {
            ids.push(fact.to_entity.clone());
        }
    }
    let rows: Vec<EntityRow> = repo
        .engine()
        .query_with(
            "SELECT * FROM memory_entity \
             WHERE owner_id = $owner AND scope = $scope AND record_id IN $ids;",
            vec![
                ("owner", value(owner.owner_id.clone())),
                ("scope", value(owner.scope.clone())),
                ("ids", value(ids)),
            ],
        )
        .await
        .map_err(storage)?;
    let entities: HashMap<String, EntityRecord> = rows
        .into_iter()
        .map(|row| (row.record_id.clone(), entity_from_row(row)))
        .collect();
    let mut pairs = Vec::new();
    for fact in facts {
        if let Some(entity) = entities.get(&fact.to_entity) {
            pairs.push((fact, entity.clone()));
            if pairs.len() >= max_neighbors {
                break;
            }
        }
    }
    Ok(pairs)
}

/// Render a neighborhood as one line per fact, for recall contexts and logs.
///
/// The pair resolves the target entity; when a caller instead pairs a fact with its
/// source entity, the render still puts each name on the correct side.
pub fn render_neighborhood(facts: &[(FactRecord, EntityRecord)], limit: usize) -> String {
    facts
        .iter()
        .take(limit)
        .map(|(fact, entity)| {
            let (from, to) = if entity.record_id == fact.from_entity {
                (entity.name.as_str(), fact.to_entity.as_str())
            } else {
                (fact.from_entity.as_str(), entity.name.as_str())
            };
            format!(
                "- {from} --{}--> {to}: {} (confidence {:.2})",
                fact.kind.as_str(),
                fact.fact_text,
                fact.confidence
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigram_scores_identical_names_full() {
        assert!((trigram_similarity("surreal", "surreal") - 1.0).abs() < f32::EPSILON);
        assert!((trigram_similarity("Surreal", "surreal") - 1.0).abs() < f32::EPSILON);
        // Too short for trigrams, but equal: identity is identity.
        assert!((trigram_similarity("ab", "ab") - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn trigram_scores_short_unequal_names_zero() {
        assert!(trigram_similarity("ab", "cd").abs() < f32::EPSILON);
        assert!(trigram_similarity("ab", "abc").abs() < f32::EPSILON);
    }

    #[test]
    fn trigram_scores_partial_overlap_between() {
        let score = trigram_similarity("memory graph", "memory grab");
        assert!(score > 0.3 && score < 1.0);
    }

    #[test]
    fn heuristic_extracts_pattern_facts() {
        let text = "Alice works on Project Phoenix. Bob is a senior engineer. \
                    The outage caused the rollback. The server is located in Frankfurt. \
                    Alice owns the build pipeline.";
        let facts = extract_heuristic(text, Some("turn-1".into()));
        assert_eq!(facts.len(), 5);
        assert_eq!(facts[0].kind, FactKind::WorksOn);
        assert_eq!(facts[0].from_name, "alice");
        assert_eq!(facts[0].to_name, "project phoenix");
        assert!((facts[0].confidence - PATTERN_CONFIDENCE).abs() < 1e-9);
        assert_eq!(facts[1].kind, FactKind::PartOf);
        assert_eq!(facts[1].from_name, "bob");
        assert_eq!(facts[1].to_name, "senior engineer");
        assert_eq!(facts[2].kind, FactKind::Causes);
        assert_eq!(facts[2].from_name, "outage");
        assert_eq!(facts[2].to_name, "rollback");
        assert_eq!(facts[3].kind, FactKind::LocatedIn);
        assert_eq!(facts[3].to_name, "frankfurt");
        assert_eq!(facts[4].kind, FactKind::Owns);
        assert_eq!(facts[4].to_name, "build pipeline");
        assert!(facts.iter().all(|fact| fact.t_valid.is_none()));
        assert!(
            facts
                .iter()
                .all(|fact| fact.source_refs == vec!["turn-1".to_string()])
        );
    }

    #[test]
    fn heuristic_adds_one_cooccurrence_fact_per_sentence() {
        let facts = extract_heuristic("Alice met Carol at the offsite.", None);
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].kind, FactKind::Related);
        assert_eq!(facts[0].from_name, "alice");
        assert_eq!(facts[0].to_name, "carol");
        assert!((facts[0].confidence - COOCCURRENCE_CONFIDENCE).abs() < 1e-9);
        assert!(facts[0].source_refs.is_empty());
    }

    #[test]
    fn heuristic_skips_long_sentences_and_stopword_phrases() {
        let long = format!("Alice {} Bob. Alice met Carol.", "word ".repeat(120));
        let facts = extract_heuristic(&long, None);
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].kind, FactKind::Related);
    }

    #[test]
    fn heuristic_caps_fact_count() {
        let sentence = "Alice met Carol at the offsite. ";
        let text = sentence.repeat(30);
        assert_eq!(extract_heuristic(&text, None).len(), MAX_FACTS);
    }
}
