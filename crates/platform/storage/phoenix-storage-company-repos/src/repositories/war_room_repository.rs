use crate::war_rooms::{quorum_met, WarContribution, WarRoom, WarRoomRepository, WarStanceCount};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use surrealdb::types::SurrealValue;

use super::common::storage_error;
use crate::{engine::value, error::SurrealError, SurrealEngine};

const LOCAL_WAR_ROOM_OWNER: &str = "local";

#[derive(Debug, Clone, SurrealValue)]
struct WarRoomRecord {
    record_id: String,
    owner_id: String,
    question: String,
    policy: String,
    state: String,
    rounds: i64,
    created_at: String,
    closed_at: Option<String>,
}

#[derive(Debug, Clone, SurrealValue)]
struct WarContributionRecord {
    record_id: String,
    owner_id: String,
    room_id: String,
    round: i64,
    author: String,
    stance: String,
    body: String,
    created_at: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct WarStanceCountRecord {
    room_id: String,
    stance: String,
    total: i64,
}

#[derive(Clone)]
pub struct SurrealWarRoomRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealWarRoomRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine,
            owner_id: LOCAL_WAR_ROOM_OWNER.into(),
        }
    }

    fn room(row: WarRoomRecord) -> WarRoom {
        WarRoom {
            id: row.record_id,
            question: row.question,
            policy: row.policy,
            state: row.state,
            rounds: row.rounds,
            created_at: row.created_at,
            closed_at: row.closed_at,
        }
    }

    fn contribution(row: WarContributionRecord) -> WarContribution {
        WarContribution {
            id: row.record_id,
            room_id: row.room_id,
            round: row.round,
            author: row.author,
            stance: row.stance,
            body: row.body,
            created_at: row.created_at,
        }
    }

    fn room_record(owner_id: &str, room: &WarRoom) -> WarRoomRecord {
        WarRoomRecord {
            record_id: room.id.clone(),
            owner_id: owner_id.into(),
            question: room.question.clone(),
            policy: room.policy.clone(),
            state: room.state.clone(),
            rounds: room.rounds,
            created_at: room.created_at.clone(),
            closed_at: room.closed_at.clone(),
        }
    }

    fn contribution_record(owner_id: &str, row: &WarContribution) -> WarContributionRecord {
        WarContributionRecord {
            record_id: row.id.clone(),
            owner_id: owner_id.into(),
            room_id: row.room_id.clone(),
            round: row.round,
            author: row.author.clone(),
            stance: row.stance.clone(),
            body: row.body.clone(),
            created_at: row.created_at.clone(),
        }
    }

    async fn get_record(&self, id: &str) -> Result<Option<WarRoomRecord>> {
        let mut rows: Vec<WarRoomRecord> = self
            .engine
            .query_with(
                "SELECT * FROM war_room WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.pop())
    }
}

#[async_trait]
impl WarRoomRepository for SurrealWarRoomRepository {
    async fn create_war_room(&self, question: &str, policy: &str) -> Result<WarRoom> {
        let question = question.trim();
        if question.is_empty() {
            return Err(PhoenixError::Invalid("a war room needs a question".into()));
        }
        if question.len() > 4_096 {
            return Err(PhoenixError::Invalid(
                "a war room question must be at most 4096 bytes".into(),
            ));
        }
        let policy = policy.trim();
        if !["any", "majority", "supermajority", "all"].contains(&policy) {
            return Err(PhoenixError::Invalid(format!(
                "unknown quorum policy `{policy}`; expected any, majority, supermajority or all"
            )));
        }
        let now = chrono::Utc::now().to_rfc3339();
        let room = WarRoom {
            id: phoenix_core::EventId::new().to_string(),
            question: question.to_string(),
            policy: policy.to_string(),
            state: "open".into(),
            rounds: 0,
            created_at: now,
            closed_at: None,
        };
        let record = Self::room_record(&self.owner_id, &room);
        self.engine
            .query_with::<WarRoomRecord>(
                "CREATE type::record('war_room', $id) CONTENT $record RETURN AFTER;",
                vec![("id", value(room.id.clone())), ("record", value(record))],
            )
            .await
            .map_err(storage_error)?;
        Ok(room)
    }

    async fn get_war_room(&self, id: &str) -> Result<Option<WarRoom>> {
        Ok(self.get_record(id).await?.map(Self::room))
    }

    async fn list_war_rooms(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WarRoom>> {
        let (query, bindings) = if let Some(state) = state_filter {
            ("SELECT * FROM war_room WHERE owner_id = $owner AND state = $state ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
                vec![("owner", value(self.owner_id.clone())), ("state", value(state.to_owned())), ("limit", value(limit.clamp(1, 500) as i64))])
        } else {
            ("SELECT * FROM war_room WHERE owner_id = $owner ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
                vec![("owner", value(self.owner_id.clone())), ("limit", value(limit.clamp(1, 500) as i64))])
        };
        let rows: Vec<WarRoomRecord> = self
            .engine
            .query_with(query, bindings)
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::room).collect())
    }

    async fn list_war_contributions(
        &self,
        room_id: &str,
        limit: usize,
    ) -> Result<Vec<WarContribution>> {
        let rows: Vec<WarContributionRecord> = self.engine.query_with(
            "SELECT * FROM war_room_contribution WHERE owner_id = $owner AND room_id = $room ORDER BY round ASC, created_at ASC, record_id ASC LIMIT $limit;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("room", value(room_id.to_owned())),
                ("limit", value(limit.clamp(1, 10_000) as i64)),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::contribution).collect())
    }

    async fn count_war_stances(&self, room_ids: &[String]) -> Result<Vec<WarStanceCount>> {
        if room_ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows: Vec<WarStanceCountRecord> = self
            .engine
            .query_with(
                "SELECT room_id, stance, count() AS total FROM war_room_contribution \
                 WHERE owner_id = $owner AND room_id IN $rooms \
                 GROUP BY room_id, stance;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("rooms", value(room_ids.to_vec())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows
            .into_iter()
            .map(|row| WarStanceCount {
                room_id: row.room_id,
                stance: row.stance,
                total: row.total,
            })
            .collect())
    }

    async fn add_war_contribution(
        &self,
        room_id: &str,
        author: &str,
        stance: &str,
        body: &str,
    ) -> Result<(WarContribution, Option<WarRoom>, bool)> {
        let stance = stance.trim();
        if !["supports", "opposes", "unsure"].contains(&stance) {
            return Err(PhoenixError::Invalid(format!(
                "unknown stance `{stance}`; expected supports, opposes or unsure"
            )));
        }
        let author = author.trim();
        let body = body.trim();
        if author.is_empty() || author.len() > 256 {
            return Err(PhoenixError::Invalid(
                "a contribution author must contain 1 to 256 bytes".into(),
            ));
        }
        if body.is_empty() {
            return Err(PhoenixError::Invalid("a contribution needs a body".into()));
        }
        if body.len() > 32 * 1024 {
            return Err(PhoenixError::Invalid(
                "a contribution must be at most 32 KiB".into(),
            ));
        }
        let owner_id = self.owner_id.clone();
        let room_key = room_id.to_owned();
        let author = author.to_owned();
        let stance = stance.to_owned();
        let body = body.to_owned();
        let contribution_id = phoenix_core::EventId::new().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let outcome = self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let inner: phoenix_core::Result<(WarContribution, Option<WarRoom>, bool)> =
                    async move {
                let mut selected = transaction.query("SELECT * FROM war_room WHERE owner_id = $owner AND record_id = $id LIMIT 1;")
                    .bind(("owner", value(owner_id.clone())))
                    .bind(("id", value(room_key.clone())))
                    .await.map_err(|error| PhoenixError::Storage(error.to_string()))?.check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let room_record = selected.take::<Vec<WarRoomRecord>>(0).map_err(|error| PhoenixError::Storage(error.to_string()))?.into_iter().next()
                    .ok_or_else(|| PhoenixError::NotFound { entity: "war room", id: room_key.clone() })?;
                if room_record.state != "open" {
                    return Err(PhoenixError::Invalid("the war room is closed".into()));
                }
                let mut prior = transaction.query("SELECT * FROM war_room_contribution WHERE owner_id = $owner AND room_id = $room ORDER BY round ASC, created_at ASC, record_id ASC;")
                    .bind(("owner", value(owner_id.clone())))
                    .bind(("room", value(room_key.clone())))
                    .await.map_err(|error| PhoenixError::Storage(error.to_string()))?.check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let prior: Vec<WarContributionRecord> = prior.take(0).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let prior: Vec<WarContribution> = prior.into_iter().map(Self::contribution).collect();
                let last_round = prior.last().map(|row| row.round).unwrap_or(0);
                let round = if prior.iter().filter(|row| row.round == last_round).any(|row| row.author == author) {
                    last_round + 1
                } else {
                    last_round.max(1)
                };
                let current_round: Vec<&WarContribution> = prior.iter().filter(|row| row.round == round).collect();
                let agreed = quorum_met(&room_record.policy, &current_round, &stance);
                let contribution = WarContribution {
                    id: contribution_id.clone(), room_id: room_key.clone(), round,
                    author: author.clone(), stance: stance.clone(), body: body.clone(), created_at: now.clone(),
                };
                let contribution_record = Self::contribution_record(&owner_id, &contribution);
                transaction.query("CREATE type::record('war_room_contribution', $id) CONTENT $record RETURN AFTER;")
                    .bind(("id", value(contribution_id.clone())))
                    .bind(("record", value(contribution_record)))
                    .await.map_err(|error| PhoenixError::Storage(error.to_string()))?.check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let state = if agreed { "closed" } else { "open" };
                let closed_at = if agreed { Some(now.clone()) } else { room_record.closed_at.clone() };
                let mut updated = transaction.query("UPDATE type::record('war_room', $id) SET rounds = $rounds, state = $state, closed_at = $closed_at RETURN AFTER;")
                    .bind(("id", value(room_key.clone())))
                    .bind(("rounds", value(round)))
                    .bind(("state", value(state.to_owned())))
                    .bind(("closed_at", value(closed_at)))
                    .await.map_err(|error| PhoenixError::Storage(error.to_string()))?.check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let updated: Vec<WarRoomRecord> = updated.take(0).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let room = updated.into_iter().next().map(Self::room);
                Ok((contribution, room, agreed))
                    }
                    .await;
                inner.map_err(|error| SurrealError::Query(error.to_string()))
            })
        }).await.map_err(storage_error)?;
        Ok(outcome)
    }

    async fn close_war_room(&self, id: &str) -> Result<WarRoom> {
        let now = chrono::Utc::now().to_rfc3339();
        let rows: Vec<WarRoomRecord> = self.engine.query_with(
            "UPDATE type::record('war_room', $id) SET state = 'closed', closed_at = $closed_at WHERE owner_id = $owner AND state = 'open' RETURN AFTER;",
            vec![("id", value(id.to_owned())), ("owner", value(self.owner_id.clone())), ("closed_at", value(now))],
        ).await.map_err(storage_error)?;
        if let Some(row) = rows.into_iter().next() {
            return Ok(Self::room(row));
        }
        self.get_war_room(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "war room",
                id: id.to_owned(),
            })
    }

    async fn delete_war_room(&self, id: &str) -> Result<bool> {
        let owner_id = self.owner_id.clone();
        let room_id = id.to_owned();
        let outcome = self
            .engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let inner: phoenix_core::Result<bool> = async move {
                        let mut deleted = transaction
                            .query(
                                "DELETE type::record('war_room', $id) WHERE owner_id = $owner RETURN BEFORE;",
                            )
                            .bind(("id", value(room_id.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .await
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?
                            .check()
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                        let deleted: Vec<WarRoomRecord> =
                            deleted.take(0).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                        if deleted.is_empty() {
                            return Ok(false);
                        }
                        transaction
                            .query(
                                "DELETE war_room_contribution WHERE owner_id = $owner AND room_id = $id;",
                            )
                            .bind(("id", value(room_id.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .await
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?
                            .check()
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                        Ok(true)
                    }
                    .await;
                    inner.map_err(|error| SurrealError::Query(error.to_string()))
                })
            })
            .await
            .map_err(storage_error)?;
        Ok(outcome)
    }

    async fn import_legacy(
        &self,
        rooms: &[WarRoom],
        contributions: &[WarContribution],
    ) -> Result<usize> {
        let mut copied = 0usize;
        for contribution in contributions {
            if !rooms.iter().any(|room| room.id == contribution.room_id)
                && self.get_record(&contribution.room_id).await?.is_none()
            {
                return Err(PhoenixError::Storage(format!(
                    "legacy war-room contribution `{}` refers to missing room `{}`",
                    contribution.id, contribution.room_id
                )));
            }
        }
        for room in rooms {
            let Some(existing) = self.get_record(&room.id).await? else {
                let record = Self::room_record(&self.owner_id, room);
                self.engine
                    .query_with::<WarRoomRecord>(
                        "CREATE type::record('war_room', $id) CONTENT $record RETURN AFTER;",
                        vec![("id", value(room.id.clone())), ("record", value(record))],
                    )
                    .await
                    .map_err(storage_error)?;
                copied += 1;
                continue;
            };
            if existing.record_id != room.id
                || existing.owner_id != self.owner_id
                || existing.question != room.question
                || existing.policy != room.policy
                || existing.state != room.state
                || existing.rounds != room.rounds
                || existing.created_at != room.created_at
                || existing.closed_at != room.closed_at
            {
                return Err(PhoenixError::Storage(format!(
                    "legacy war-room `{}` conflicts with an existing SurrealDB record",
                    room.id
                )));
            }
        }
        for contribution in contributions {
            let mut existing: Vec<WarContributionRecord> = self.engine.query_with(
                "SELECT * FROM war_room_contribution WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![("owner", value(self.owner_id.clone())), ("id", value(contribution.id.clone()))],
            ).await.map_err(storage_error)?;
            if let Some(existing) = existing.pop() {
                let row = Self::contribution(existing);
                if row.id != contribution.id
                    || row.room_id != contribution.room_id
                    || row.round != contribution.round
                    || row.author != contribution.author
                    || row.stance != contribution.stance
                    || row.body != contribution.body
                    || row.created_at != contribution.created_at
                {
                    return Err(PhoenixError::Storage(format!("legacy war-room contribution `{}` conflicts with an existing SurrealDB record", contribution.id)));
                }
                continue;
            }
            let record = Self::contribution_record(&self.owner_id, contribution);
            self.engine.query_with::<WarContributionRecord>(
                "CREATE type::record('war_room_contribution', $id) CONTENT $record RETURN AFTER;",
                vec![("id", value(contribution.id.clone())), ("record", value(record))],
            ).await.map_err(storage_error)?;
            copied += 1;
        }
        Ok(copied)
    }
}
