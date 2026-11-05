//! Knowledge Graph with Multi-Source Claim Extraction & Contradiction Detection.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityType {
    Person,
    Organization,
    Product,
    Project,
    System,
    Topic,
    Location,
    Document,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeEntity {
    pub id: String,
    pub name: String,
    pub entity_type: EntityType,
    pub description: Option<String>,
    pub aliases: Vec<String>,
    pub properties: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    Unverified,
    Verified,
    Contradicted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeClaim {
    pub id: String,
    pub subject_entity_id: String,
    pub predicate: String,
    pub object_value: String,
    pub confidence: f32, // 0.0 - 1.0
    pub source_url: String,
    pub source_name: String,
    pub extraction_method: String,
    pub status: VerificationStatus,
    pub contradiction_notes: Option<String>,
    pub recorded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct KnowledgeGraphManager {
    entities: HashMap<String, KnowledgeEntity>,
    claims: HashMap<String, KnowledgeClaim>,
    entity_claims: HashMap<String, Vec<String>>, // entity_id -> claim_ids
}

impl KnowledgeGraphManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or updates an entity.
    pub fn upsert_entity(&mut self, entity: KnowledgeEntity) {
        self.entities.insert(entity.id.clone(), entity);
    }

    pub fn add_entity(
        &mut self,
        name: impl Into<String>,
        entity_type: EntityType,
        description: impl Into<String>,
    ) -> String {
        let id = format!("ent_{}", uuid::Uuid::new_v4().simple());
        self.entities.insert(
            id.clone(),
            KnowledgeEntity {
                id: id.clone(),
                name: name.into(),
                entity_type,
                description: Some(description.into()),
                aliases: Vec::new(),
                properties: HashMap::new(),
            },
        );
        id
    }

    pub fn add_claim(
        &mut self,
        subject_entity_id: impl Into<String>,
        predicate: impl Into<String>,
        object_value: impl Into<String>,
        confidence: f32,
        source_url: impl Into<String>,
        source_name: impl Into<String>,
    ) -> String {
        self.record_claim(
            subject_entity_id,
            predicate,
            object_value,
            confidence,
            source_url,
            source_name,
        )
    }

    pub fn get_claim(&self, claim_id: &str) -> Option<&KnowledgeClaim> {
        self.claims.get(claim_id)
    }

    pub fn total_entities(&self) -> usize {
        self.entities.len()
    }

    pub fn total_claims(&self) -> usize {
        self.claims.len()
    }

    /// Records a factual claim with provenance, evaluating for potential contradictions.
    pub fn record_claim(
        &mut self,
        subject_entity_id: impl Into<String>,
        predicate: impl Into<String>,
        object_value: impl Into<String>,
        confidence: f32,
        source_url: impl Into<String>,
        source_name: impl Into<String>,
    ) -> String {
        let sub_id = subject_entity_id.into();
        let pred = predicate.into();
        let val = object_value.into();
        let source_url = source_url.into();
        let source_name = source_name.into();
        let claim_id = uuid::Uuid::new_v4().to_string();

        let mut status = VerificationStatus::Unverified;
        let mut contradiction_notes = None;

        // Check for existing claims with same subject + predicate
        if let Some(existing_claim_ids) = self.entity_claims.get(&sub_id) {
            for existing_id in existing_claim_ids {
                if let Some(existing) = self.claims.get_mut(existing_id) {
                    if existing.predicate == pred {
                        if existing.object_value.to_lowercase() == val.to_lowercase() {
                            // Multiple sources agree -> Verified!
                            existing.status = VerificationStatus::Verified;
                            status = VerificationStatus::Verified;
                        } else {
                            // Conflict detected!
                            existing.status = VerificationStatus::Contradicted;
                            status = VerificationStatus::Contradicted;
                            let note = format!(
                                "Contradiction detected: '{}' ({}) vs '{}' ({})",
                                existing.object_value, existing.source_name, val, source_name
                            );
                            existing.contradiction_notes = Some(note.clone());
                            contradiction_notes = Some(note);
                        }
                    }
                }
            }
        }

        let claim = KnowledgeClaim {
            id: claim_id.clone(),
            subject_entity_id: sub_id.clone(),
            predicate: pred,
            object_value: val,
            confidence: confidence.clamp(0.0, 1.0),
            source_url: source_url.into(),
            source_name: source_name.into(),
            extraction_method: "llm_extract_v1".into(),
            status,
            contradiction_notes,
            recorded_at: Utc::now(),
        };

        self.claims.insert(claim_id.clone(), claim);
        self.entity_claims
            .entry(sub_id)
            .or_default()
            .push(claim_id.clone());

        claim_id
    }

    /// Retrieves all claims for an entity with their verification status.
    pub fn get_claims_for_entity(&self, entity_id: &str) -> Vec<&KnowledgeClaim> {
        self.entity_claims
            .get(entity_id)
            .map(|ids| ids.iter().filter_map(|id| self.claims.get(id)).collect())
            .unwrap_or_default()
    }

    /// Returns all claims currently in a Contradicted state requiring human attention or investigation.
    pub fn get_contradicted_claims(&self) -> Vec<&KnowledgeClaim> {
        self.claims
            .values()
            .filter(|c| c.status == VerificationStatus::Contradicted)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_claim_verification_and_contradiction() {
        let mut kg = KnowledgeGraphManager::new();

        // 1. First claim: Company Alpha pricing is $99
        let c1 = kg.record_claim(
            "comp-alpha",
            "price",
            "$99",
            0.9,
            "https://alpha.com",
            "Alpha Official",
        );
        assert_eq!(
            kg.claims.get(&c1).unwrap().status,
            VerificationStatus::Unverified
        );

        // 2. Second claim from blog: Company Alpha pricing is $49 (Conflicting!)
        let c2 = kg.record_claim(
            "comp-alpha",
            "price",
            "$49",
            0.8,
            "https://blog.com",
            "TechBlog",
        );

        // Both should now be marked Contradicted!
        assert_eq!(
            kg.claims.get(&c1).unwrap().status,
            VerificationStatus::Contradicted
        );
        assert_eq!(
            kg.claims.get(&c2).unwrap().status,
            VerificationStatus::Contradicted
        );
        assert_eq!(kg.get_contradicted_claims().len(), 2);
    }
}
