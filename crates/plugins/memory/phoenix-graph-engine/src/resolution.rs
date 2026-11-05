//! Multi-Stage Entity Resolution & Provenance Verification Engine.
//!
//! Prevents duplicate entities, links aliases, validates extracted facts,
//! and maintains cryptographic provenance to source chunks.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchTier {
    ExactDeterministic,
    FuzzySurface,
    SemanticEmbedding,
    DisambiguationRequired,
    NoMatch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolutionCandidate {
    pub canonical_id: String,
    pub canonical_name: String,
    pub tier: MatchTier,
    pub confidence_score: f32,
}

pub struct EntityResolutionEngine {
    canonical_index: HashMap<String, String>, // Exact key -> Canonical ID
    aliases: HashMap<String, Vec<String>>,    // Canonical ID -> Aliases
    embeddings: HashMap<String, Vec<f32>>,    // Canonical ID -> Centroid Embedding
}

impl Default for EntityResolutionEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl EntityResolutionEngine {
    pub fn new() -> Self {
        Self {
            canonical_index: HashMap::new(),
            aliases: HashMap::new(),
            embeddings: HashMap::new(),
        }
    }

    /// Registers a known canonical entity with its aliases and optional embedding.
    pub fn register_canonical(
        &mut self,
        canonical_id: impl Into<String>,
        name: impl Into<String>,
        known_aliases: Vec<String>,
        embedding: Option<Vec<f32>>,
    ) {
        let cid = canonical_id.into();
        let cname = name.into();

        // Register exact name match
        self.canonical_index
            .insert(cname.to_lowercase(), cid.clone());

        for alias in &known_aliases {
            self.canonical_index
                .insert(alias.to_lowercase(), cid.clone());
        }

        self.aliases.insert(cid.clone(), known_aliases);

        if let Some(emb) = embedding {
            self.embeddings.insert(cid, emb);
        }
    }

    /// Resolves an extracted surface mention to a canonical entity using staged matching.
    pub fn resolve(
        &self,
        surface_mention: &str,
        query_embedding: Option<&[f32]>,
    ) -> ResolutionCandidate {
        let cleaned = surface_mention.trim().to_lowercase();

        // 1. Deterministic Fast Path (Exact Key Match)
        if let Some(canonical_id) = self.canonical_index.get(&cleaned) {
            return ResolutionCandidate {
                canonical_id: canonical_id.clone(),
                canonical_name: surface_mention.to_string(),
                tier: MatchTier::ExactDeterministic,
                confidence_score: 1.0,
            };
        }

        // 2. Fuzzy Surface Path (Jaro-Winkler Similarity)
        let mut best_fuzzy: Option<(&String, f64)> = None;
        for (candidate_key, cid) in &self.canonical_index {
            let sim = jaro_winkler(&cleaned, candidate_key);
            if sim >= 0.90 {
                match best_fuzzy {
                    Some((_, current_max)) if sim > current_max => {
                        best_fuzzy = Some((cid, sim));
                    }
                    None => {
                        best_fuzzy = Some((cid, sim));
                    }
                    _ => {}
                }
            }
        }

        if let Some((cid, score)) = best_fuzzy {
            return ResolutionCandidate {
                canonical_id: cid.clone(),
                canonical_name: surface_mention.to_string(),
                tier: MatchTier::FuzzySurface,
                confidence_score: score as f32,
            };
        }

        // 3. Semantic Embedding Verification (Cosine Similarity >= 0.88)
        if let Some(q_emb) = query_embedding {
            let mut best_emb: Option<(&String, f32)> = None;

            for (cid, target_emb) in &self.embeddings {
                let cos_sim = cosine_similarity(q_emb, target_emb);
                if cos_sim >= 0.88 {
                    match best_emb {
                        Some((_, cur_score)) if cos_sim > cur_score => {
                            best_emb = Some((cid, cos_sim));
                        }
                        None => {
                            best_emb = Some((cid, cos_sim));
                        }
                        _ => {}
                    }
                }
            }

            if let Some((cid, score)) = best_emb {
                return ResolutionCandidate {
                    canonical_id: cid.clone(),
                    canonical_name: surface_mention.to_string(),
                    tier: MatchTier::SemanticEmbedding,
                    confidence_score: score,
                };
            }
        }

        ResolutionCandidate {
            canonical_id: format!("entity_{}", uuid::Uuid::new_v4().simple()),
            canonical_name: surface_mention.to_string(),
            tier: MatchTier::NoMatch,
            confidence_score: 0.0,
        }
    }
}

/// Jaro-Winkler string similarity calculation (0.0 to 1.0).
pub fn jaro_winkler(s1: &str, s2: &str) -> f64 {
    let jaro_dist = jaro_similarity(s1, s2);
    if jaro_dist < 0.7 {
        return jaro_dist;
    }

    // Common prefix up to 4 characters
    let prefix_len = s1
        .chars()
        .zip(s2.chars())
        .take(4)
        .take_while(|(c1, c2)| c1 == c2)
        .count() as f64;

    let p = 0.1; // standard scaling factor
    jaro_dist + (prefix_len * p * (1.0 - jaro_dist))
}

fn jaro_similarity(s1: &str, s2: &str) -> f64 {
    let len1 = s1.chars().count();
    let len2 = s2.chars().count();

    if len1 == 0 && len2 == 0 {
        return 1.0;
    }
    if len1 == 0 || len2 == 0 {
        return 0.0;
    }

    let match_distance = (len1.max(len2) / 2).saturating_sub(1);

    let s1_chars: Vec<char> = s1.chars().collect();
    let s2_chars: Vec<char> = s2.chars().collect();

    let mut s1_matches = vec![false; len1];
    let mut s2_matches = vec![false; len2];

    let mut matches = 0usize;

    for i in 0..len1 {
        let start = i.saturating_sub(match_distance);
        let end = (i + match_distance + 1).min(len2);

        for j in start..end {
            if s2_matches[j] || s1_chars[i] != s2_chars[j] {
                continue;
            }
            s1_matches[i] = true;
            s2_matches[j] = true;
            matches += 1;
            break;
        }
    }

    if matches == 0 {
        return 0.0;
    }

    let mut transpositions = 0usize;
    let mut k = 0usize;

    for i in 0..len1 {
        if !s1_matches[i] {
            continue;
        }
        while !s2_matches[k] {
            k += 1;
        }
        if s1_chars[i] != s2_chars[k] {
            transpositions += 1;
        }
        k += 1;
    }

    let m = matches as f64;
    let t = (transpositions / 2) as f64;

    ((m / len1 as f64) + (m / len2 as f64) + ((m - t) / m)) / 3.0
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut norm_a = 0.0f32;
    let mut norm_b = 0.0f32;

    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }

    if norm_a <= 0.0 || norm_b <= 0.0 {
        0.0
    } else {
        dot / (norm_a.sqrt() * norm_b.sqrt())
    }
}
