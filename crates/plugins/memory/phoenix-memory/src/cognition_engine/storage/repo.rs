//! Typed SurrealDB access for the cognition tables.
//!
//! The module follows the store's own rules: record ids are never interpolated into
//! query strings (the SDK's typed entry points and bound parameters escape them),
//! every statement is `.check()`ed by the engine, and every read repeats the owner
//! predicate so one tenant's cognition never crosses into another's.
//!
//! Datetimes cross the boundary as SurrealDB `Datetime`s and as RFC 3339 strings in
//! the domain records, matching the rest of Phoenix.

use surrealdb::types::{Datetime, RecordId, SurrealValue};

use phoenix_storage_surrealdb::engine::{optional, value, SurrealEngine};
use phoenix_storage_surrealdb::schema::{
    MEMORY_AFFECT_TABLE, MEMORY_AGENT_MODEL_TABLE, MEMORY_BANDIT_TABLE, MEMORY_BLACKBOARD_TABLE,
    MEMORY_CALIBRATION_TABLE, MEMORY_CUE_HIT_TABLE, MEMORY_ENTITY_TABLE, MEMORY_FACT_TABLE,
    MEMORY_FEEDBACK_TABLE, MEMORY_HANDOFF_TABLE, MEMORY_HIERARCHY_TABLE, MEMORY_PROFILE_TABLE,
    MEMORY_REFLECTION_TABLE, MEMORY_SENSORY_TABLE, MEMORY_SKILL_TABLE, MEMORY_TABLE,
    MEMORY_UNKNOWN_TABLE, MEMORY_WORKING_PAGE_TABLE,
};

use crate::cognition_engine::types::*;

/// The typed access layer over the cognition tables.
#[derive(Clone)]
pub struct CognitionRepo {
    engine: SurrealEngine,
}

/// The current time as a SurrealDB datetime.
pub fn now_datetime() -> Datetime {
    Datetime::now()
}

/// Parse an RFC 3339 timestamp into a SurrealDB datetime.
pub fn datetime_from_rfc3339(value: &str) -> CognitionResult<Datetime> {
    value
        .parse::<Datetime>()
        .map_err(|error| CognitionError::Record(format!("invalid RFC3339 datetime: {error}")))
}

/// Normalize an entity or subject name: trimmed, lowercased, inner whitespace folded.
pub fn normalize_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

// The internal SurrealDB row shapes. They mirror the schema fields; the domain
// records in `types` carry strings instead of `Datetime`s.
macro_rules! cognition_rows {
    ($($name:ident { $($field:ident : $ty:ty),+ $(,)? }),+ $(,)?) => {
        $(#[derive(Debug, Clone, SurrealValue, serde::Serialize, serde::Deserialize)]
        struct $name {
            pub id: RecordId,
            $(pub $field: $ty,)+
        })+
    };
}

cognition_rows! {
    EntityRow {
        record_id: String,
        name: String,
        name_normalized: String,
        entity_type: String,
        summary: Option<String>,
        aliases: Vec<String>,
        observation_count: i64,
        salience: f64,
        first_seen_at: Datetime,
        last_seen_at: Datetime,
    },
    FactRow {
        fact_id: String,
        kind: String,
        fact_text: String,
        confidence: f64,
        t_valid: Datetime,
        t_invalid: Option<Datetime>,
        observed_at: Datetime,
        invalidated_by: Option<String>,
        source_refs: Vec<String>,
        weight: f64,
        from_entity: String,
        to_entity: String,
    },
    ReflectionRow {
        record_id: String,
        tree_id: String,
        parent_id: Option<String>,
        depth: i64,
        question: Option<String>,
        statement: String,
        evidence_ids: Vec<String>,
        importance: f64,
        kind: String,
        created_at: Datetime,
    },
    CommunityRow {
        record_id: String,
        label: String,
        summary: Option<String>,
        members: Vec<String>,
        cohesion: f64,
        generation: i64,
        computed_at: Datetime,
    },
    ProfileRow {
        record_id: String,
        subject: String,
        kind: String,
        display_name: Option<String>,
        summary: String,
        facts: serde_json::Value,
        version: i64,
        source_refs: Vec<String>,
        created_at: Datetime,
        updated_at: Datetime,
    },
    AffectRow {
        valence: f64,
        arousal: f64,
        label: String,
        mood_note: Option<String>,
        updated_at: Datetime,
    },
    BlackboardRow {
        record_id: String,
        swarm_id: String,
        topic: String,
        key: String,
        content: String,
        content_kind: String,
        written_by: String,
        revision: i64,
        supersedes: Option<String>,
        superseded_by: Option<String>,
        state: String,
        created_at: Datetime,
        updated_at: Datetime,
    },
    BanditRow {
        strategy: String,
        pulls: i64,
        reward_sum: f64,
        reward_sq: f64,
        last_used_at: Option<Datetime>,
    },
    UnknownRow {
        record_id: String,
        question: String,
        why: Option<String>,
        salience: f64,
        state: String,
        attempts: i64,
        answer: Option<String>,
        created_at: Datetime,
        updated_at: Datetime,
    },
    HandoffRow {
        record_id: String,
        from_agent: String,
        to_agent: String,
        summary: String,
        payload: String,
        state: String,
        created_at: Datetime,
    },
    SkillRow {
        record_id: String,
        name: String,
        name_normalized: String,
        description: String,
        steps: String,
        triggers: Vec<String>,
        status: String,
        success_count: i64,
        failure_count: i64,
        version: i64,
        source_refs: Vec<String>,
        created_at: Datetime,
        updated_at: Datetime,
    },
    HierarchyRow {
        record_id: String,
        level: i64,
        parent_id: Option<String>,
        content: String,
        covers_from: Option<Datetime>,
        covers_to: Option<Datetime>,
        source_ids: Vec<String>,
        token_count: i64,
        created_at: Datetime,
    },
    AgentModelRow {
        record_id: String,
        subject_agent: String,
        observer_agent: String,
        trust: f64,
        skill_tags: Vec<String>,
        reliability_events: String,
        collaboration_count: i64,
        last_interaction_at: Option<Datetime>,
        notes: Option<String>,
        created_at: Datetime,
        updated_at: Datetime,
    },
    CalibrationRow {
        record_id: String,
        kind: String,
        statement: Option<String>,
        predicted_confidence: f64,
        outcome: Option<bool>,
        brier: Option<f64>,
        created_at: Datetime,
    },
    MeanRow {
        mean: Option<f64>,
    },
    CountRow {
        count: i64,
    },
}

impl CognitionRepo {
    /// Open the repo over an already-open engine. The schema is applied by the
    /// engine on open; this module never defines tables itself.
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    /// The engine underneath, for live queries and one-off statements.
    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    fn entity_id(record_id: &str) -> RecordId {
        RecordId::new(MEMORY_ENTITY_TABLE, record_id)
    }

    // ------------------------------------------------------------------ graph

    /// Create or observe an entity by name. Observing bumps the observation count,
    /// refreshes `last_seen_at` and lifts salience by 10% toward 1.
    pub async fn upsert_entity(
        &self,
        owner: &OwnerScope,
        name: &str,
        entity_type: EntityType,
        salience: f64,
    ) -> CognitionResult<EntityRecord> {
        let normalized = normalize_name(name);
        if normalized.is_empty() {
            return Err(CognitionError::Record("entity name is empty".into()));
        }
        let existing: Vec<EntityRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_entity \
                 WHERE owner_id = $owner AND scope = $scope AND name_normalized = $name \
                 LIMIT 1;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("name", value(normalized.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let now = now_datetime();
        if let Some(row) = existing.into_iter().next() {
            let salience = (row.salience + (1.0 - row.salience) * 0.1).clamp(0.0, 1.0);
            self.engine
                .execute_with(
                    "UPDATE $id SET observation_count = observation_count + 1, \
                     salience = $salience, last_seen_at = $now;",
                    vec![
                        ("id", value(Self::entity_id(&row.record_id))),
                        ("salience", value(salience)),
                        ("now", value(now.clone())),
                    ],
                )
                .await
                .map_err(storage)?;
            return Ok(EntityRecord {
                record_id: row.record_id,
                name: row.name,
                name_normalized: row.name_normalized,
                entity_type: EntityType::parse(&row.entity_type).unwrap_or(EntityType::Other),
                summary: row.summary,
                aliases: row.aliases,
                observation_count: row.observation_count + 1,
                salience,
                first_seen_at: row.first_seen_at.to_string(),
                last_seen_at: now.to_string(),
            });
        }
        let record_id = uuid();
        let record = EntityRecord {
            record_id: record_id.clone(),
            name: name.trim().to_string(),
            name_normalized: normalized,
            entity_type,
            summary: None,
            aliases: Vec::new(),
            observation_count: 1,
            salience: salience.clamp(0.0, 1.0),
            first_seen_at: now.to_string(),
            last_seen_at: now.to_string(),
        };
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 name = $name, name_normalized = $name_normalized, entity_type = $entity_type, \
                 observation_count = 1, salience = $salience, \
                 first_seen_at = $now, last_seen_at = $now, created_at = $now, updated_at = $now;",
                vec![
                    ("id", value(Self::entity_id(&record_id))),
                    ("record_id", value(record_id)),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("name", value(record.name.clone())),
                    ("name_normalized", value(record.name_normalized.clone())),
                    ("entity_type", value(entity_type.as_str())),
                    ("salience", value(record.salience)),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(record)
    }

    /// Read an entity by (normalized) name.
    pub async fn get_entity_by_name(
        &self,
        owner: &OwnerScope,
        name: &str,
    ) -> CognitionResult<Option<EntityRecord>> {
        let rows: Vec<EntityRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_entity \
                 WHERE owner_id = $owner AND scope = $scope AND name_normalized = $name LIMIT 1;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("name", value(normalize_name(name))),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.into_iter().next().map(entity_from_row))
    }

    /// Full-text entity lookup over the normalized names.
    pub async fn search_entities(
        &self,
        owner: &OwnerScope,
        query: &str,
        limit: u32,
    ) -> CognitionResult<Vec<EntityRecord>> {
        let rows: Vec<EntityRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_entity \
                 WHERE owner_id = $owner AND scope = $scope AND name_normalized @@ $query \
                 ORDER BY score DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("query", value(query.to_string())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.into_iter().map(entity_from_row).collect())
    }

    /// Assert a fact edge between two (possibly new) entities.
    ///
    /// A currently-valid duplicate (same endpoints and kind) strengthens the
    /// existing fact's confidence instead of creating a parallel edge; a contradicting
    /// restatement at a later event time invalidates the old edge and records the new
    /// one, keeping the graph's history.
    pub async fn relate_fact(
        &self,
        owner: &OwnerScope,
        input: &FactInput,
    ) -> CognitionResult<FactRecord> {
        let from = self
            .upsert_entity(owner, &input.from_name, EntityType::Other, 0.5)
            .await?;
        let to = self
            .upsert_entity(owner, &input.to_name, EntityType::Other, 0.5)
            .await?;
        let now = now_datetime();
        let t_valid = match &input.t_valid {
            Some(stamp) => datetime_from_rfc3339(stamp)?,
            None => now.clone(),
        };
        // A duplicate assertion strengthens the existing fact.
        let duplicates: Vec<FactRow> = self
            .engine
            .query_with(
                "SELECT *, in.record_id AS from_entity, out.record_id AS to_entity \
                 FROM memory_fact \
                 WHERE in = $from AND out = $to AND kind = $kind AND t_invalid IS NONE \
                 AND owner_id = $owner AND scope = $scope LIMIT 1;",
                vec![
                    ("from", value(Self::entity_id(&from.record_id))),
                    ("to", value(Self::entity_id(&to.record_id))),
                    ("kind", value(input.kind.as_str())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let fact_id;
        let confidence;
        if let Some(row) = duplicates.into_iter().next() {
            confidence = (row.confidence + (1.0 - row.confidence) * 0.25).clamp(0.0, 1.0);
            let source: Option<String> = input
                .source_refs
                .first()
                .filter(|source| !source.is_empty())
                .cloned();
            let sql = if source.is_some() {
                "UPDATE $id SET confidence = $confidence, observed_at = $now, \
                 source_refs = array::append(source_refs, $source);"
            } else {
                "UPDATE $id SET confidence = $confidence, observed_at = $now;"
            };
            let mut params = vec![
                ("id", value(fact_row_id(&row.fact_id))),
                ("confidence", value(confidence)),
                ("now", value(now.clone())),
            ];
            if let Some(source) = source {
                params.push(("source", value(source)));
            }
            self.engine
                .execute_with(sql, params)
                .await
                .map_err(storage)?;
            fact_id = row.fact_id;
        } else {
            // An assertion that restates the same endpoints and kind with a later
            // event time invalidates the older fact (Zep's invalidation, not delete).
            if input.t_valid.is_some() {
                let superseded: Vec<FactRow> = self
                    .engine
                    .query_with(
                        "SELECT fact_id FROM memory_fact \
                         WHERE in = $from AND out = $to AND kind = $kind AND t_invalid IS NONE \
                         AND owner_id = $owner AND scope = $scope AND t_valid < $t_valid LIMIT 8;",
                        vec![
                            ("from", value(Self::entity_id(&from.record_id))),
                            ("to", value(Self::entity_id(&to.record_id))),
                            ("kind", value(input.kind.as_str())),
                            ("owner", value(owner.owner_id.clone())),
                            ("scope", value(owner.scope.clone())),
                            ("t_valid", value(t_valid.clone())),
                        ],
                    )
                    .await
                    .map_err(storage)?;
                for stale in superseded {
                    self.invalidate_fact(owner, &stale.fact_id, None).await?;
                }
            }
            fact_id = uuid();
            confidence = input.confidence.clamp(0.0, 1.0);
            self.engine
                .execute_with(
                    "RELATE $from->$edge->$to SET \
                     fact_id = $fact_id, owner_id = $owner, scope = $scope, kind = $kind, \
                     fact_text = $fact_text, confidence = $confidence, t_valid = $t_valid, \
                     observed_at = $now, source_refs = $sources, weight = $weight;",
                    vec![
                        ("from", value(Self::entity_id(&from.record_id))),
                        (
                            "edge",
                            value(RecordId::new(MEMORY_FACT_TABLE, fact_id.clone())),
                        ),
                        ("to", value(Self::entity_id(&to.record_id))),
                        ("fact_id", value(fact_id.clone())),
                        ("owner", value(owner.owner_id.clone())),
                        ("scope", value(owner.scope.clone())),
                        ("kind", value(input.kind.as_str())),
                        ("fact_text", value(input.fact_text.clone())),
                        ("confidence", value(confidence)),
                        ("t_valid", value(t_valid)),
                        ("now", value(now)),
                        ("sources", value(input.source_refs.clone())),
                        ("weight", value(confidence)),
                    ],
                )
                .await
                .map_err(storage)?;
        }
        Ok(FactRecord {
            fact_id,
            from_entity: from.record_id,
            to_entity: to.record_id,
            kind: input.kind,
            fact_text: input.fact_text.clone(),
            confidence,
            t_valid: input
                .t_valid
                .clone()
                .unwrap_or_else(|| now_datetime().to_string()),
            t_invalid: None,
            observed_at: now_datetime().to_string(),
            invalidated_by: None,
            source_refs: input.source_refs.clone(),
        })
    }

    /// Invalidate a fact: the event-time end of its validity. History is kept.
    pub async fn invalidate_fact(
        &self,
        owner: &OwnerScope,
        fact_id: &str,
        by_fact_id: Option<String>,
    ) -> CognitionResult<()> {
        self.engine
            .execute_with(
                "UPDATE $id SET t_invalid = $now, invalidated_by = $by \
                 WHERE owner_id = $owner AND scope = $scope;",
                vec![
                    ("id", value(fact_row_id(fact_id))),
                    ("now", value(now_datetime())),
                    ("by", optional(by_fact_id)),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    /// The out-edges of one entity that are still valid.
    pub async fn outgoing_facts(
        &self,
        owner: &OwnerScope,
        entity_record_id: &str,
    ) -> CognitionResult<Vec<FactRecord>> {
        let rows: Vec<FactRow> = self
            .engine
            .query_with(
                "SELECT fact_id, kind, fact_text, confidence, t_valid, t_invalid, observed_at, \
                 invalidated_by, source_refs, weight, in.record_id AS from_entity, \
                 out.record_id AS to_entity \
                 FROM memory_fact \
                 WHERE in = $entity AND t_invalid IS NONE \
                 AND owner_id = $owner AND scope = $scope;",
                vec![
                    ("entity", value(Self::entity_id(entity_record_id))),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.into_iter().map(fact_from_row).collect())
    }

    /// Project the currently-valid fact graph into memory for PPR and community
    /// detection. The projection is bounded by a cap so a runaway graph cannot take
    /// the process down; the cap is generous for local use.
    pub async fn load_graph(
        &self,
        owner: &OwnerScope,
        node_cap: usize,
    ) -> CognitionResult<GraphSnapshot> {
        let nodes: Vec<EntityRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_entity \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY salience DESC LIMIT $cap;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("cap", value(node_cap as u32)),
                ],
            )
            .await
            .map_err(storage)?;
        let node_ids: std::collections::HashSet<String> =
            nodes.iter().map(|row| row.record_id.clone()).collect();
        let edges: Vec<FactRow> = self
            .engine
            .query_with(
                "SELECT fact_id, kind, fact_text, confidence, t_valid, t_invalid, observed_at, \
                 invalidated_by, source_refs, weight, in.record_id AS from_entity, \
                 out.record_id AS to_entity \
                 FROM memory_fact WHERE t_invalid IS NONE \
                 AND owner_id = $owner AND scope = $scope;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(GraphSnapshot {
            nodes: nodes
                .into_iter()
                .map(|row| GraphNode {
                    id: row.record_id,
                    name_normalized: row.name_normalized,
                    salience: row.salience,
                })
                .collect(),
            edges: edges
                .into_iter()
                .filter(|row| {
                    node_ids.contains(&row.from_entity) && node_ids.contains(&row.to_entity)
                })
                .map(fact_from_row)
                .map(|record| GraphEdge {
                    from: record.from_entity,
                    to: record.to_entity,
                    kind: record.kind,
                    weight: record.confidence.max(0.05),
                    fact_id: record.fact_id,
                })
                .collect(),
        })
    }

    // ------------------------------------------------------------ reflections

    /// Append a node to the reflection tree.
    pub async fn insert_reflection(
        &self,
        owner: &OwnerScope,
        input: &ReflectionInput,
    ) -> CognitionResult<ReflectionRecord> {
        let record_id = uuid();
        let now = now_datetime();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 tree_id = $tree_id, parent_id = $parent, depth = $depth, question = $question, \
                 statement = $statement, evidence_ids = $evidence, importance = $importance, \
                 kind = $kind, created_at = $now, updated_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_REFLECTION_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("tree_id", value(input.tree_id.clone())),
                    ("parent", optional(input.parent_id.clone())),
                    ("depth", value(input.depth)),
                    ("question", optional(input.question.clone())),
                    ("statement", value(input.statement.clone())),
                    ("evidence", value(input.evidence_ids.clone())),
                    ("importance", value(input.importance.clamp(0.0, 1.0))),
                    ("kind", value(input.kind.as_str())),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(ReflectionRecord {
            record_id,
            tree_id: input.tree_id.clone(),
            parent_id: input.parent_id.clone(),
            depth: input.depth,
            question: input.question.clone(),
            statement: input.statement.clone(),
            evidence_ids: input.evidence_ids.clone(),
            importance: input.importance,
            kind: input.kind,
            created_at: now_datetime().to_string(),
        })
    }

    /// The reflection tree, shallowest first.
    pub async fn list_reflections(
        &self,
        owner: &OwnerScope,
        tree_id: &str,
        limit: u32,
    ) -> CognitionResult<Vec<ReflectionRecord>> {
        let rows: Vec<ReflectionRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_reflection \
                 WHERE owner_id = $owner AND scope = $scope AND tree_id = $tree \
                 ORDER BY depth ASC, importance DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("tree", value(tree_id.to_string())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows
            .into_iter()
            .map(|row| ReflectionRecord {
                record_id: row.record_id,
                tree_id: row.tree_id,
                parent_id: row.parent_id,
                depth: row.depth,
                question: row.question,
                statement: row.statement,
                evidence_ids: row.evidence_ids,
                importance: row.importance,
                kind: ReflectionKind::Reflection,
                created_at: row.created_at.to_string(),
            })
            .collect())
    }

    // ------------------------------------------------------------ communities

    /// Persist one community-detection run's output, replacing the previous
    /// generation for the owner and scope.
    pub async fn save_communities(
        &self,
        owner: &OwnerScope,
        communities: Vec<CommunityRecord>,
    ) -> CognitionResult<()> {
        let generation = communities.first().map(|c| c.generation).unwrap_or(0);
        self.engine
            .execute_with(
                "DELETE memory_community WHERE owner_id = $owner AND scope = $scope \
                 AND generation < $generation;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("generation", value(generation)),
                ],
            )
            .await
            .map_err(storage)?;
        for community in communities {
            self.engine
                .execute_with(
                    "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                     label = $label, summary = $summary, members = $members, \
                     cohesion = $cohesion, generation = $generation, computed_at = $computed;",
                    vec![
                        (
                            "id",
                            value(RecordId::new(
                                phoenix_storage_surrealdb::schema::MEMORY_COMMUNITY_TABLE,
                                community.record_id.clone(),
                            )),
                        ),
                        ("record_id", value(community.record_id)),
                        ("owner", value(owner.owner_id.clone())),
                        ("scope", value(owner.scope.clone())),
                        ("label", value(community.label)),
                        ("summary", optional(community.summary)),
                        ("members", value(community.members)),
                        ("cohesion", value(community.cohesion)),
                        ("generation", value(community.generation)),
                        (
                            "computed",
                            value(datetime_from_rfc3339(&community.computed_at)?),
                        ),
                    ],
                )
                .await
                .map_err(storage)?;
        }
        Ok(())
    }

    /// The latest communities.
    pub async fn list_communities(
        &self,
        owner: &OwnerScope,
        limit: u32,
    ) -> CognitionResult<Vec<CommunityRecord>> {
        let rows: Vec<CommunityRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_community WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY computed_at DESC, cohesion DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows
            .into_iter()
            .map(|row| CommunityRecord {
                record_id: row.record_id,
                label: row.label,
                summary: row.summary,
                members: row.members,
                cohesion: row.cohesion,
                generation: row.generation,
                computed_at: row.computed_at.to_string(),
            })
            .collect())
    }

    // --------------------------------------------------------------- profiles

    /// Read a profile, creating an empty one when absent.
    pub async fn upsert_profile(
        &self,
        owner: &OwnerScope,
        subject: &str,
        kind: ProfileKind,
    ) -> CognitionResult<ProfileRecord> {
        let rows: Vec<ProfileRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_profile \
                 WHERE owner_id = $owner AND scope = $scope AND kind = $kind AND subject = $subject \
                 LIMIT 1;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("kind", value(kind.as_str())),
                    ("subject", value(subject.to_string())),
                ],
            )
            .await
            .map_err(storage)?;
        if let Some(row) = rows.into_iter().next() {
            return Ok(profile_from_row(row));
        }
        let now = now_datetime();
        let record_id = uuid();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 subject = $subject, kind = $kind, summary = '', facts = [], version = 1, \
                 source_refs = [], created_at = $now, updated_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_PROFILE_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("subject", value(subject.to_string())),
                    ("kind", value(kind.as_str())),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(ProfileRecord {
            record_id,
            subject: subject.to_string(),
            kind,
            display_name: None,
            summary: String::new(),
            facts: Vec::new(),
            version: 1,
            source_refs: Vec::new(),
            updated_at: now.to_string(),
        })
    }

    /// Write a profile back, bumping its version.
    pub async fn save_profile(
        &self,
        owner: &OwnerScope,
        profile: &ProfileRecord,
    ) -> CognitionResult<()> {
        let facts_value = serde_json::to_value(&profile.facts)
            .map_err(|error| CognitionError::Record(error.to_string()))?;
        self.engine
            .execute_with(
                "UPDATE $id SET summary = $summary, facts = $facts, \
                 version = version + 1, source_refs = $sources, updated_at = $now \
                 WHERE owner_id = $owner AND scope = $scope;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            MEMORY_PROFILE_TABLE,
                            profile.record_id.clone(),
                        )),
                    ),
                    ("summary", value(profile.summary.clone())),
                    ("facts", value(facts_value)),
                    ("sources", value(profile.source_refs.clone())),
                    ("now", value(now_datetime())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    /// List profiles, most recently updated first.
    pub async fn list_profiles(
        &self,
        owner: &OwnerScope,
        limit: u32,
    ) -> CognitionResult<Vec<ProfileRecord>> {
        let rows: Vec<ProfileRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_profile WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY updated_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.into_iter().map(profile_from_row).collect())
    }

    // ----------------------------------------------------------------- affect

    /// Read one agent's affect state.
    pub async fn get_affect(
        &self,
        owner_id: &str,
        agent_id: &str,
    ) -> CognitionResult<Option<AffectState>> {
        let rows: Vec<AffectRow> = self
            .engine
            .query_with(
                "SELECT valence, arousal, label, mood_note, updated_at FROM memory_affect_state \
                 WHERE owner_id = $owner AND agent_id = $agent LIMIT 1;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("agent", value(agent_id.to_string())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.into_iter().next().map(|row| AffectState {
            valence: row.valence,
            arousal: row.arousal,
            label: parse_affect_label(&row.label),
            mood_note: row.mood_note,
            updated_at: row.updated_at.to_string(),
        }))
    }

    /// Write one agent's affect state.
    pub async fn save_affect(
        &self,
        owner_id: &str,
        agent_id: &str,
        state: &AffectState,
    ) -> CognitionResult<()> {
        let now = now_datetime();
        self.engine
            .execute_with(
                "UPSERT $id SET valence = $valence, arousal = $arousal, label = $label, \
                 mood_note = $note, updated_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            MEMORY_AFFECT_TABLE,
                            affect_record_id(owner_id, agent_id),
                        )),
                    ),
                    ("valence", value(state.valence.clamp(-1.0, 1.0))),
                    ("arousal", value(state.arousal.clamp(0.0, 1.0))),
                    ("label", value(state.label.as_str())),
                    ("note", optional(state.mood_note.clone())),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    // ----------------------------------------------------------------- bandit

    /// The per-strategy statistics, seeding missing arms at zero.
    pub async fn bandit_stats(&self, owner: &OwnerScope) -> CognitionResult<Vec<StrategyStats>> {
        let rows: Vec<BanditRow> = self
            .engine
            .query_with(
                "SELECT strategy, pulls, reward_sum, reward_sq, last_used_at FROM memory_bandit \
                 WHERE owner_id = $owner AND scope = $scope;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let mut out = Vec::new();
        for strategy in Strategy::ALL {
            if let Some(row) = rows.iter().find(|row| row.strategy == strategy.as_str()) {
                out.push(StrategyStats {
                    strategy: *strategy,
                    pulls: row.pulls,
                    reward_sum: row.reward_sum,
                    reward_sq: row.reward_sq,
                });
            } else {
                out.push(StrategyStats {
                    strategy: *strategy,
                    pulls: 0,
                    reward_sum: 0.0,
                    reward_sq: 0.0,
                });
            }
        }
        Ok(out)
    }

    /// Persist one arm's statistics.
    pub async fn save_bandit_stats(
        &self,
        owner: &OwnerScope,
        stats: &StrategyStats,
    ) -> CognitionResult<()> {
        let now = now_datetime();
        self.engine
            .execute_with(
                "UPSERT $id SET strategy = $strategy, pulls = $pulls, \
                 reward_sum = $reward_sum, reward_sq = $reward_sq, last_used_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            MEMORY_BANDIT_TABLE,
                            format!(
                                "{}:{}:{}",
                                owner.owner_id,
                                owner.scope,
                                stats.strategy.as_str()
                            ),
                        )),
                    ),
                    ("strategy", value(stats.strategy.as_str())),
                    ("pulls", value(stats.pulls)),
                    ("reward_sum", value(stats.reward_sum)),
                    ("reward_sq", value(stats.reward_sq)),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    /// Record usefulness feedback for a recall trace.
    pub async fn record_feedback(
        &self,
        owner: &OwnerScope,
        trace_id: &str,
        strategy: &str,
        useful: bool,
        note: Option<String>,
    ) -> CognitionResult<()> {
        let record_id = uuid();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 trace_id = $trace, strategy = $strategy, useful = $useful, note = $note, \
                 created_at = $now;",
                vec![
                    ("id", value(RecordId::new(MEMORY_FEEDBACK_TABLE, record_id))),
                    ("record_id", value(uuid())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("trace", value(trace_id.to_string())),
                    ("strategy", value(strategy.to_string())),
                    ("useful", value(useful)),
                    ("note", optional(note)),
                    ("now", value(now_datetime())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    // -------------------------------------------------------------- blackboard

    /// Write to a swarm's blackboard. A keyed write supersedes the active entry
    /// with the same key; an unkeyed write just appends.
    pub async fn board_write(
        &self,
        owner: &OwnerScope,
        swarm_id: &str,
        topic: &str,
        key: &str,
        content: &str,
        content_kind: BlackboardKind,
        written_by: &str,
        visibility: &str,
        expires_at: Option<String>,
    ) -> CognitionResult<BlackboardRecord> {
        let now = now_datetime();
        let record_id = uuid();
        let mut supersedes = None;
        let mut revision = 1;
        if !key.is_empty() {
            let actives: Vec<BlackboardRow> = self
                .engine
                .query_with(
                    "SELECT * FROM memory_blackboard \
                     WHERE swarm_id = $swarm AND topic = $topic AND key = $key \
                     AND state = 'active' AND owner_id = $owner AND scope = $scope \
                     ORDER BY revision DESC LIMIT 1;",
                    vec![
                        ("swarm", value(swarm_id.to_string())),
                        ("topic", value(topic.to_string())),
                        ("key", value(key.to_string())),
                        ("owner", value(owner.owner_id.clone())),
                        ("scope", value(owner.scope.clone())),
                    ],
                )
                .await
                .map_err(storage)?;
            if let Some(active) = actives.into_iter().next() {
                revision = active.revision + 1;
                supersedes = Some(active.record_id.clone());
                self.engine
                    .execute_with(
                        "UPDATE $id SET state = 'superseded', superseded_by = $next, \
                         updated_at = $now;",
                        vec![
                            (
                                "id",
                                value(RecordId::new(
                                    MEMORY_BLACKBOARD_TABLE,
                                    active.record_id.clone(),
                                )),
                            ),
                            ("next", value(record_id.clone())),
                            ("now", value(now.clone())),
                        ],
                    )
                    .await
                    .map_err(storage)?;
            }
        }
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 swarm_id = $swarm, topic = $topic, key = $key, content = $content, \
                 content_kind = $kind, written_by = $by, revision = $revision, \
                 supersedes = $supersedes, state = 'active', visibility = $visibility, \
                 expires_at = $expires, created_at = $now, updated_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_BLACKBOARD_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("swarm", value(swarm_id.to_string())),
                    ("topic", value(topic.to_string())),
                    ("key", value(key.to_string())),
                    ("content", value(content.to_string())),
                    ("kind", value(content_kind.as_str())),
                    ("by", value(written_by.to_string())),
                    ("revision", value(revision)),
                    ("supersedes", optional(supersedes.clone())),
                    ("visibility", value(visibility.to_string())),
                    (
                        "expires",
                        optional(expires_at.map(|s| datetime_from_rfc3339(&s)).transpose()?),
                    ),
                    ("now", value(now.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(BlackboardRecord {
            record_id,
            swarm_id: swarm_id.to_string(),
            topic: topic.to_string(),
            key: key.to_string(),
            content: content.to_string(),
            content_kind,
            written_by: written_by.to_string(),
            revision,
            supersedes,
            superseded_by: None,
            state: "active".into(),
            created_at: now.to_string(),
            updated_at: now.to_string(),
        })
    }

    /// Read a board's active entries.
    pub async fn board_list(
        &self,
        owner: &OwnerScope,
        swarm_id: &str,
        topic: Option<&str>,
        include_superseded: bool,
        limit: u32,
    ) -> CognitionResult<Vec<BlackboardRecord>> {
        let (sql, params): (String, Vec<_>) = match topic {
            Some(topic) => (
                "SELECT * FROM memory_blackboard \
                 WHERE swarm_id = $swarm AND topic = $topic \
                 AND ($all_states OR state = 'active') AND owner_id = $owner AND scope = $scope \
                 ORDER BY updated_at DESC LIMIT $limit;"
                    .into(),
                vec![
                    ("swarm", value(swarm_id.to_string())),
                    ("topic", value(topic.to_string())),
                    ("all_states", value(include_superseded)),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("limit", value(limit)),
                ],
            ),
            None => (
                "SELECT * FROM memory_blackboard \
                 WHERE swarm_id = $swarm AND ($all_states OR state = 'active') \
                 AND owner_id = $owner AND scope = $scope \
                 ORDER BY updated_at DESC LIMIT $limit;"
                    .into(),
                vec![
                    ("swarm", value(swarm_id.to_string())),
                    ("all_states", value(include_superseded)),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("limit", value(limit)),
                ],
            ),
        };
        let rows: Vec<BlackboardRow> = self
            .engine
            .query_with(&sql, params)
            .await
            .map_err(storage)?;
        Ok(rows
            .into_iter()
            .map(|row| BlackboardRecord {
                record_id: row.record_id,
                swarm_id: row.swarm_id,
                topic: row.topic,
                key: row.key,
                content: row.content,
                content_kind: BlackboardKind::Note,
                written_by: row.written_by,
                revision: row.revision,
                supersedes: row.supersedes,
                superseded_by: row.superseded_by,
                state: row.state,
                created_at: row.created_at.to_string(),
                updated_at: row.updated_at.to_string(),
            })
            .collect())
    }

    /// Full-text search over one board.
    pub async fn board_search(
        &self,
        owner: &OwnerScope,
        swarm_id: &str,
        query: &str,
        limit: u32,
    ) -> CognitionResult<Vec<BlackboardRecord>> {
        let rows: Vec<BlackboardRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_blackboard \
                 WHERE swarm_id = $swarm AND state = 'active' AND content @@ $query \
                 AND owner_id = $owner AND scope = $scope LIMIT $limit;",
                vec![
                    ("swarm", value(swarm_id.to_string())),
                    ("query", value(query.to_string())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows
            .into_iter()
            .map(|row| BlackboardRecord {
                record_id: row.record_id,
                swarm_id: row.swarm_id,
                topic: row.topic,
                key: row.key,
                content: row.content,
                content_kind: BlackboardKind::Note,
                written_by: row.written_by,
                revision: row.revision,
                supersedes: row.supersedes,
                superseded_by: row.superseded_by,
                state: row.state,
                created_at: row.created_at.to_string(),
                updated_at: row.updated_at.to_string(),
            })
            .collect())
    }

    // -------------------------------------------------------------- unknowns

    /// Record (or find) a known unknown by its question text.
    pub async fn upsert_unknown(
        &self,
        owner: &OwnerScope,
        question: &str,
        why: Option<String>,
        salience: f64,
    ) -> CognitionResult<UnknownRecord> {
        let rows: Vec<UnknownRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_unknown WHERE question = $question \
                 AND owner_id = $owner AND scope = $scope AND state IN ['open', 'probing'] LIMIT 1;",
                vec![
                    ("question", value(question.trim().to_string())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        if let Some(row) = rows.into_iter().next() {
            return Ok(unknown_from_row(row));
        }
        let now = now_datetime();
        let record_id = uuid();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 question = $question, why = $why, salience = $salience, state = 'open', \
                 attempts = 0, created_at = $now, updated_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_UNKNOWN_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("question", value(question.trim().to_string())),
                    ("why", optional(why.clone())),
                    ("salience", value(salience.clamp(0.0, 1.0))),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(UnknownRecord {
            record_id,
            question: question.trim().to_string(),
            why,
            salience: salience.clamp(0.0, 1.0),
            state: UnknownState::Open,
            attempts: 0,
            answer: None,
        })
    }

    /// Write an unknown back (state transitions, answers).
    pub async fn save_unknown(
        &self,
        owner: &OwnerScope,
        unknown: &UnknownRecord,
    ) -> CognitionResult<()> {
        let now = now_datetime();
        self.engine
            .execute_with(
                "UPDATE $id SET state = $state, attempts = $attempts, answer = $answer, \
                 salience = $salience, updated_at = $now WHERE owner_id = $owner;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            MEMORY_UNKNOWN_TABLE,
                            unknown.record_id.clone(),
                        )),
                    ),
                    ("state", value(unknown.state.as_str())),
                    ("attempts", value(unknown.attempts)),
                    ("answer", optional(unknown.answer.clone())),
                    ("salience", value(unknown.salience)),
                    ("now", value(now)),
                    ("owner", value(owner.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    /// List unknowns in a state, most salient first.
    pub async fn list_unknowns(
        &self,
        owner: &OwnerScope,
        state: Option<UnknownState>,
        limit: u32,
    ) -> CognitionResult<Vec<UnknownRecord>> {
        let (sql, params): (&str, Vec<_>) = match state {
            Some(state) => (
                "SELECT * FROM memory_unknown WHERE owner_id = $owner AND scope = $scope \
                 AND state = $state ORDER BY salience DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("state", value(state.as_str())),
                    ("limit", value(limit)),
                ],
            ),
            None => (
                "SELECT * FROM memory_unknown WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY salience DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("limit", value(limit)),
                ],
            ),
        };
        let rows: Vec<UnknownRow> = self.engine.query_with(sql, params).await.map_err(storage)?;
        Ok(rows.into_iter().map(unknown_from_row).collect())
    }

    // -------------------------------------------------------------- cue hits

    /// Log a fired prospective cue.
    pub async fn log_cue_hit(&self, owner: &OwnerScope, hit: &CueHit) -> CognitionResult<()> {
        let record_id = uuid();
        let record_id_value = record_id.clone();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 prospective_id = $prospective, cue = $cue, cue_kind = $kind, \
                 matched_at = $now, fired = true, context_snippet = $snippet;",
                vec![
                    ("id", value(RecordId::new(MEMORY_CUE_HIT_TABLE, record_id))),
                    ("record_id", value(record_id_value)),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("prospective", value(hit.prospective_id.clone())),
                    ("cue", value(hit.cue.clone())),
                    ("kind", value(hit.cue_kind.as_str())),
                    ("now", value(now_datetime())),
                    ("snippet", optional(hit.context_snippet.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    /// Whether a prospective already fired within the window, so cues do not
    /// refire every step.
    pub async fn has_recent_cue_hit(
        &self,
        owner: &OwnerScope,
        prospective_id: &str,
        within_seconds: i64,
    ) -> CognitionResult<bool> {
        // The cutoff is computed in Rust and passed as a datetime; SurrealQL
        // duration literals cannot cross the wire as bound strings.
        let cutoff =
            (chrono::Utc::now() - chrono::Duration::seconds(within_seconds.max(0))).to_rfc3339();
        let cutoff = datetime_from_rfc3339(&cutoff)?;
        let rows: Vec<CountRow> = self
            .engine
            .query_with(
                "SELECT count() AS count FROM memory_cue_hit \
                 WHERE owner_id = $owner AND scope = $scope AND prospective_id = $prospective \
                 AND matched_at > $cutoff;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("prospective", value(prospective_id.to_string())),
                    ("cutoff", value(cutoff)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.first().map(|row| row.count > 0).unwrap_or(false))
    }

    // ---------------------------------------------------------------- sensory

    /// Persist a snapshot of the in-process sensory ring buffer.
    pub async fn save_sensory_snapshot(
        &self,
        owner_id: &str,
        agent_id: &str,
        entries: &[SensoryEntry],
        dropped: i64,
    ) -> CognitionResult<()> {
        let record_id = uuid();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = 'agent', \
                 agent_id = $agent, entries = $entries, dropped = $dropped, captured_at = $now;",
                vec![
                    ("id", value(RecordId::new(MEMORY_SENSORY_TABLE, record_id))),
                    ("record_id", value(uuid())),
                    ("owner", value(owner_id.to_string())),
                    ("agent", value(agent_id.to_string())),
                    ("entries", value(entries.to_vec())),
                    ("dropped", value(dropped)),
                    ("now", value(now_datetime())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    // ---------------------------------------------------------------- working

    /// Save one page of the paged working set.
    pub async fn save_working_page(
        &self,
        owner_id: &str,
        agent_id: &str,
        task_id: &str,
        page_no: i64,
        entries: &[WorkingEntry],
        token_estimate: i64,
        pinned: bool,
    ) -> CognitionResult<()> {
        let now = now_datetime();
        self.engine
            .execute_with(
                "UPSERT $id SET entries = $entries, pinned = $pinned, \
                 token_estimate = $tokens, updated_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            MEMORY_WORKING_PAGE_TABLE,
                            format!("{owner_id}:{agent_id}:{task_id}:{page_no}"),
                        )),
                    ),
                    ("entries", value(entries.to_vec())),
                    ("pinned", value(pinned)),
                    ("tokens", value(token_estimate)),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    // --------------------------------------------------------------- handoffs

    /// Create a memory handoff to another agent.
    pub async fn create_handoff(
        &self,
        owner: &OwnerScope,
        from_agent: &str,
        to_agent: &str,
        summary: &str,
        payload: serde_json::Value,
        expires_at: Option<String>,
    ) -> CognitionResult<HandoffRecord> {
        let record_id = uuid();
        let now = now_datetime();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 from_agent = $from, to_agent = $to, summary = $summary, payload = $payload, \
                 state = 'open', created_at = $now, expires_at = $expires;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_HANDOFF_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("from", value(from_agent.to_string())),
                    ("to", value(to_agent.to_string())),
                    ("summary", value(summary.to_string())),
                    ("payload", value(payload.to_string())),
                    ("now", value(now.clone())),
                    (
                        "expires",
                        optional(expires_at.map(|s| datetime_from_rfc3339(&s)).transpose()?),
                    ),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(HandoffRecord {
            record_id,
            from_agent: from_agent.to_string(),
            to_agent: to_agent.to_string(),
            summary: summary.to_string(),
            payload,
            state: "open".into(),
            created_at: now.to_string(),
        })
    }

    /// Consume (mark read) one open handoff addressed to the agent.
    pub async fn consume_handoff(
        &self,
        owner: &OwnerScope,
        handoff_id: &str,
    ) -> CognitionResult<Option<HandoffRecord>> {
        let rows: Vec<HandoffRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_handoff \
                 WHERE record_id = $record AND owner_id = $owner AND scope = $scope \
                 AND state = 'open' LIMIT 1;",
                vec![
                    ("record", value(handoff_id.to_string())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        self.engine
            .execute_with(
                "UPDATE $id SET state = 'consumed', consumed_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_HANDOFF_TABLE, row.record_id.clone())),
                    ),
                    ("now", value(now_datetime())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(Some(HandoffRecord {
            record_id: row.record_id,
            from_agent: row.from_agent,
            to_agent: row.to_agent,
            summary: row.summary,
            payload: serde_json::from_str(&row.payload).unwrap_or(serde_json::Value::Null),
            state: "consumed".into(),
            created_at: row.created_at.to_string(),
        }))
    }

    /// The open handoffs addressed to one agent.
    pub async fn open_handoffs(
        &self,
        owner: &OwnerScope,
        to_agent: &str,
        limit: u32,
    ) -> CognitionResult<Vec<HandoffRecord>> {
        let rows: Vec<HandoffRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_handoff WHERE to_agent = $to AND state = 'open' \
                 AND owner_id = $owner AND scope = $scope ORDER BY created_at ASC LIMIT $limit;",
                vec![
                    ("to", value(to_agent.to_string())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows
            .into_iter()
            .map(|row| HandoffRecord {
                record_id: row.record_id,
                from_agent: row.from_agent,
                to_agent: row.to_agent,
                summary: row.summary,
                payload: serde_json::from_str(&row.payload).unwrap_or(serde_json::Value::Null),
                state: row.state,
                created_at: row.created_at.to_string(),
            })
            .collect())
    }

    // ------------------------------------------------- tool-facing records

    /// Write a durable note (the `memory_write` verb).
    ///
    /// The kind maps onto the memory taxonomy: `fact` lands as semantic,
    /// `insight` as reflective, everything else as a plain note.
    pub async fn write_note(
        &self,
        owner: &OwnerScope,
        content: &str,
        kind: &str,
    ) -> CognitionResult<()> {
        let memory_type = match kind {
            "fact" => "semantic",
            "insight" => "reflective",
            _ => "note",
        };
        let record_id = uuid();
        let now = now_datetime();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 memory_type = $memory_type, kind = 'semantic', content = $content, \
                 confidence = 0.5, salience = 0.5, importance = 0.3, state = 'active', \
                 created_at = $now, updated_at = $now;",
                vec![
                    ("id", value(RecordId::new(MEMORY_TABLE, record_id))),
                    ("record_id", value(uuid())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("memory_type", value(memory_type)),
                    ("content", value(content.to_string())),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    /// Mark a durable record dormant (the `memory_forget` verb).
    ///
    /// Forgetting is a write, not a delete: the record stays queryable in the
    /// audit surface and can be revived by hand.
    pub async fn dormant_record(&self, owner: &OwnerScope, record_id: &str) -> CognitionResult<()> {
        self.engine
            .execute_with(
                "UPDATE memory_item SET state = 'dormant', updated_at = $now \
                 WHERE record_id = $record AND owner_id = $owner AND scope = $scope;",
                vec![
                    ("now", value(now_datetime())),
                    ("record", value(record_id.to_string())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    // ----------------------------------------------------------------- counts

    /// One scalar count from any table, owner-scoped.
    pub async fn count(
        &self,
        owner: &OwnerScope,
        table: &str,
        extra_predicate: Option<&str>,
    ) -> CognitionResult<i64> {
        // The table name comes from Phoenix's own schema constants, never from
        // user input; only the optional predicate is composed, and it is a
        // compile-time string in this crate.
        let sql = match extra_predicate {
            Some(predicate) => format!(
                "SELECT count() AS count FROM {table} WHERE owner_id = $owner \
                 AND scope = $scope AND {predicate};"
            ),
            None => format!(
                "SELECT count() AS count FROM {table} WHERE owner_id = $owner AND scope = $scope;"
            ),
        };
        let rows: Vec<CountRow> = self
            .engine
            .query_with(
                &sql,
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.first().map(|row| row.count).unwrap_or(0))
    }
}

fn storage(error: phoenix_storage_surrealdb::error::SurrealError) -> CognitionError {
    CognitionError::Storage(error.to_string())
}

fn fact_row_id(fact_id: &str) -> RecordId {
    RecordId::new(MEMORY_FACT_TABLE, fact_id)
}

fn affect_record_id(owner_id: &str, agent_id: &str) -> String {
    // SurrealDB record ids can carry any string; the colon form keeps the pair
    // readable. `⟨…⟩` escaping is handled by the SDK when the id is bound.
    format!("{owner_id}:{agent_id}")
}

fn parse_affect_label(value: &str) -> AffectLabel {
    match value {
        "positive" => AffectLabel::Positive,
        "negative" => AffectLabel::Negative,
        "curious" => AffectLabel::Curious,
        "frustrated" => AffectLabel::Frustrated,
        "confident" => AffectLabel::Confident,
        "cautious" => AffectLabel::Cautious,
        _ => AffectLabel::Neutral,
    }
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

fn fact_from_row(row: FactRow) -> FactRecord {
    FactRecord {
        fact_id: row.fact_id,
        from_entity: row.from_entity,
        to_entity: row.to_entity,
        kind: FactKind::parse(&row.kind).unwrap_or(FactKind::Related),
        fact_text: row.fact_text,
        confidence: row.confidence,
        t_valid: row.t_valid.to_string(),
        t_invalid: row.t_invalid.map(|value| value.to_string()),
        observed_at: row.observed_at.to_string(),
        invalidated_by: row.invalidated_by,
        source_refs: row.source_refs,
    }
}

fn profile_from_row(row: ProfileRow) -> ProfileRecord {
    let facts = match row.facts {
        serde_json::Value::Array(_) => serde_json::from_value(row.facts).unwrap_or_default(),
        serde_json::Value::String(ref s) => serde_json::from_str(s).unwrap_or_default(),
        _ => Vec::new(),
    };
    ProfileRecord {
        record_id: row.record_id,
        subject: row.subject,
        kind: ProfileKind::parse(&row.kind).unwrap_or(ProfileKind::User),
        display_name: row.display_name,
        summary: row.summary,
        facts,
        version: row.version,
        source_refs: row.source_refs,
        updated_at: row.updated_at.to_string(),
    }
}

fn unknown_from_row(row: UnknownRow) -> UnknownRecord {
    UnknownRecord {
        record_id: row.record_id,
        question: row.question,
        why: row.why,
        salience: row.salience,
        state: match row.state.as_str() {
            "probing" => UnknownState::Probing,
            "resolved" => UnknownState::Resolved,
            "abandoned" => UnknownState::Abandoned,
            _ => UnknownState::Open,
        },
        attempts: row.attempts,
        answer: row.answer,
    }
}

// ---------------------------------------------------------------------------
// Phase 2: the skill library, the hierarchy, agent models, calibration,
// live subscriptions and versioned history.
// ---------------------------------------------------------------------------

/// A time-travel read: the rows as they were at a moment, with a flag saying
/// whether the engine honored the version clause or the read degraded to an
/// as-of filter over creation times.
#[derive(Debug, Clone)]
pub struct HistoryRead<T> {
    /// The rows the engine returned.
    pub rows: Vec<T>,
    /// True when the engine answered from the versionstamps; false when the
    /// read degraded to a `created_at <= at` filter (deletions invisible).
    pub exact: bool,
}

fn skill_from_row(row: SkillRow) -> SkillRecord {
    SkillRecord {
        record_id: row.record_id,
        name: row.name,
        name_normalized: row.name_normalized,
        description: row.description,
        steps: serde_json::from_str(&row.steps).unwrap_or(serde_json::Value::Array(Vec::new())),
        triggers: row.triggers,
        status: SkillStatus::parse(&row.status).unwrap_or(SkillStatus::Candidate),
        success_count: row.success_count,
        failure_count: row.failure_count,
        version: row.version,
        source_refs: row.source_refs,
        updated_at: row.updated_at.to_string(),
    }
}

fn hierarchy_from_row(row: HierarchyRow) -> HierarchyNode {
    HierarchyNode {
        record_id: row.record_id,
        level: row.level,
        parent_id: row.parent_id,
        content: row.content,
        covers_from: row.covers_from.map(|value| value.to_string()),
        covers_to: row.covers_to.map(|value| value.to_string()),
        source_ids: row.source_ids,
        token_count: row.token_count,
        created_at: row.created_at.to_string(),
    }
}

fn agent_model_from_row(row: AgentModelRow) -> AgentModel {
    AgentModel {
        subject_agent: row.subject_agent,
        observer_agent: row.observer_agent,
        trust: row.trust,
        skill_tags: row.skill_tags,
        reliability_events: serde_json::from_str(&row.reliability_events)
            .unwrap_or(serde_json::Value::Array(Vec::new())),
        collaboration_count: row.collaboration_count,
        updated_at: row.updated_at.to_string(),
        notes: row.notes,
    }
}

fn blackboard_from_row(row: BlackboardRow) -> BlackboardRecord {
    BlackboardRecord {
        record_id: row.record_id,
        swarm_id: row.swarm_id,
        topic: row.topic,
        key: row.key,
        content: row.content,
        content_kind: crate::cognition_engine::types::BlackboardKind::Note,
        written_by: row.written_by,
        revision: row.revision,
        supersedes: row.supersedes,
        superseded_by: row.superseded_by,
        state: row.state,
        created_at: row.created_at.to_string(),
        updated_at: row.updated_at.to_string(),
    }
}

impl CognitionRepo {
    // ------------------------------------------------------------ skills

    /// Create (or update) a skill by name. Updating an existing skill bumps
    /// its version and keeps its outcome ledger — editing a skill's steps is
    /// not the same as relearning it.
    pub async fn upsert_skill(
        &self,
        owner: &OwnerScope,
        name: &str,
        description: &str,
        steps: serde_json::Value,
        triggers: Vec<String>,
        source_refs: Vec<String>,
    ) -> CognitionResult<SkillRecord> {
        let normalized = normalize_name(name);
        if normalized.is_empty() {
            return Err(CognitionError::Record("skill name is empty".into()));
        }
        let steps_json = serde_json::to_string(&steps)
            .map_err(|error| CognitionError::Record(error.to_string()))?;
        let existing: Vec<SkillRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_skill \
                 WHERE owner_id = $owner AND scope = $scope AND name_normalized = $name LIMIT 1;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("name", value(normalized.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let now = now_datetime();
        if let Some(row) = existing.into_iter().next() {
            self.engine
                .execute_with(
                    "UPDATE $id SET description = $description, steps = $steps, \
                     triggers = $triggers, version = version + 1, updated_at = $now \
                     WHERE owner_id = $owner;",
                    vec![
                        (
                            "id",
                            value(RecordId::new(MEMORY_SKILL_TABLE, row.record_id.clone())),
                        ),
                        ("description", value(description.to_string())),
                        ("steps", value(steps_json)),
                        ("triggers", value(triggers.clone())),
                        ("now", value(now.clone())),
                        ("owner", value(owner.owner_id.clone())),
                    ],
                )
                .await
                .map_err(storage)?;
            return Ok(SkillRecord {
                record_id: row.record_id,
                name: row.name,
                name_normalized: row.name_normalized,
                description: description.to_string(),
                steps,
                triggers,
                status: SkillStatus::parse(&row.status).unwrap_or(SkillStatus::Candidate),
                success_count: row.success_count,
                failure_count: row.failure_count,
                version: row.version + 1,
                source_refs: row.source_refs,
                updated_at: now.to_string(),
            });
        }
        let record_id = uuid();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 name = $name, name_normalized = $name_normalized, description = $description, \
                 steps = $steps, triggers = $triggers, status = 'candidate', \
                 success_count = 0, failure_count = 0, version = 1, source_refs = $sources, \
                 created_at = $now, updated_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_SKILL_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("name", value(name.trim().to_string())),
                    ("name_normalized", value(normalized)),
                    ("description", value(description.to_string())),
                    ("steps", value(steps_json)),
                    ("triggers", value(triggers.clone())),
                    ("sources", value(source_refs.clone())),
                    ("now", value(now.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(SkillRecord {
            record_id,
            name: name.trim().to_string(),
            name_normalized: normalize_name(name),
            description: description.to_string(),
            steps,
            triggers,
            status: SkillStatus::Candidate,
            success_count: 0,
            failure_count: 0,
            version: 1,
            source_refs,
            updated_at: now.to_string(),
        })
    }

    /// Search the library by BM25 over names and descriptions, restricted to a
    /// status when given.
    pub async fn search_skills(
        &self,
        owner: &OwnerScope,
        query: &str,
        status: Option<SkillStatus>,
        limit: u32,
    ) -> CognitionResult<Vec<SkillRecord>> {
        let sql = match status {
            Some(status) => format!(
                "SELECT * FROM memory_skill \
                 WHERE owner_id = $owner AND scope = $scope AND status = '{}' \
                 AND (name_normalized @@ $query OR description @@ $query) LIMIT $limit;",
                status.as_str()
            ),
            None => "SELECT * FROM memory_skill \
                     WHERE owner_id = $owner AND scope = $scope \
                     AND (name_normalized @@ $query OR description @@ $query) LIMIT $limit;"
                .to_string(),
        };
        let rows: Vec<SkillRow> = self
            .engine
            .query_with(
                &sql,
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("query", value(query.to_string())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.into_iter().map(skill_from_row).collect())
    }

    /// List skills by status, most recently updated first.
    pub async fn list_skills(
        &self,
        owner: &OwnerScope,
        status: Option<SkillStatus>,
        limit: u32,
    ) -> CognitionResult<Vec<SkillRecord>> {
        let (sql, params): (&str, Vec<_>) = match status {
            Some(status) => (
                "SELECT * FROM memory_skill WHERE owner_id = $owner AND scope = $scope \
                 AND status = $status ORDER BY updated_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("status", value(status.as_str())),
                    ("limit", value(limit)),
                ],
            ),
            None => (
                "SELECT * FROM memory_skill WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY updated_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("limit", value(limit)),
                ],
            ),
        };
        let rows: Vec<SkillRow> = self.engine.query_with(sql, params).await.map_err(storage)?;
        Ok(rows.into_iter().map(skill_from_row).collect())
    }

    /// Record one outcome for a skill: a success extends the success streak and
    /// resets the failure streak, and vice versa. The caller decides what the
    /// new streaks mean for the status.
    pub async fn record_skill_outcome(
        &self,
        owner: &OwnerScope,
        skill_id: &str,
        ok: bool,
    ) -> CognitionResult<SkillRecord> {
        let rows: Vec<SkillRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_skill WHERE record_id = $record \
                 AND owner_id = $owner AND scope = $scope LIMIT 1;",
                vec![
                    ("record", value(skill_id.to_string())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let Some(row) = rows.into_iter().next() else {
            return Err(CognitionError::Record(format!("unknown skill {skill_id}")));
        };
        let (success_count, failure_count) = if ok {
            (row.success_count + 1, 0)
        } else {
            (0, row.failure_count + 1)
        };
        self.engine
            .execute_with(
                "UPDATE $id SET success_count = $success, failure_count = $failure, \
                 updated_at = $now WHERE owner_id = $owner;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_SKILL_TABLE, row.record_id.clone())),
                    ),
                    ("success", value(success_count)),
                    ("failure", value(failure_count)),
                    ("now", value(now_datetime())),
                    ("owner", value(owner.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let mut record = skill_from_row(row);
        record.success_count = success_count;
        record.failure_count = failure_count;
        Ok(record)
    }

    /// Move a skill through its lifecycle.
    pub async fn set_skill_status(
        &self,
        owner: &OwnerScope,
        skill_id: &str,
        status: SkillStatus,
    ) -> CognitionResult<()> {
        self.engine
            .execute_with(
                "UPDATE $id SET status = $status, updated_at = $now WHERE owner_id = $owner;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_SKILL_TABLE, skill_id.to_string())),
                    ),
                    ("status", value(status.as_str())),
                    ("now", value(now_datetime())),
                    ("owner", value(owner.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    // ---------------------------------------------------------- hierarchy

    /// Append a node to the summary tree.
    pub async fn insert_hierarchy_node(
        &self,
        owner: &OwnerScope,
        level: i64,
        parent_id: Option<String>,
        content: &str,
        covers_from: Option<String>,
        covers_to: Option<String>,
        source_ids: Vec<String>,
        token_count: i64,
    ) -> CognitionResult<HierarchyNode> {
        let record_id = uuid();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 level = $level, parent_id = $parent, content = $content, \
                 covers_from = $from, covers_to = $to, source_ids = $sources, \
                 token_count = $tokens, created_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_HIERARCHY_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("level", value(level.clamp(0, 3))),
                    ("parent", optional(parent_id.clone())),
                    ("content", value(content.to_string())),
                    (
                        "from",
                        optional(
                            covers_from
                                .clone()
                                .map(|s| datetime_from_rfc3339(&s))
                                .transpose()?,
                        ),
                    ),
                    (
                        "to",
                        optional(
                            covers_to
                                .clone()
                                .map(|s| datetime_from_rfc3339(&s))
                                .transpose()?,
                        ),
                    ),
                    ("sources", value(source_ids.clone())),
                    ("tokens", value(token_count)),
                    ("now", value(now_datetime())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(HierarchyNode {
            record_id,
            level: level.clamp(0, 3),
            parent_id,
            content: content.to_string(),
            covers_from,
            covers_to,
            source_ids,
            token_count,
            created_at: now_datetime().to_string(),
        })
    }

    /// List nodes at one level, newest first.
    pub async fn list_hierarchy(
        &self,
        owner: &OwnerScope,
        level: i64,
        limit: u32,
    ) -> CognitionResult<Vec<HierarchyNode>> {
        let rows: Vec<HierarchyRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_hierarchy WHERE owner_id = $owner AND scope = $scope \
                 AND level = $level ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("level", value(level.clamp(0, 3))),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.into_iter().map(hierarchy_from_row).collect())
    }

    // ------------------------------------------------------- agent models

    /// Read (or create) one agent's model of another.
    pub async fn upsert_agent_model(
        &self,
        owner: &OwnerScope,
        subject_agent: &str,
        observer_agent: &str,
    ) -> CognitionResult<AgentModel> {
        let rows: Vec<AgentModelRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_agent_model \
                 WHERE owner_id = $owner AND scope = $scope \
                 AND subject_agent = $subject AND observer_agent = $observer LIMIT 1;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("subject", value(subject_agent.to_string())),
                    ("observer", value(observer_agent.to_string())),
                ],
            )
            .await
            .map_err(storage)?;
        if let Some(row) = rows.into_iter().next() {
            return Ok(agent_model_from_row(row));
        }
        let now = now_datetime();
        let record_id = uuid();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 subject_agent = $subject, observer_agent = $observer, trust = 0.5, \
                 skill_tags = [], reliability_events = '[]', collaboration_count = 0, \
                 created_at = $now, updated_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_AGENT_MODEL_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("subject", value(subject_agent.to_string())),
                    ("observer", value(observer_agent.to_string())),
                    ("now", value(now)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(AgentModel {
            subject_agent: subject_agent.to_string(),
            observer_agent: observer_agent.to_string(),
            trust: 0.5,
            skill_tags: Vec::new(),
            reliability_events: serde_json::Value::Array(Vec::new()),
            collaboration_count: 0,
            updated_at: now.to_string(),
            notes: None,
        })
    }

    /// Write a model back (trust, tags, ledger).
    ///
    /// The update goes by natural key, not by record id: the model's row was
    /// created under a uuid, and the unique (owner, scope, subject, observer)
    /// index must see exactly one row per pair.
    pub async fn save_agent_model(
        &self,
        owner: &OwnerScope,
        model: &AgentModel,
    ) -> CognitionResult<()> {
        let events = serde_json::to_string(&model.reliability_events)
            .map_err(|error| CognitionError::Record(error.to_string()))?;
        let now = now_datetime();
        self.engine
            .execute_with(
                "UPDATE memory_agent_model SET trust = $trust, skill_tags = $tags, \
                 reliability_events = $events, collaboration_count = $count, \
                 last_interaction_at = $now, notes = $notes, updated_at = $now \
                 WHERE owner_id = $owner AND scope = $scope \
                 AND subject_agent = $subject AND observer_agent = $observer;",
                vec![
                    ("trust", value(model.trust.clamp(0.0, 1.0))),
                    ("tags", value(model.skill_tags.clone())),
                    ("events", value(events)),
                    ("count", value(model.collaboration_count)),
                    ("notes", optional(model.notes.clone())),
                    ("subject", value(model.subject_agent.clone())),
                    ("observer", value(model.observer_agent.clone())),
                    ("now", value(now)),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    /// One observer's models, most-trusted first.
    pub async fn list_agent_models(
        &self,
        owner: &OwnerScope,
        observer_agent: &str,
        limit: u32,
    ) -> CognitionResult<Vec<AgentModel>> {
        let rows: Vec<AgentModelRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_agent_model \
                 WHERE owner_id = $owner AND scope = $scope AND observer_agent = $observer \
                 ORDER BY trust DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("observer", value(observer_agent.to_string())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(rows.into_iter().map(agent_model_from_row).collect())
    }

    // -------------------------------------------------------- calibration

    /// Record a predicted confidence; the outcome comes later.
    pub async fn record_calibration(
        &self,
        owner: &OwnerScope,
        kind: &str,
        statement: Option<String>,
        predicted_confidence: f64,
    ) -> CognitionResult<CalibrationRecord> {
        let record_id = uuid();
        self.engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 kind = $kind, statement = $statement, predicted_confidence = $confidence, \
                 outcome = NONE, brier = NONE, created_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_CALIBRATION_TABLE, record_id.clone())),
                    ),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("kind", value(kind.to_string())),
                    ("statement", optional(statement.clone())),
                    ("confidence", value(predicted_confidence.clamp(0.0, 1.0))),
                    ("now", value(now_datetime())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(CalibrationRecord {
            record_id,
            kind: kind.to_string(),
            statement,
            predicted_confidence: predicted_confidence.clamp(0.0, 1.0),
            outcome: None,
            brier: None,
        })
    }

    /// Settle a prediction with its outcome, writing the Brier score.
    pub async fn resolve_calibration(
        &self,
        owner: &OwnerScope,
        record_id: &str,
        outcome: bool,
    ) -> CognitionResult<()> {
        let rows: Vec<CalibrationRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_calibration WHERE record_id = $record \
                 AND owner_id = $owner LIMIT 1;",
                vec![
                    ("record", value(record_id.to_string())),
                    ("owner", value(owner.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(());
        };
        let outcome_value = if outcome { 1.0 } else { 0.0 };
        let brier = (row.predicted_confidence - outcome_value).powi(2);
        self.engine
            .execute_with(
                "UPDATE $id SET outcome = $outcome, brier = $brier, resolved_at = $now;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            MEMORY_CALIBRATION_TABLE,
                            row.record_id.clone(),
                        )),
                    ),
                    ("outcome", value(outcome)),
                    ("brier", value(brier)),
                    ("now", value(now_datetime())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(())
    }

    /// The running calibration: (resolved count, mean Brier). The mean is the
    /// agent's calibration score — lower is better calibrated.
    pub async fn calibration_stats(
        &self,
        owner: &OwnerScope,
        kind: &str,
    ) -> CognitionResult<(i64, f64)> {
        let count = self
            .count(
                owner,
                MEMORY_CALIBRATION_TABLE,
                Some(&format!("kind = '{kind}' AND outcome IS NOT NONE")),
            )
            .await?;
        if count == 0 {
            return Ok((0, 0.0));
        }
        let rows: Vec<MeanRow> = self
            .engine
            .query_with(
                "SELECT math::mean(brier) AS mean FROM memory_calibration \
                 WHERE owner_id = $owner AND scope = $scope AND kind = $kind \
                 AND brier IS NOT NONE GROUP ALL;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("kind", value(kind.to_string())),
                ],
            )
            .await
            .map_err(storage)?;
        let mean = rows.first().and_then(|row| row.mean).unwrap_or(0.0);
        Ok((count, mean))
    }

    // ---------------------------------------------------- live + versioned

    /// Subscribe to a swarm's blackboard pushes.
    ///
    /// This is the phase-2 upgrade over polling: the engine pushes each change
    /// as it happens, so a swarm member sees a keyed write the moment it lands.
    pub async fn subscribe_blackboard(
        &self,
        owner: &OwnerScope,
        swarm_id: &str,
    ) -> CognitionResult<surrealdb::method::QueryStream<surrealdb::types::Value>> {
        let mut response = self
            .engine
            .db()
            .query("LIVE SELECT * FROM memory_blackboard WHERE owner_id = $owner AND swarm_id = $swarm;")
            .bind(("owner", value(owner.owner_id.clone())))
            .bind(("swarm", value(swarm_id.to_string())))
            .await
            .map_err(|error| {
                CognitionError::Storage(format!("cannot open the live query: {error}"))
            })?;
        response = response.check().map_err(|error| {
            CognitionError::Storage(format!("cannot open the live query: {error}"))
        })?;
        let stream = response.stream(0).map_err(|error| {
            CognitionError::Storage(format!("cannot open the live query: {error}"))
        })?;
        Ok(stream)
    }

    /// A board as it was at a moment: a `VERSION` read against SurrealKV's
    /// versionstamps, degrading to a created-at filter when the engine does
    /// not honor the clause.
    pub async fn board_history_at(
        &self,
        owner: &OwnerScope,
        swarm_id: &str,
        at_rfc3339: &str,
        limit: u32,
    ) -> CognitionResult<HistoryRead<BlackboardRecord>> {
        let at = datetime_from_rfc3339(at_rfc3339)?;
        let versioned: Result<Vec<BlackboardRow>, _> = self
            .engine
            .query_with(
                "SELECT * FROM memory_blackboard \
                 WHERE owner_id = $owner AND swarm_id = $swarm VERSION $at LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("swarm", value(swarm_id.to_string())),
                    ("at", value(at.clone())),
                    ("limit", value(limit)),
                ],
            )
            .await;
        if let Ok(rows) = versioned {
            return Ok(HistoryRead {
                rows: rows.into_iter().map(blackboard_from_row).collect(),
                exact: true,
            });
        }
        let rows: Vec<BlackboardRow> = self
            .engine
            .query_with(
                "SELECT * FROM memory_blackboard \
                 WHERE owner_id = $owner AND swarm_id = $swarm AND created_at <= $at \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("swarm", value(swarm_id.to_string())),
                    ("at", value(at)),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(HistoryRead {
            rows: rows.into_iter().map(blackboard_from_row).collect(),
            exact: false,
        })
    }
}
