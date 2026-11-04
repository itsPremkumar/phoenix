//! The forgetting engine: Ebbinghaus decay, SM-2 spaced repetition and capacity
//! eviction.
//!
//! Human memory forgets on a curve, not a cliff: retention halves per unit of
//! "memory stability", and every access reinforces the trace by stretching that
//! stability. Agents that never forget drown in their own history — retrieval
//! quality decays long before the disk fills — and agents that delete lose the
//! audit trail. This engine therefore moves items through lifecycle states
//! (`active` → `dormant`/`archived`) and fades salience instead of deleting
//! anything, and schedules deliberate review with SM-2, the spaced-repetition
//! algorithm proven on human learners. The math is Rust because it composes
//! per-item state SurrealQL has no operator for; every decision it reaches is
//! written back as an ordinary update.

use surrealdb::types::{Datetime, RecordId, SurrealValue};

use phoenix_storage_surrealdb::engine::value;
use phoenix_storage_surrealdb::schema::MEMORY_TABLE;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionError, CognitionResult, OwnerScope};

/// Below this retention an item that was never even accessed once goes dormant:
/// the trace is effectively unrecoverable, so it stops competing for recall.
const DORMANT_RETENTION_BELOW: f64 = 0.02;
/// Below this retention an item fades: still recallable, but its salience is
/// halved so it stops crowding out fresher memories.
const FADE_RETENTION_BELOW: f64 = 0.15;
/// How much a touch lifts salience, capped at 1.0.
const TOUCH_SALIENCE_LIFT: f64 = 0.2;
/// How much a fade multiplies salience down.
const FADE_SALIENCE_FACTOR: f64 = 0.5;

/// The millisecond count of one day, the unit the decay math works in.
const MS_PER_DAY: f64 = 86_400_000.0;

// ---------------------------------------------------------------------------
// SM-2 spaced repetition
// ---------------------------------------------------------------------------

/// The durable scheduling state of one item under SM-2.
///
/// The three numbers are the entire SuperMemo-2 state: how easy the item has
/// proven (easiness), how long to wait before the next review (interval), and
/// how many consecutive successful reviews it has had (repetitions). SM-2 is
/// used rather than a fancier scheduler because its state is three plain
/// numbers that survive any storage schema.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sm2State {
    /// The easiness factor EF, `>= 1.3`. Higher means reviews can space out
    /// faster.
    pub easiness: f64,
    /// The current inter-review interval in days.
    pub interval_days: i64,
    /// The count of consecutive successful reviews.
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
    /// The state's own snapshot, for callers that keep it inline on a record.
    pub fn new(easiness: f64, interval_days: i64, repetitions: i64) -> Self {
        Self {
            easiness,
            interval_days,
            repetitions,
        }
    }
}

/// Advance an SM-2 state by one review of the given `quality` (0..=5).
///
/// This is the standard SM-2 recurrence: the easiness factor moves by
/// `0.1 - (5-q)·(0.08 + (5-q)·0.25)` and never drops below 1.3; a quality of 3
/// or better counts as a success (repetitions += 1, interval 1 → 6 → previous ×
/// EF), anything less resets repetitions to 0 and the interval to a single day.
/// Values above 5 are clamped to 5 so a misbehaving caller cannot inflate EF.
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

/// Whether an SM-2 item is due for review at `now`.
///
/// Due means the scheduled interval since the last review has fully elapsed.
/// An unparseable or empty timestamp reports due: when the scheduler cannot
/// tell when the last review happened, reviewing again is the safe answer.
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

// ---------------------------------------------------------------------------
// Ebbinghaus retention
// ---------------------------------------------------------------------------

/// The exact age in days between two chrono timestamps.
fn age_days(last: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Utc>) -> f64 {
    (now - last).num_milliseconds() as f64 / MS_PER_DAY
}

/// The Ebbinghaus retention `0.5^(age_days / stability_days)` between two
/// known timestamps, clamped to `[0, 1]`.
///
/// Retention here is defined as "probability the trace is still reachable",
/// expressed as a power-law half-life over the item's stability. The stability
/// (in days) is the half-life: an item reinforced yesterday has a long one, an
/// item never touched decays on the configured default. A non-positive
/// stability is treated as instant forgetting (retention 0.0), except for a
/// non-positive age, which is full retention — the guards keep the formula
/// total instead of producing `NaN`.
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

/// The Ebbinghaus retention of an item whose last reinforcement is an RFC 3339
/// stamp, clamped to `[0, 1]`.
///
/// An empty, missing (`"none"`-style) or unparseable stamp yields 1.0 rather
/// than an error: no reinforcement history means there is no evidence of decay
/// yet, and the sweep's caller always substitutes a real timestamp
/// (`last_reinforced_at` else `created_at`) before it matters.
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

// ---------------------------------------------------------------------------
// The decay sweep
// ---------------------------------------------------------------------------

/// What the decay sweep should do with one item.
///
/// The actions form a ladder of forgetfulness. `Touch` is reinforcement, not
/// punishment: an item the sweep found healthy earns a small salience lift, the
/// computational analogue of how re-encountering a fact strengthens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecayAction {
    /// Reinforce: lift salience toward 1.0 by a fixed step.
    Touch,
    /// Fade: halve salience. The item stays active and recallable.
    Fade,
    /// Dormant: move the item out of the active set entirely.
    Dormant,
}

/// The sweep's verdict for one item.
///
/// The pure [`decide`] function fills `action` and `retention` and leaves
/// `record_id` empty; the sweep attaches the record id it decided for, so the
/// decision can be logged or written per item.
#[derive(Debug, Clone)]
pub struct DecayDecision {
    /// The memory_item record id this decision applies to.
    pub record_id: String,
    /// The action to apply.
    pub action: DecayAction,
    /// The retention that produced the action, in `[0, 1]`.
    pub retention: f64,
}

/// Decide the decay action from an item's retention, access count and salience.
///
/// The thresholds, in order:
///
/// * `retention < 0.02` **and** `access_count == 0` → [`DecayAction::Dormant`]:
///   the trace is effectively gone and nobody ever needed it.
/// * `retention < 0.15` → [`DecayAction::Fade`]: decayed but present; halve
///   its salience so it stops crowding fresher memories.
/// * everything else — the strong band (`retention > 0.8`) *and* the middle
///   band (`0.15 ..= 0.8`) — → [`DecayAction::Touch`]. Both bands return Touch
///   because the sweep itself filters what to apply: Touch writes only when it
///   would change salience, and the caller (the dream orchestrator) may choose
///   to touch only items that were actually retrieved this cycle. Keeping the
///   default action permissive means the decision function stays a pure
///   mapping and the policy lives in one documented place: here.
pub fn decide(retention: f64, access_count: i64, salience: f64) -> DecayDecision {
    // `salience` deliberately does not steer the ladder yet: the thresholds are
    // retention-only, exactly as documented above. The parameter stays so the
    // policy can grow (important items resisting fade, for instance) without
    // breaking every caller.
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

/// What one decay sweep did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecayReport {
    /// How many active items the sweep examined.
    pub scanned: usize,
    /// How many items had their salience halved.
    pub faded: usize,
    /// How many items were moved to `dormant`.
    pub dormant: usize,
    /// How many items had their salience lifted.
    pub touched: usize,
}

/// A row of the decay-sweep scan.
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

/// One decay sweep over the owner's active items.
///
/// Every scanned item gets a verdict from [`decide`] on its Ebbinghaus
/// retention (anchored at `last_reinforced_at`, falling back to `created_at`):
/// dormant items are moved to the `dormant` state, faded items have their
/// salience halved, touched items have it lifted by 0.2 toward 1.0. Writes that
/// would change nothing — fading an already-zero salience, touching an item
/// already at 1.0 — are skipped, and only applied actions are counted in the
/// report. The scan is capped so a first run against a large corpus is a
/// bounded amount of work, not a full-table rewrite.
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
        // The decay anchor is the last reinforcement, or creation when the item
        // was never reinforced: a brand-new item has no decay history yet.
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

/// The 24 `memory_type` wire names, exactly as the schema's ASSERT list spells
/// them. Compile-time constants only: they are never built from user input.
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

/// Enforce a per-type capacity by archiving the least recently used overflow.
///
/// Unbounded growth per type degrades retrieval long before it exhausts disk,
/// so this sweep caps every memory type at `max_per_type` active items: the
/// overflow is archived (never deleted — the audit trail survives) oldest-
/// accessed-first, exactly the K-tier least-recently-used policy the plan
/// prescribes. A `max_per_type` of 0 disables the sweep, matching the config
/// convention that zero means "no limit". Returns how many items were archived.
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
        // The predicate is composed from a compile-time constant, never from
        // user input, mirroring the rule `CognitionRepo::count` documents.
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
        repo.engine()
            .execute_with(
                "UPDATE memory_item SET state = 'archived', updated_at = $now \
                 WHERE owner_id = $owner AND scope = $scope AND memory_type = $type \
                 AND state = 'active' ORDER BY accessed_at ASC, created_at ASC LIMIT $overflow;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("type", value(*memory_type)),
                    ("overflow", value(overflow)),
                    ("now", value(Datetime::now())),
                ],
            )
            .await
            .map_err(storage)?;
        archived += overflow as usize;
    }
    Ok(archived)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sm2_successes_space_out_and_failures_reset() {
        // The canonical SM-2 walk: 1 day, 6 days, then previous × EF.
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

        // A lapse resets the streak to a single day and clamps EF at 1.3.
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
        // Best quality lifts EF by the full 0.1.
        assert!((sm2_review(&Sm2State::default(), 5).easiness - 2.6).abs() < 1e-9);
        // Worst quality would go far negative; the clamp holds at 1.3.
        assert!((sm2_review(&Sm2State::default(), 0).easiness - 1.3).abs() < 1e-9);
        // Out-of-range quality is clamped to 5, not panicked on.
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
        // Unparseable stamps report due: reviewing again is the safe answer.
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
        // A future reinforcement clamps to full retention.
        let future = (now + chrono::Duration::days(2)).to_rfc3339();
        assert!((ebbinghaus_retention(7.0, &future, now).unwrap() - 1.0).abs() < 1e-12);
        // Missing or invalid stamps carry no evidence of decay.
        assert_eq!(ebbinghaus_retention(7.0, "", now).unwrap(), 1.0);
        assert_eq!(
            ebbinghaus_retention(7.0, "once upon a time", now).unwrap(),
            1.0
        );
        // Zero stability forgets instantly once any age accrues.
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
        // Dormant: effectively gone and never accessed.
        assert_eq!(decide(0.019, 0, 0.5).action, DecayAction::Dormant);
        assert_eq!(decide(0.0, 0, 0.5).action, DecayAction::Dormant);
        // Accessed items never go dormant, however decayed.
        assert_eq!(decide(0.01, 1, 0.5).action, DecayAction::Fade);
        // Fade band: decayed but recallable.
        assert_eq!(decide(0.10, 0, 0.5).action, DecayAction::Fade);
        assert_eq!(decide(0.149, 3, 0.5).action, DecayAction::Fade);
        // Touch band: everything healthier, including the middle.
        assert_eq!(decide(0.15, 0, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(0.5, 0, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(0.9, 2, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(1.0, 9, 0.5).action, DecayAction::Touch);
        // The retention is carried through clamped, and the pure call leaves
        // the record id for the sweep to fill.
        let decision = decide(0.1, 0, 0.5);
        assert!((decision.retention - 0.1).abs() < 1e-9);
        assert_eq!(decision.record_id, "");
        assert_eq!(decide(2.0, 0, 0.5).retention, 1.0);
    }
}
