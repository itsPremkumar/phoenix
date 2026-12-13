use surrealdb::types::{Datetime, RecordId, SurrealValue};

use phoenix_storage_surrealdb::engine::value;
use phoenix_storage_surrealdb::schema::MEMORY_TABLE;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionError, CognitionResult, OwnerScope};

const DORMANT_RETENTION_BELOW: f64 = 0.02;
const FADE_RETENTION_BELOW: f64 = 0.15;
const TOUCH_SALIENCE_LIFT: f64 = 0.2;
const FADE_SALIENCE_FACTOR: f64 = 0.5;

const MS_PER_DAY: f64 = 86_400_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sm2State {
    pub easiness: f64,
    pub interval_days: i64,
    pub repetitions: i64,
}

impl Default for Sm2State {
    fn default() -> Self {
        Self {
            easiness: 2.5,
            interval_days: 0,
            repetitions: 0,
        }
    }
}

impl Sm2State {
    pub fn new(easiness: f64, interval_days: i64, repetitions: i64) -> Self {
        Self {
            easiness,
            interval_days,
            repetitions,
        }
    }
}

pub fn sm2_review(state: &Sm2State, quality: u32) -> Sm2State {
    let quality = quality.min(5);
    let five_minus = 5.0 - quality as f64;
    let easiness = (state.easiness + 0.1 - five_minus * (0.08 + five_minus * 0.25)).max(1.3);
    if quality < 3 {
        return Sm2State {
            easiness,
            interval_days: 1,
            repetitions: 0,
        };
    }
    let repetitions = state.repetitions + 1;
    let interval_days = match repetitions {
        1 => 1,
        2 => 6,
        _ => ((state.interval_days as f64) * easiness).round().max(1.0) as i64,
    };
    Sm2State {
        easiness,
        interval_days,
        repetitions,
    }
}

pub fn sm2_due(
    state: &Sm2State,
    last_reviewed_at: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    let Ok(last) = chrono::DateTime::parse_from_rfc3339(last_reviewed_at.trim()) else {
        return true;
    };
    let last = last.with_timezone(&chrono::Utc);
    now >= last + chrono::Duration::days(state.interval_days.max(0))
}

fn age_days(last: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Utc>) -> f64 {
    (now - last).num_milliseconds() as f64 / MS_PER_DAY
}

pub fn retention_between(
    stability_days: f64,
    last_reinforced: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
) -> f64 {
    let age = age_days(last_reinforced, now);
    if stability_days <= 0.0 {
        return if age <= 0.0 { 1.0 } else { 0.0 };
    }
    0.5f64.powf(age / stability_days).clamp(0.0, 1.0)
}

pub fn ebbinghaus_retention(
    stability_days: f64,
    last_reinforced_at: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> CognitionResult<f64> {
    if last_reinforced_at.trim().is_empty() {
        return Ok(1.0);
    }
    match chrono::DateTime::parse_from_rfc3339(last_reinforced_at.trim()) {
        Ok(stamp) => Ok(retention_between(
            stability_days,
            stamp.with_timezone(&chrono::Utc),
            now,
        )),
        Err(_) => Ok(1.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecayAction {
    Touch,
    Fade,
    Dormant,
}

#[derive(Debug, Clone)]
pub struct DecayDecision {
    pub record_id: String,
    pub action: DecayAction,
    pub retention: f64,
}

pub fn decide(retention: f64, access_count: i64, salience: f64) -> DecayDecision {
    let _ = salience;
    let action = if retention < DORMANT_RETENTION_BELOW && access_count == 0 {
        DecayAction::Dormant
    } else if retention < FADE_RETENTION_BELOW {
        DecayAction::Fade
    } else {
        DecayAction::Touch
    };
    DecayDecision {
        record_id: String::new(),
        action,
        retention: retention.clamp(0.0, 1.0),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecayReport {
    pub scanned: usize,
    pub faded: usize,
    pub dormant: usize,
    pub touched: usize,
}

#[derive(Debug, Clone, SurrealValue, serde::Serialize, serde::Deserialize)]
struct DecayRow {
    record_id: String,
    importance: f64,
    salience: f64,
    access_count: i64,
    last_reinforced_at: Option<Datetime>,
    created_at: Datetime,
}

fn storage(error: phoenix_storage_surrealdb::error::SurrealError) -> CognitionError {
    CognitionError::Storage(error.to_string())
}

pub async fn sweep_decay(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    stability_days: f64,
    max_scan: u32,
) -> CognitionResult<DecayReport> {
    let rows: Vec<DecayRow> = repo
        .engine()
        .query_with(
            "SELECT record_id, importance, salience, access_count, last_reinforced_at, created_at \
             FROM memory_item \
             WHERE owner_id = $owner AND scope = $scope AND state = 'active' LIMIT $max;",
            vec![
                ("owner", value(owner.owner_id.clone())),
                ("scope", value(owner.scope.clone())),
                ("max", value(max_scan)),
            ],
        )
        .await
        .map_err(storage)?;
    let mut report = DecayReport {
        scanned: rows.len(),
        ..DecayReport::default()
    };
    for row in rows {
        let anchor: chrono::DateTime<chrono::Utc> =
            row.last_reinforced_at.unwrap_or(row.created_at).into();
        let retention = retention_between(stability_days, anchor, chrono::Utc::now());
        let decision = decide(retention, row.access_count, row.salience);
        tracing::debug!(
            record_id = %row.record_id,
            importance = row.importance,
            retention,
            action = ?decision.action,
            "decay sweep decision"
        );
        let id = RecordId::new(MEMORY_TABLE, row.record_id.clone());
        match decision.action {
            DecayAction::Dormant => {
                repo.engine()
                    .execute_with(
                        "UPDATE $id SET state = 'dormant', updated_at = $now \
                         WHERE owner_id = $owner;",
                        vec![
                            ("id", value(id)),
                            ("now", value(Datetime::now())),
                            ("owner", value(owner.owner_id.clone())),
                        ],
                    )
                    .await
                    .map_err(storage)?;
                report.dormant += 1;
            }
            DecayAction::Fade => {
                let faded = (row.salience * FADE_SALIENCE_FACTOR).clamp(0.0, 1.0);
                if (faded - row.salience).abs() <= f64::EPSILON {
                    continue;
                }
                repo.engine()
                    .execute_with(
                        "UPDATE $id SET salience = $salience, updated_at = $now \
                         WHERE owner_id = $owner;",
                        vec![
                            ("id", value(id)),
                            ("salience", value(faded)),
                            ("now", value(Datetime::now())),
                            ("owner", value(owner.owner_id.clone())),
                        ],
                    )
                    .await
                    .map_err(storage)?;
                report.faded += 1;
            }
            DecayAction::Touch => {
                let lifted = (row.salience + TOUCH_SALIENCE_LIFT).min(1.0);
                if lifted <= row.salience {
                    continue;
                }
                repo.engine()
                    .execute_with(
                        "UPDATE $id SET salience = $salience, updated_at = $now \
                         WHERE owner_id = $owner;",
                        vec![
                            ("id", value(id)),
                            ("salience", value(lifted)),
                            ("now", value(Datetime::now())),
                            ("owner", value(owner.owner_id.clone())),
                        ],
                    )
                    .await
                    .map_err(storage)?;
                report.touched += 1;
            }
        }
    }
    Ok(report)
}

const MEMORY_TYPES: &[&str] = &[
    "working",
    "episodic",
    "semantic",
    "procedural",
    "prospective",
    "short_term",
    "long_term",
    "conversational",
    "summary",
    "goal",
    "task",
    "preference",
    "project",
    "workspace",
    "agent",
    "shared",
    "knowledge",
    "temporal",
    "event",
    "sensory",
    "parametric",
    "reflective",
    "note",
    "declarative",
];

pub async fn capacity_eviction(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    max_per_type: usize,
) -> CognitionResult<usize> {
    if max_per_type == 0 {
        return Ok(0);
    }
    let cap = max_per_type as i64;
    let mut archived = 0usize;
    for memory_type in MEMORY_TYPES {
        let count = repo
            .count(
                owner,
                MEMORY_TABLE,
                Some(&format!(
                    "state = 'active' AND memory_type = '{memory_type}'"
                )),
            )
            .await?;
        if count <= cap {
            continue;
        }
        let overflow = count - cap;
        let ids: Vec<RecordId> = repo
            .engine()
            .query_with(
                "SELECT VALUE id FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND memory_type = $type \
                 AND state = 'active' ORDER BY accessed_at ASC, created_at ASC LIMIT $overflow;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("type", value(*memory_type)),
                    ("overflow", value(overflow)),
                ],
            )
            .await
            .map_err(storage)?;
        if ids.is_empty() {
            continue;
        }
        let evicted = ids.len();
        repo.engine()
            .execute_with(
                "UPDATE memory_item SET state = 'archived', updated_at = $now \
                 WHERE id IN $ids;",
                vec![("ids", value(ids)), ("now", value(Datetime::now()))],
            )
            .await
            .map_err(storage)?;
        archived += evicted;
    }
    Ok(archived)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sm2_successes_space_out_and_failures_reset() {
        let state = Sm2State::default();
        let state = sm2_review(&state, 4);
        assert!((state.easiness - 2.27).abs() < 1e-9);
        assert_eq!((state.repetitions, state.interval_days), (1, 1));

        let state = sm2_review(&state, 4);
        assert!((state.easiness - 2.04).abs() < 1e-9);
        assert_eq!((state.repetitions, state.interval_days), (2, 6));

        let state = sm2_review(&state, 4);
        assert!((state.easiness - 1.81).abs() < 1e-9);
        assert_eq!(state.repetitions, 3);
        assert_eq!(state.interval_days, (6.0_f64 * 1.81).round() as i64);

        let state = sm2_review(&state, 2);
        assert!((state.easiness - 1.3).abs() < 1e-9);
        assert_eq!(state.repetitions, 0);
        assert_eq!(state.interval_days, 1);
    }

    #[test]
    fn sm2_easiness_moves_per_quality_and_never_drops_below_1_3() {
        for quality in 0..=5u32 {
            let next = sm2_review(&Sm2State::default(), quality);
            assert!(next.easiness >= 1.3);
        }
        assert!((sm2_review(&Sm2State::default(), 5).easiness - 2.6).abs() < 1e-9);
        assert!((sm2_review(&Sm2State::default(), 0).easiness - 1.3).abs() < 1e-9);
        assert!((sm2_review(&Sm2State::default(), 9).easiness - 2.6).abs() < 1e-9);
    }

    #[test]
    fn sm2_due_respects_the_interval_and_fails_open() {
        let now = chrono::Utc::now();
        let state = Sm2State {
            easiness: 2.5,
            interval_days: 7,
            repetitions: 2,
        };
        let five_days_ago = (now - chrono::Duration::days(5)).to_rfc3339();
        let ten_days_ago = (now - chrono::Duration::days(10)).to_rfc3339();
        assert!(!sm2_due(&state, &five_days_ago, now));
        assert!(sm2_due(&state, &ten_days_ago, now));
        assert!(sm2_due(&state, "", now));
        assert!(sm2_due(&state, "recently", now));
    }

    #[test]
    fn ebbinghaus_retention_halves_per_stability() {
        let now = chrono::Utc::now();
        let seven_days_ago = (now - chrono::Duration::days(7)).to_rfc3339();
        let now_stamp = now.to_rfc3339();
        assert!((ebbinghaus_retention(7.0, &seven_days_ago, now).unwrap() - 0.5).abs() < 1e-9);
        assert!((ebbinghaus_retention(7.0, &now_stamp, now).unwrap() - 1.0).abs() < 1e-9);
        let future = (now + chrono::Duration::days(2)).to_rfc3339();
        assert!((ebbinghaus_retention(7.0, &future, now).unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(ebbinghaus_retention(7.0, "", now).unwrap(), 1.0);
        assert_eq!(
            ebbinghaus_retention(7.0, "once upon a time", now).unwrap(),
            1.0
        );
        assert_eq!(
            ebbinghaus_retention(0.0, &seven_days_ago, now).unwrap(),
            0.0
        );
    }

    #[test]
    fn retention_between_is_monotone_in_age() {
        let now = chrono::Utc::now();
        let one_day = retention_between(7.0, now - chrono::Duration::days(1), now);
        let eight_days = retention_between(7.0, now - chrono::Duration::days(8), now);
        let sixty_days = retention_between(7.0, now - chrono::Duration::days(60), now);
        assert!(one_day > eight_days);
        assert!(eight_days > sixty_days);
        assert!((one_day - 0.5f64.powf(1.0 / 7.0)).abs() < 1e-9);
    }

    #[test]
    fn decide_partitions_the_retention_axis() {
        assert_eq!(decide(0.019, 0, 0.5).action, DecayAction::Dormant);
        assert_eq!(decide(0.0, 0, 0.5).action, DecayAction::Dormant);
        assert_eq!(decide(0.01, 1, 0.5).action, DecayAction::Fade);
        assert_eq!(decide(0.10, 0, 0.5).action, DecayAction::Fade);
        assert_eq!(decide(0.149, 3, 0.5).action, DecayAction::Fade);
        assert_eq!(decide(0.15, 0, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(0.5, 0, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(0.9, 2, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(1.0, 9, 0.5).action, DecayAction::Touch);
        let decision = decide(0.1, 0, 0.5);
        assert!((decision.retention - 0.1).abs() < 1e-9);
        assert_eq!(decision.record_id, "");
        assert_eq!(decide(2.0, 0, 0.5).retention, 1.0);
    }
}
