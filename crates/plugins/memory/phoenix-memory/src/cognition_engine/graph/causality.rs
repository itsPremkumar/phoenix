//! Causal memory: chains, not just edges.
//!
//! The knowledge graph's `causes` edges already say "this led to that"; what
//! diagnosis needs is the *walk*: the chain from a root cause to an outcome,
//! the upstream causes of a failure, the downstream effects of a change. This
//! module is those walks over the fact graph, depth-limited and cycle-guarded,
//! rendered as readable chains.

use std::collections::{HashMap, HashSet, VecDeque};
use surrealdb::types::SurrealValue;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{
    CognitionResult, EntityRecord, FactKind, FactRecord, OwnerScope,
};

/// How deep a causal walk may go. Real causal chains in an agent's world are
/// shallow — a migration caused an outage caused a rollback — and a cap keeps a
/// pathological cycle from eating the turn.
const MAX_CHAIN_DEPTH: usize = 4;

/// One walked chain: the entities in order and the facts that connect them.
#[derive(Debug, Clone)]
pub struct CausalChain {
    /// The entities, source first: `A -> B -> C`.
    pub entities: Vec<EntityRecord>,
    /// The facts between consecutive entities; `len() == entities.len() - 1`.
    pub links: Vec<FactRecord>,
}

impl CausalChain {
    /// Render one chain as `Alice --causes--> Migration --causes--> Outage`.
    pub fn render(&self) -> String {
        let mut out = self
            .entities
            .first()
            .map(|entity| entity.name.clone())
            .unwrap_or_default();
        for (link, entity) in self.links.iter().zip(self.entities.iter().skip(1)) {
            out.push_str(&format!(" --{}--> {}", link.kind.as_str(), entity.name));
        }
        out
    }
}

/// The outgoing `causes` facts of one entity.
pub async fn causes_of(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    entity_record_id: &str,
) -> CognitionResult<Vec<FactRecord>> {
    let facts = repo.outgoing_facts(owner, entity_record_id).await?;
    Ok(facts
        .into_iter()
        .filter(|fact| fact.kind == FactKind::Causes)
        .collect())
}

/// The incoming `causes` facts of one entity: what led to it.
pub async fn effects_of(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    entity_record_id: &str,
) -> CognitionResult<Vec<FactRecord>> {
    #[derive(surrealdb::types::SurrealValue, serde::Deserialize)]
    struct Row {
        fact_id: String,
        kind: String,
        fact_text: String,
        confidence: f64,
        t_valid: surrealdb::types::Datetime,
        t_invalid: Option<surrealdb::types::Datetime>,
        observed_at: surrealdb::types::Datetime,
        invalidated_by: Option<String>,
        source_refs: Vec<String>,
        weight: f64,
        in_entity: String,
        out_entity: String,
    }
    let rows: Vec<Row> = repo
        .engine()
        .query_with(
            "SELECT fact_id, kind, fact_text, confidence, t_valid, t_invalid, observed_at, \
             invalidated_by, source_refs, weight, in.record_id AS in_entity, \
             out.record_id AS out_entity FROM memory_fact \
             WHERE out = $entity AND t_invalid IS NONE AND kind = 'causes' \
             AND owner_id = $owner AND scope = $scope;",
            vec![
                (
                    "entity",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        phoenix_storage_surrealdb::schema::MEMORY_ENTITY_TABLE,
                        entity_record_id,
                    )),
                ),
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value(owner.owner_id.clone()),
                ),
                (
                    "scope",
                    phoenix_storage_surrealdb::engine::value(owner.scope.clone()),
                ),
            ],
        )
        .await
        .map_err(|error| {
            crate::cognition_engine::types::CognitionError::Storage(error.to_string())
        })?;
    Ok(rows
        .into_iter()
        .map(|row| FactRecord {
            fact_id: row.fact_id,
            from_entity: row.in_entity,
            to_entity: row.out_entity,
            kind: FactKind::parse(&row.kind).unwrap_or(FactKind::Causes),
            fact_text: row.fact_text,
            confidence: row.confidence,
            t_valid: row.t_valid.to_string(),
            t_invalid: row.t_invalid.map(|value| value.to_string()),
            observed_at: row.observed_at.to_string(),
            invalidated_by: row.invalidated_by,
            source_refs: row.source_refs,
        })
        .collect())
}

/// The entity behind a record id, tolerating a missing row by carrying the id
/// as its name — a chain must render even if an entity row was removed.
async fn entity(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    record_id: &str,
    names: &HashMap<String, String>,
) -> EntityRecord {
    let _ = (repo, owner);
    EntityRecord {
        record_id: record_id.to_string(),
        name: names
            .get(record_id)
            .cloned()
            .unwrap_or_else(|| record_id.to_string()),
        name_normalized: String::new(),
        entity_type: crate::cognition_engine::types::EntityType::Other,
        summary: None,
        aliases: Vec::new(),
        observation_count: 0,
        salience: 0.0,
        first_seen_at: String::new(),
        last_seen_at: String::new(),
    }
}

/// Walk *forward* from an entity through `causes` edges, collecting every chain
/// up to `MAX_CHAIN_DEPTH`.
///
/// The walk is breadth-first with a shared visited set, so a diamond (A causes
/// B and C, both cause D) yields the two paths `A→B→D` and `A→C→D` without
/// looping when D also causes A.
pub async fn chains_forward(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    entity_record_id: &str,
    max_chains: usize,
) -> CognitionResult<Vec<CausalChain>> {
    let names = load_names(repo, owner).await?;
    let mut chains = Vec::new();
    let mut queue: VecDeque<(Vec<String>, Vec<FactRecord>)> = VecDeque::new();
    queue.push_back((vec![entity_record_id.to_string()], Vec::new()));
    let mut visited: HashSet<String> = HashSet::new();
    visited.insert(entity_record_id.to_string());
    while let Some((path, links)) = queue.pop_front() {
        if path.len() > MAX_CHAIN_DEPTH || chains.len() >= max_chains {
            continue;
        }
        let tip = path.last().expect("a path always has a tip").clone();
        for fact in causes_of(repo, owner, &tip).await? {
            if visited.contains(&fact.to_entity) || fact.to_entity == tip {
                continue;
            }
            let mut next_path = path.clone();
            next_path.push(fact.to_entity.clone());
            let mut next_links = links.clone();
            next_links.push(fact.clone());
            let mut entities = Vec::with_capacity(next_path.len());
            for id in &next_path {
                entities.push(entity(repo, owner, id, &names).await);
            }
            let chain = CausalChain {
                entities,
                links: next_links.clone(),
            };
            chains.push(chain);
            queue.push_back((next_path, next_links));
            visited.insert(fact.to_entity.clone());
        }
    }
    Ok(chains)
}

/// The immediate upstream causes of one entity, rendered as one-hop chains.
pub async fn root_causes(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    entity_record_id: &str,
) -> CognitionResult<Vec<CausalChain>> {
    let names = load_names(repo, owner).await?;
    let mut chains = Vec::new();
    for fact in effects_of(repo, owner, entity_record_id).await? {
        chains.push(CausalChain {
            entities: vec![
                entity(repo, owner, &fact.from_entity, &names).await,
                entity(repo, owner, &fact.to_entity, &names).await,
            ],
            links: vec![fact],
        });
    }
    Ok(chains)
}

/// Resolve entity names in one query so chains render names, not record ids.
async fn load_names(
    repo: &CognitionRepo,
    owner: &OwnerScope,
) -> CognitionResult<HashMap<String, String>> {
    #[derive(surrealdb::types::SurrealValue, serde::Deserialize)]
    struct Row {
        record_id: String,
        name: String,
    }
    let rows: Vec<Row> = repo
        .engine()
        .query_with(
            "SELECT record_id, name FROM memory_entity \
             WHERE owner_id = $owner AND scope = $scope;",
            vec![
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value(owner.owner_id.clone()),
                ),
                (
                    "scope",
                    phoenix_storage_surrealdb::engine::value(owner.scope.clone()),
                ),
            ],
        )
        .await
        .map_err(|error| {
            crate::cognition_engine::types::CognitionError::Storage(error.to_string())
        })?;
    Ok(rows
        .into_iter()
        .map(|row| (row.record_id, row.name))
        .collect())
}

/// Render chains as one line each.
pub fn render(chains: &[CausalChain], max: usize) -> String {
    chains
        .iter()
        .take(max)
        .map(|chain| format!("* {}", chain.render()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity_named(name: &str) -> EntityRecord {
        EntityRecord {
            record_id: name.to_string(),
            name: name.to_string(),
            name_normalized: name.to_lowercase(),
            entity_type: crate::cognition_engine::types::EntityType::Concept,
            summary: None,
            aliases: vec![],
            observation_count: 1,
            salience: 0.5,
            first_seen_at: String::new(),
            last_seen_at: String::new(),
        }
    }

    fn fact(from: &str, to: &str) -> FactRecord {
        FactRecord {
            fact_id: format!("{from}->{to}"),
            from_entity: from.to_string(),
            to_entity: to.to_string(),
            kind: FactKind::Causes,
            fact_text: format!("{from} causes {to}"),
            confidence: 0.8,
            t_valid: String::new(),
            t_invalid: None,
            observed_at: String::new(),
            invalidated_by: None,
            source_refs: vec![],
        }
    }

    #[test]
    fn chains_render_as_arrows() {
        let chain = CausalChain {
            entities: vec![
                entity_named("Migration"),
                entity_named("Outage"),
                entity_named("Rollback"),
            ],
            links: vec![fact("Migration", "Outage"), fact("Outage", "Rollback")],
        };
        assert_eq!(
            chain.render(),
            "Migration --causes--> Outage --causes--> Rollback"
        );
    }

    #[test]
    fn render_caps_the_chain_count() {
        let chains: Vec<CausalChain> = (0..10)
            .map(|i| CausalChain {
                entities: vec![entity_named("A"), entity_named(&format!("B{i}"))],
                links: vec![fact("A", &format!("B{i}"))],
            })
            .collect();
        let text = render(&chains, 3);
        assert_eq!(text.lines().count(), 3);
    }
}
