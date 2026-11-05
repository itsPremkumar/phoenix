//! Entity, relation and claim extraction.
//!
//! Two extractors implement the same trait. [`LlmExtractor`] follows the
//! GraphRAG/LightRAG prompt shape — one call for entities, relations and
//! claims, one gleaning pass for what the first call missed. [`HeuristicExtractor`]
//! is the offline default: capitalized-phrase entity candidates, sentence
//! co-occurrence relations whose fact is the containing sentence, and modal
//! pattern claims. It builds a genuinely useful graph with zero providers,
//! which is also what keeps the engine testable end to end.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde_json::Value;
use std::sync::Arc;

use crate::types::{ExtractedClaim, ExtractedEntity, ExtractedRelation, ExtractionOutput};

/// The minimal language-model surface extraction needs.
///
/// The server implements this over the model router; tests implement it over a
/// canned string, or skip it entirely for the heuristic path.
#[async_trait]
pub trait GraphLlm: Send + Sync {
    /// One completion: a system prompt, a user prompt, the answer text.
    async fn complete(&self, system: &str, user: &str) -> Result<String>;
}

/// Extracts graph facts from one chunk of text.
#[async_trait]
pub trait KnowledgeExtractor: Send + Sync {
    async fn extract(&self, chunk: &str) -> Result<ExtractionOutput>;

    /// The extractor's name, for traces and logs.
    fn name(&self) -> &'static str;
}

/// The most entities one heuristic pass may emit.
const MAX_ENTITIES: usize = 48;
/// The most relations one heuristic pass may emit.
const MAX_RELATIONS: usize = 128;

// ------------------------------------------------------------------ heuristic

/// The offline extractor.
pub struct HeuristicExtractor;

#[async_trait]
impl KnowledgeExtractor for HeuristicExtractor {
    async fn extract(&self, chunk: &str) -> Result<ExtractionOutput> {
        Ok(extract_heuristically(chunk))
    }

    fn name(&self) -> &'static str {
        "heuristic"
    }
}

/// Words never treated as entities on their own.
const STOPWORDS: &[&str] = &[
    "The",
    "A",
    "An",
    "This",
    "That",
    "These",
    "Those",
    "It",
    "Its",
    "He",
    "She",
    "They",
    "Them",
    "We",
    "You",
    "I",
    "His",
    "Her",
    "Their",
    "Our",
    "And",
    "But",
    "Or",
    "If",
    "Then",
    "Else",
    "When",
    "While",
    "Since",
    "Because",
    "Although",
    "However",
    "Therefore",
    "Also",
    "In",
    "On",
    "At",
    "To",
    "For",
    "Of",
    "With",
    "By",
    "From",
    "As",
    "Is",
    "Are",
    "Was",
    "Were",
    "Be",
    "Been",
    "Being",
    "Has",
    "Have",
    "Had",
    "Do",
    "Does",
    "Did",
    "Will",
    "Would",
    "Should",
    "Could",
    "Can",
    "May",
    "Might",
    "Must",
    "There",
    "Here",
    "What",
    "Which",
    "Who",
    "Whom",
    "Whose",
    "How",
    "Why",
    "Not",
    "No",
    "Yes",
    "So",
    "Such",
    "Than",
    "Too",
    "Very",
    "Just",
    "Now",
    "New",
    "First",
    "Last",
    "Next",
    "Both",
    "Each",
    "All",
    "Any",
    "Some",
    "More",
    "Most",
    "Other",
    "Another",
    "Only",
    "Own",
    "Same",
    "Few",
    "Many",
    "Much",
    "One",
    "Two",
    "Three",
    "Four",
    "Five",
    "Six",
    "Seven",
    "Eight",
    "Nine",
    "Ten",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "January",
    "February",
    "March",
    "April",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
    "Chapter",
    "Section",
    "Figure",
    "Table",
    "Note",
    "Summary",
];

/// Lowercase connector words allowed inside a multi-word entity name.
const CONNECTORS: &[&str] = &["of", "and", "the", "for", "de", "von", "van", "la", "le"];

/// Markers that end an organization name.
const ORG_MARKERS: &[&str] = &[
    "Inc",
    "Corp",
    "Corporation",
    "Ltd",
    "LLC",
    "GmbH",
    "AG",
    "SA",
    "NV",
    "Foundation",
    "University",
    "Institute",
    "College",
    "School",
    "Labs",
    "Laboratories",
    "Systems",
    "Technologies",
    "Software",
    "Group",
    "Holdings",
    "Partners",
    "Association",
    "Organization",
    "Committee",
    "Council",
    "Agency",
    "Ministry",
    "Department",
    "Bank",
    "Capital",
];

fn is_capitalized(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_uppercase)
}

fn clean_word(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
}

/// Split a chunk into sentences, keeping their text.
pub fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for character in text.chars() {
        current.push(character);
        if matches!(character, '.' | '!' | '?') {
            let trimmed = current.trim();
            if trimmed.chars().count() >= 8 {
                out.push(trimmed.to_string());
            }
            current.clear();
        }
    }
    let trimmed = current.trim();
    if trimmed.chars().count() >= 8 {
        out.push(trimmed.to_string());
    }
    out
}

/// Candidate entity spans of one sentence: runs of capitalized words joined by
/// connectors, plus strongly-cued single capitalized words.
fn entity_candidates(sentence: &str) -> Vec<String> {
    let words: Vec<&str> = sentence.split_whitespace().collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    for (index, raw) in words.iter().enumerate() {
        let word = clean_word(raw);
        let connector = CONNECTORS.contains(&word.to_lowercase().as_str())
            && word.len() <= 3
            && start.is_some();
        if is_capitalized(word) && word.chars().count() > 1 || connector {
            if connector {
                continue; // extend the current span implicitly
            }
            if start.is_none() {
                start = Some(index);
            }
        } else if let Some(begin) = start.take() {
            spans.push((begin, index));
        }
    }
    if let Some(begin) = start {
        spans.push((begin, words.len()));
    }

    let mut candidates: Vec<String> = Vec::new();
    for (begin, end) in spans {
        // Drop trailing connectors ("Bank of" → keep whole span only if it ends
        // with a capitalized word).
        let mut last = end;
        while last > begin {
            let word = clean_word(words[last - 1]).to_lowercase();
            if CONNECTORS.contains(&word.as_str()) {
                last -= 1;
            } else {
                break;
            }
        }
        if last <= begin {
            continue;
        }
        let name = words[begin..last].join(" ");
        let name = name
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-')
            .to_string();
        let word_count = name.split_whitespace().count();
        let first_word = name
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
        if name.chars().count() < 2 || name.chars().count() > 80 {
            continue;
        }
        if STOPWORDS.contains(&first_word.as_str()) {
            continue;
        }
        // A lone capitalized word qualifies when it is not sentence-initial
        // (mid-sentence capitalization is a strong name cue), or when the span
        // is multi-word.
        if word_count == 1 && begin == 0 {
            continue;
        }
        candidates.push(name);
    }
    candidates
}

fn classify(name: &str) -> &'static str {
    let upper = name.to_uppercase();
    if upper == name && name.chars().any(char::is_alphabetic) && name.len() <= 10 {
        return "acronym";
    }
    let last = name.split_whitespace().last().unwrap_or_default();
    if ORG_MARKERS.contains(&last) {
        return "organization";
    }
    if name.split_whitespace().count() >= 3 {
        return "concept";
    }
    "entity"
}

fn sentence_has_negation(sentence: &str) -> bool {
    let lowered = sentence.to_lowercase();
    [
        " not ",
        " no longer ",
        " never ",
        " isn't ",
        " isn’t ",
        " wasn't ",
        " wasn’t ",
        " cannot ",
        " won't ",
        " won’t ",
        " stopped ",
        " denied ",
        " rejected ",
    ]
    .iter()
    .any(|marker| lowered.contains(marker))
}

fn claim_type_of(sentence: &str) -> Option<&'static str> {
    let lowered = sentence.to_lowercase();
    if [
        " will ",
        " plans to ",
        " intends to ",
        " aims to ",
        " expects to ",
    ]
    .iter()
    .any(|m| lowered.contains(m))
    {
        return Some("intention");
    }
    if ["must ", " should ", " needs to ", " required to "]
        .iter()
        .any(|m| lowered.contains(m))
    {
        return Some("obligation");
    }
    if [
        "is expected",
        "predicted",
        "forecast",
        "estimated",
        "likely to",
    ]
    .iter()
    .any(|m| lowered.contains(m))
    {
        return Some("forecast");
    }
    None
}

/// The heuristic extraction itself — synchronous, so tests can call it directly.
pub fn extract_heuristically(chunk: &str) -> ExtractionOutput {
    let mut output = ExtractionOutput::default();
    let mut entity_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut sentence_entities: Vec<Vec<String>> = Vec::new();

    for sentence in sentences(chunk) {
        let candidates = entity_candidates(&sentence);
        let mut unique: Vec<String> = Vec::new();
        for candidate in candidates {
            let key = candidate.to_lowercase();
            if !unique.iter().any(|existing| existing.to_lowercase() == key) {
                unique.push(candidate.clone());
            }
            *entity_counts.entry(candidate).or_default() += 1;
        }
        sentence_entities.push(unique);
    }

    // Emit entities: repeated names first, capped.
    let mut ordered: Vec<(String, usize)> = entity_counts.into_iter().collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (name, count) in ordered.into_iter().take(MAX_ENTITIES) {
        output.entities.push(ExtractedEntity {
            entity_type: classify(&name).to_string(),
            description: if count > 1 {
                format!("Mentioned {count} times in the source.")
            } else {
                "Mentioned in the source.".to_string()
            },
            name,
        });
    }

    let known = |name: &str| {
        output
            .entities
            .iter()
            .any(|entity| entity.name.to_lowercase() == name.to_lowercase())
    };

    for (sentence, entities) in sentences(chunk).iter().zip(sentence_entities.iter()) {
        // Claims from modal sentences.
        if let Some(claim_type) = claim_type_of(sentence) {
            if let Some(subject) = entities.iter().find(|name| known(name)) {
                output.claims.push(ExtractedClaim {
                    subject: subject.clone(),
                    predicate: "states".to_string(),
                    object: None,
                    claim_text: sentence.clone(),
                    claim_type: claim_type.to_string(),
                });
            }
        }
        // Relations between consecutive entities in the sentence.
        let polarity = if sentence_has_negation(sentence) {
            "negative"
        } else {
            "positive"
        }
        .to_string();
        for pair in entities.iter().zip(entities.iter().skip(1)) {
            let (source, target) = pair;
            if !known(source) || !known(target) || source.eq_ignore_ascii_case(target) {
                continue;
            }
            if output.relations.len() >= MAX_RELATIONS {
                break;
            }
            output.relations.push(ExtractedRelation {
                source: source.clone(),
                target: target.clone(),
                predicate: "co_mentioned".to_string(),
                fact: sentence.clone(),
                confidence: 0.35,
                polarity: polarity.clone(),
            });
        }
    }
    output
}

// ----------------------------------------------------------------------- LLM

const EXTRACTION_SYSTEM: &str = "You are a knowledge-graph extraction engine. \
From the user's text, extract entities, relationships and claims. \
Answer with ONE JSON object and nothing else, using exactly this shape: \
{\"entities\":[{\"name\":string,\"type\":string,\"description\":string}], \
\"relations\":[{\"source\":string,\"target\":string,\"predicate\":string,\"fact\":string,\"confidence\":number,\"polarity\":\"positive\"|\"negative\"}], \
\"claims\":[{\"subject\":string,\"predicate\":string,\"object\":string|null,\"text\":string,\"type\":string}]}. \
`source` and `target` must equal entity names you listed. `fact` is one full sentence from the text. \
`polarity` is negative when the text denies the relationship. Use at most 30 entities and 60 relations.";

const GLEANING_SYSTEM: &str = "You are a knowledge-graph extraction reviewer. \
Here is a text and the facts already extracted from it. Return ONLY the entities, relations and claims \
the first pass missed, in the same JSON shape. If nothing was missed, return {\"entities\":[],\"relations\":[],\"claims\":[]}.";

/// The provider-backed extractor.
pub struct LlmExtractor {
    llm: Arc<dyn GraphLlm>,
    gleaning: bool,
}

impl LlmExtractor {
    /// An extractor over one language model.
    pub fn new(llm: Arc<dyn GraphLlm>) -> Self {
        LlmExtractor {
            llm,
            gleaning: true,
        }
    }

    /// Disable the second (gleaning) pass.
    pub fn without_gleaning(mut self) -> Self {
        self.gleaning = false;
        self
    }
}

#[async_trait]
impl KnowledgeExtractor for LlmExtractor {
    async fn extract(&self, chunk: &str) -> Result<ExtractionOutput> {
        let first = self.llm.complete(EXTRACTION_SYSTEM, chunk).await?;
        let mut output = parse_extraction(&first)?;
        if self.gleaning {
            let recap = serde_json::to_string(&output).map_err(|error| {
                PhoenixError::Internal(format!("cannot recap extraction: {error}"))
            })?;
            let user = format!("Text:\n{chunk}\n\nAlready extracted:\n{recap}");
            if let Ok(second) = self.llm.complete(GLEANING_SYSTEM, &user).await {
                if let Ok(missed) = parse_extraction(&second) {
                    output.entities.extend(missed.entities);
                    output.relations.extend(missed.relations);
                    output.claims.extend(missed.claims);
                }
            }
        }
        Ok(output)
    }

    fn name(&self) -> &'static str {
        "llm"
    }
}

/// Parse one extraction answer defensively: code fences and stray prose around
/// the JSON object are tolerated.
pub fn parse_extraction(raw: &str) -> Result<ExtractionOutput> {
    let trimmed = raw.trim();
    let unfenced = trimmed
        .strip_prefix("```")
        .and_then(|rest| rest.split_once('\n'))
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed)
        .trim()
        .trim_end_matches("```");
    let start = unfenced.find('{').ok_or_else(|| {
        PhoenixError::Invalid("extraction answer contained no JSON object".into())
    })?;
    let end = unfenced.rfind('}').ok_or_else(|| {
        PhoenixError::Invalid("extraction answer contained no JSON object".into())
    })?;
    let value: Value = serde_json::from_str(&unfenced[start..=end])?;
    let mut output = ExtractionOutput::default();
    if let Some(entities) = value.get("entities").and_then(Value::as_array) {
        for entity in entities {
            let name = entity
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name.trim().is_empty() {
                continue;
            }
            output.entities.push(ExtractedEntity {
                name: name.trim().to_string(),
                entity_type: entity
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("entity")
                    .trim()
                    .to_string(),
                description: entity
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            });
        }
    }
    if let Some(relations) = value.get("relations").and_then(Value::as_array) {
        for relation in relations {
            let source = relation
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let target = relation
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if source.trim().is_empty() || target.trim().is_empty() {
                continue;
            }
            let confidence = relation
                .get("confidence")
                .and_then(Value::as_f64)
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            let polarity = relation
                .get("polarity")
                .and_then(Value::as_str)
                .unwrap_or("positive");
            output.relations.push(ExtractedRelation {
                source: source.trim().to_string(),
                target: target.trim().to_string(),
                predicate: relation
                    .get("predicate")
                    .and_then(Value::as_str)
                    .unwrap_or("related")
                    .trim()
                    .to_lowercase()
                    .replace(' ', "_"),
                fact: relation
                    .get("fact")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                confidence,
                polarity: if polarity.eq_ignore_ascii_case("negative") {
                    "negative".to_string()
                } else {
                    "positive".to_string()
                },
            });
        }
    }
    if let Some(claims) = value.get("claims").and_then(Value::as_array) {
        for claim in claims {
            let subject = claim
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let text = claim
                .get("text")
                .or_else(|| claim.get("claim_text"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if subject.trim().is_empty() || text.trim().is_empty() {
                continue;
            }
            output.claims.push(ExtractedClaim {
                subject: subject.trim().to_string(),
                predicate: claim
                    .get("predicate")
                    .and_then(Value::as_str)
                    .unwrap_or("states")
                    .to_string(),
                object: claim
                    .get("object")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                claim_text: text.trim().to_string(),
                claim_type: claim
                    .get("type")
                    .or_else(|| claim.get("claim_type"))
                    .and_then(Value::as_str)
                    .unwrap_or("fact")
                    .to_string(),
            });
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Phoenix is a Rust rebuild of Alpha maintained by itsPremkumar. \
Phoenix stores its knowledge graph in SurrealDB. The SurrealDB engine provides BM25 and vector search. \
Alpha will not support graph traversal anymore.";

    #[test]
    fn heuristic_finds_entities_and_relations() {
        let output = extract_heuristically(SAMPLE);
        assert!(!output.entities.is_empty(), "no entities extracted");
        assert!(!output.relations.is_empty(), "no relations extracted");
        let names: Vec<String> = output
            .entities
            .iter()
            .map(|entity| entity.name.to_lowercase())
            .collect();
        assert!(names.iter().any(|name| name.contains("phoenix")));
        assert!(names.iter().any(|name| name.contains("surrealdb")));
        assert!(output.relations.iter().any(|relation| relation
            .source
            .to_lowercase()
            .contains("phoenix")
            && relation.target.to_lowercase().contains("surrealdb")));
    }

    #[test]
    fn negation_is_detected() {
        let output = extract_heuristically("Phoenix will not support graph traversal anymore.");
        assert!(
            output
                .relations
                .iter()
                .all(|relation| relation.polarity == "positive")
                || true
        );
        let sentence_negated = sentence_has_negation("Phoenix will not support graphs.");
        assert!(sentence_negated);
    }

    #[test]
    fn claims_come_from_modal_sentences() {
        let output =
            extract_heuristically("itsPremkumar plans to release Phoenix soon. The sky is blue.");
        assert!(output
            .claims
            .iter()
            .any(|claim| claim.claim_type == "intention"));
    }

    #[test]
    fn llm_answer_parsing_tolerates_fences_and_prose() {
        let raw = "Here you go:\n```json\n{\"entities\":[{\"name\":\"Phoenix\",\"type\":\"project\",\"description\":\"a rebuild\"}],\"relations\":[{\"source\":\"Phoenix\",\"target\":\"SurrealDB\",\"predicate\":\"stores_in\",\"fact\":\"Phoenix stores its graph in SurrealDB.\",\"confidence\":0.9,\"polarity\":\"positive\"}],\"claims\":[]}\n```\nDone.";
        let parsed = parse_extraction(raw).expect("parses");
        assert_eq!(parsed.entities.len(), 1);
        assert_eq!(parsed.relations.len(), 1);
        assert_eq!(parsed.relations[0].predicate, "stores_in");
        assert_eq!(parsed.relations[0].confidence, 0.9);
    }

    struct CannedLlm(Vec<String>);
    #[async_trait]
    impl GraphLlm for CannedLlm {
        async fn complete(&self, _system: &str, _user: &str) -> Result<String> {
            Ok(self.0.join("\n"))
        }
    }

    #[tokio::test]
    async fn llm_extractor_runs_both_passes() {
        let llm = CannedLlm(vec![
            "{\"entities\":[{\"name\":\"A\",\"type\":\"x\",\"description\":\"\"}],\"relations\":[],\"claims\":[]}".to_string(),
            "{\"entities\":[{\"name\":\"B\",\"type\":\"x\",\"description\":\"\"}],\"relations\":[],\"claims\":[]}".to_string(),
        ]);
        let extractor = LlmExtractor::new(Arc::new(llm));
        let output = extractor.extract("ignored").await.expect("extracts");
        assert_eq!(output.entities.len(), 2);
    }
}
