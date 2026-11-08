//! E4 Decision Reuse — a deterministic verdict ring for routing
//! (plan §5.E E4: "`phoenix-decisions`' exact-decision reuse ring caches
//! deterministic routing verdicts").
//!
//! The ring is the existing `phoenix-decisions` [`phoenix_decisions::DecisionCache`]
//! (capacity 512 by default, modes `off`/`shadow`/`live`, shadow first — the
//! crate's cautious default is kept) adapted to routing: the key derives from
//! the canonical `(trigger_kind, actor_class, thread_shape)` triple with the
//! **policy version as the fingerprint**, so any policy change invalidates
//! every cached verdict by construction (nothing survives a policy bump).
//!
//! # The hard rule: only deterministic verdicts are cached
//!
//! A cached routing verdict is only safe when re-deriving it would produce the
//! same result. The routing decision for an inferred candidate has two parts:
//!
//! * **Accept-mode gating** — fully determined by the policy snapshot (the
//!   policy version in the key captures every rule, mode and source part via
//!   [`crate::policy::PolicyVersion::compute`]). When no enabled rule is
//!   active the verdict `ignore {mode_off}` follows from the key alone: this
//!   is deterministic and cached.
//! * **The semantic assessment** — the model reads the trigger payload,
//!   sender identity and mutable thread context, **none of which the key
//!   captures** (`thread_shape` is the payload's *structural* shape — key
//!   names and value kinds — deliberately not its content). An
//!   assessment-derived verdict is therefore **never recorded**: the wiring
//!   inserts only verdicts computed before any assessor call, and the ring
//!   itself is a passive store — the caller decides what may enter.
//!
//! The mode default is `shadow`: lookups are counted, the work still runs, and
//! the stats show what *would* have been reused before `live` is turned on —
//! turning on `live` before the shadow numbers are known is how a stale
//! verdict reaches a user (the phoenix-decisions discipline).
//!
//! # No durable table (V1)
//!
//! The ring is process-local by design and **not** persisted to a
//! `superagent_route_cache` table: `phoenix-decisions` owns its state (the
//! plan's V1 boundary — the superagent consumes services, it does not
//! duplicate ownership), the policy-version fingerprint already invalidates
//! across restarts (a restart recomputes under the same policy, which is
//! correct), and a durable cache would add a second stale-verdict surface for
//! a call that is cheap to recompute. Revisit only if the shadow stats show a
//! hit rate worth the extra table.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

use phoenix_decisions::{DecisionCache, DecisionKey, DecisionMode, DecisionStats, Lookup};

use crate::domain::model::Trigger;
use crate::gate::Admission;

/// The `tool` name routing verdicts are cached under inside the ring.
pub const ROUTE_TOOL: &str = "superagent_route";

/// The default ring capacity (the phoenix-decisions default).
pub const DEFAULT_ROUTE_CAPACITY: usize = phoenix_decisions::DEFAULT_CAPACITY;

/// Ring configuration. Every field is `#[serde(default)]` so existing configs
/// stay readable; add fields only with defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteReuseConfig {
    /// Maximum stored verdicts; the ring evicts least-recently-used beyond it.
    #[serde(default = "default_capacity")]
    pub capacity: usize,
    /// `shadow` (default): count hits, still compute. `live`: serve the stored
    /// verdict. `off`: record and serve nothing.
    #[serde(default)]
    pub mode: DecisionMode,
    /// Optional freshness window in seconds: a stored verdict older than this
    /// is treated as a miss even in `live` mode. `None` (default) means no
    /// time-based expiry — the policy-version fingerprint is the invalidation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_seconds: Option<u64>,
}

fn default_capacity() -> usize {
    DEFAULT_ROUTE_CAPACITY
}

impl Default for RouteReuseConfig {
    fn default() -> Self {
        Self {
            capacity: DEFAULT_ROUTE_CAPACITY,
            mode: DecisionMode::default(),
            ttl_seconds: None,
        }
    }
}

/// A cached routing verdict — the Decision outcome plus its reasons, in the
/// small shape the eval layer can reconstruct an [`crate::engine::eval::EvalOutcome`]
/// from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteVerdict {
    /// The routing outcome class (`"ignore:mode_off"`, `"accept"`,
    /// `"observed"`, ... — the same codes the durable decision records use).
    #[serde(default)]
    pub outcome: String,
    /// The rules the verdict named (empty for ignores).
    #[serde(default)]
    pub rules: Vec<String>,
    /// When the verdict was recorded, RFC 3339.
    #[serde(default)]
    pub recorded_at: String,
}

impl RouteVerdict {
    /// The deterministic `ignore {mode_off}` verdict (no active rule — the
    /// accept-mode gate alone decides it).
    pub fn ignore_mode_off() -> Self {
        Self {
            outcome: "ignore:mode_off".into(),
            rules: Vec::new(),
            recorded_at: Utc::now().to_rfc3339(),
        }
    }

    /// An accept verdict naming its rules (assessment-derived callers only —
    /// the eval wiring never stores these).
    pub fn accept(rules: Vec<String>) -> Self {
        Self {
            outcome: "accept".into(),
            rules,
            recorded_at: Utc::now().to_rfc3339(),
        }
    }

    /// An observe verdict naming the matched rule (assessment-derived callers
    /// only — the eval wiring never stores these).
    pub fn observed(rule: String) -> Self {
        Self {
            outcome: "observed".into(),
            rules: vec![rule],
            recorded_at: Utc::now().to_rfc3339(),
        }
    }

    /// Decode the verdict stored inside a ring entry.
    pub fn decode(output: &str) -> Option<Self> {
        serde_json::from_str(output).ok()
    }

    /// The encoded form stored in the ring.
    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| self.outcome.clone())
    }
}

/// The decision-reuse ring over routing verdicts (E4). Cheap to clone; every
/// clone shares one ring.
#[derive(Clone)]
pub struct RouteReuse {
    inner: Arc<Mutex<DecisionCache>>,
    config: Arc<RouteReuseConfig>,
}

impl std::fmt::Debug for RouteReuse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouteReuse")
            .field("mode", &self.config.mode)
            .field("capacity", &self.config.capacity)
            .finish()
    }
}

impl RouteReuse {
    /// A ring with the given (clamped) configuration.
    pub fn new(config: RouteReuseConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(DecisionCache::new(config.mode, config.capacity))),
            config: Arc::new(config),
        }
    }

    /// The ring's configuration.
    pub fn config(&self) -> &RouteReuseConfig {
        &self.config
    }

    /// The ring's accounting (lookups, hits, shadow hits, served, ...).
    pub fn stats(&self) -> DecisionStats {
        self.lock().stats()
    }

    /// How many verdicts the ring currently holds.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Whether the ring holds nothing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The deterministic ring key for a routing decision: the canonical
    /// `(trigger_kind, actor_class, thread_shape)` triple with the policy
    /// version as the fingerprint (a policy change invalidates everything).
    pub fn route_key(
        &self,
        policy_version: &str,
        trigger_kind: &str,
        actor_class: &str,
        thread_shape: &str,
    ) -> DecisionKey {
        DecisionKey::derive(
            ROUTE_TOOL,
            &serde_json::json!({
                "actor_class": actor_class,
                "thread_shape": thread_shape,
                "trigger_kind": trigger_kind,
            }),
            policy_version,
        )
    }

    /// Look a verdict up. [`Lookup::Serve`] may be turned into an outcome via
    /// [`Self::served_verdict`] (which applies the TTL window).
    pub fn lookup(&self, key: &DecisionKey) -> Lookup {
        self.lock().lookup(key)
    }

    /// The served verdict for a lookup result, honoring the configured TTL.
    /// `None` for misses, shadow hits (the work still runs in shadow), off
    /// mode, and entries older than the freshness window.
    pub fn served_verdict(&self, lookup: &Lookup) -> Option<RouteVerdict> {
        self.served_verdict_at(lookup, Utc::now())
    }

    /// [`Self::served_verdict`] at an explicit instant (the TTL test seam).
    pub(crate) fn served_verdict_at(
        &self,
        lookup: &Lookup,
        now: chrono::DateTime<Utc>,
    ) -> Option<RouteVerdict> {
        match lookup {
            Lookup::Serve(decision) => {
                if let Some(ttl) = self.config.ttl_seconds {
                    if (now - decision.recorded_at).num_seconds() > ttl as i64 {
                        return None;
                    }
                }
                RouteVerdict::decode(&decision.output)
            }
            Lookup::ShadowHit(_) | Lookup::Miss => None,
        }
    }

    /// Record a verdict. Callers must only record verdicts whose inputs are
    /// fully captured by the key (see the module docs): the eval wiring
    /// inserts only pre-assessment verdicts. A no-op in `off` mode.
    pub fn record(&self, key: DecisionKey, verdict: &RouteVerdict) {
        self.lock().store(key, &verdict.encode(), false, 0);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, DecisionCache> {
        // A poisoned lock must not stop routing: recover and continue.
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

// ---------------------------------------------------------------------------
// Deterministic key-part helpers (pure functions of the trigger + gate verdict)
// ---------------------------------------------------------------------------

/// The deterministic trigger kind: who sent it and how it addressed the agent.
/// Part of the ring key; never reads content.
pub fn trigger_kind(trigger: &Trigger) -> String {
    format!(
        "{}:{}",
        if trigger.is_bot { "bot" } else { "person" },
        if trigger.addresses_agent {
            "mention"
        } else {
            "unaddressed"
        }
    )
}

/// The normalized actor class from the gate's admission verdict: why the
/// trigger was admitted, reduced to the stable row name. Part of the ring key.
pub fn actor_class(admission: &Admission) -> String {
    match admission {
        Admission::Explicit { basis } => format!("explicit:{}", basis_name(basis)),
        Admission::Inferred { basis, .. } => format!("inferred:{}", basis_name(basis)),
        Admission::NotAdmitted { .. } => "not_admitted".into(),
    }
}

fn basis_name(basis: &crate::gate::Basis) -> String {
    match basis {
        crate::gate::Basis::Addressed => "addressed".into(),
        crate::gate::Basis::FollowUp => "follow_up".into(),
        crate::gate::Basis::Admission { row } => format!(
            "admission:{}",
            match row {
                crate::gate::AdmissionRow::ListedUnaddressed => "listed_unaddressed",
                crate::gate::AdmissionRow::UnlistedAddressed => "unlisted_addressed",
                crate::gate::AdmissionRow::UnlistedUnaddressed => "unlisted_unaddressed",
            }
        ),
        crate::gate::Basis::Bot => "bot".into(),
    }
}

/// The deterministic thread shape: the payload's *structural* fingerprint —
/// its top-level key names and the JSON kind of each value (sorted by key, so
/// the shape is independent of the map's iteration order), canonically
/// rendered with the phoenix-decisions canonicalizer. Deliberately NOT the
/// content: two different comments of the same shape share a key, which is
/// exactly why assessment-derived verdicts (which read content) must never be
/// cached under it.
pub fn thread_shape(trigger: &Trigger) -> String {
    let shape = match &trigger.payload {
        serde_json::Value::Object(map) => {
            let mut parts: Vec<(&String, &serde_json::Value)> = map.iter().collect();
            parts.sort_by(|a, b| a.0.cmp(b.0));
            serde_json::json!({
                "keys": parts.iter().map(|(key, _)| (*key).clone()).collect::<Vec<_>>(),
                "kinds": parts.iter().map(|(_, value)| json_kind(value)).collect::<Vec<_>>(),
            })
        }
        other => serde_json::json!({ "kinds": [json_kind(other)] }),
    };
    phoenix_decisions::canonicalize(&shape)
}

fn json_kind(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn trigger() -> Trigger {
        Trigger {
            id: crate::ids::key(&["trigger", "github", "evt:reuse"]),
            thread_id: "thread-1".into(),
            external_event_id: "evt:reuse".into(),
            sender_id: "bob".into(),
            sender_name: "bob".into(),
            is_bot: false,
            addresses_agent: true,
            payload: serde_json::json!({ "comment": "first content" }),
            payload_hash: "hash".into(),
            received_at: Utc::now(),
        }
    }

    fn inferred() -> Admission {
        Admission::Inferred {
            basis: crate::gate::Basis::Admission {
                row: crate::gate::AdmissionRow::UnlistedAddressed,
            },
            rules: Vec::new(),
        }
    }

    #[test]
    fn key_parts_are_deterministic_and_content_free() {
        let t = trigger();
        assert_eq!(trigger_kind(&t), "person:mention");
        assert_eq!(trigger_kind(&t), trigger_kind(&t));
        assert_eq!(
            actor_class(&inferred()),
            "inferred:admission:unlisted_addressed"
        );

        // The shape does not change with content, only with structure.
        let mut different_content = trigger();
        different_content.payload = serde_json::json!({ "comment": "entirely other words" });
        assert_eq!(thread_shape(&t), thread_shape(&different_content));
        let mut different_shape = trigger();
        different_shape.payload = serde_json::json!({ "comment": "x", "extra": 1 });
        assert_ne!(thread_shape(&t), thread_shape(&different_shape));

        // Key order in the payload object does not matter.
        assert_eq!(
            thread_shape(&Trigger {
                payload: serde_json::json!({ "z": 1, "a": 2 }),
                ..trigger()
            }),
            thread_shape(&Trigger {
                payload: serde_json::json!({ "a": 2, "z": 1 }),
                ..trigger()
            }),
        );

        // Bot and addressing change the kind, the basis changes the class.
        assert_eq!(
            trigger_kind(&Trigger {
                is_bot: true,
                ..trigger()
            }),
            "bot:mention"
        );
        assert_eq!(
            actor_class(&Admission::Explicit {
                basis: crate::gate::Basis::Addressed
            }),
            "explicit:addressed"
        );
    }

    #[test]
    fn hit_miss_and_mode_semantics() {
        let ring = RouteReuse::new(RouteReuseConfig {
            mode: DecisionMode::Live,
            ..RouteReuseConfig::default()
        });
        let t = trigger();
        let key = ring.route_key(
            "v1",
            &trigger_kind(&t),
            &actor_class(&inferred()),
            &thread_shape(&t),
        );

        // Miss: nothing stored yet.
        assert!(matches!(ring.lookup(&key), Lookup::Miss));
        assert!(ring.is_empty());

        // Store, then hit: live mode serves the verdict.
        ring.record(key.clone(), &RouteVerdict::ignore_mode_off());
        assert_eq!(ring.len(), 1);
        let served = ring
            .served_verdict(&ring.lookup(&key))
            .expect("live mode serves");
        assert_eq!(served.outcome, "ignore:mode_off");

        // Off mode: nothing is recorded and nothing is served.
        let off = RouteReuse::new(RouteReuseConfig {
            mode: DecisionMode::Off,
            ..RouteReuseConfig::default()
        });
        off.record(key.clone(), &RouteVerdict::ignore_mode_off());
        assert!(off.is_empty(), "off records nothing");
        assert!(matches!(off.lookup(&key), Lookup::Miss));
    }

    #[test]
    fn shadow_mode_counts_without_serving() {
        let ring = RouteReuse::new(RouteReuseConfig {
            mode: DecisionMode::Shadow,
            ..RouteReuseConfig::default()
        });
        let t = trigger();
        let key = ring.route_key("v1", &trigger_kind(&t), "actor", "shape");
        ring.record(key.clone(), &RouteVerdict::ignore_mode_off());
        assert!(
            ring.served_verdict(&ring.lookup(&key)).is_none(),
            "shadow never serves; the work still runs"
        );
        let stats = ring.stats();
        assert_eq!(stats.shadow_hits, 1, "the hit is counted for the panel");
        assert_eq!(stats.served, 0);
    }

    #[test]
    fn capacity_eviction_drops_the_oldest() {
        let ring = RouteReuse::new(RouteReuseConfig {
            capacity: 2,
            mode: DecisionMode::Live,
            ..RouteReuseConfig::default()
        });
        let mk = |n: &str| ring.route_key("v1", n, "actor", "shape");
        let a = mk("a");
        let b = mk("b");
        let c = mk("c");
        ring.record(a.clone(), &RouteVerdict::ignore_mode_off());
        ring.record(b.clone(), &RouteVerdict::ignore_mode_off());
        assert_eq!(ring.len(), 2);
        ring.record(c.clone(), &RouteVerdict::ignore_mode_off());
        assert_eq!(ring.len(), 2, "capacity is bounded");
        assert!(
            ring.served_verdict(&ring.lookup(&a)).is_none(),
            "the least recently used verdict was evicted"
        );
        assert!(ring.served_verdict(&ring.lookup(&c)).is_some());
    }

    #[test]
    fn ttl_expires_a_stale_verdict() {
        let ring = RouteReuse::new(RouteReuseConfig {
            mode: DecisionMode::Live,
            ttl_seconds: Some(60),
            ..RouteReuseConfig::default()
        });
        let t = trigger();
        let key = ring.route_key("v1", &trigger_kind(&t), "actor", "shape");
        ring.record(key.clone(), &RouteVerdict::ignore_mode_off());
        let lookup = ring.lookup(&key);
        // The entry was recorded "now"; instants are relative to that.
        let fresh = Utc::now();
        let stale = Utc::now() + chrono::Duration::seconds(3_600);

        // Within the 60-second window the verdict serves; past it, it does not.
        assert!(ring.served_verdict_at(&lookup, fresh).is_some());
        assert!(
            ring.served_verdict_at(&lookup, stale).is_none(),
            "a verdict older than the freshness window is a miss"
        );

        // A longer window keeps it fresh.
        let long = RouteReuse::new(RouteReuseConfig {
            mode: DecisionMode::Live,
            ttl_seconds: Some(86_400),
            ..RouteReuseConfig::default()
        });
        long.record(key.clone(), &RouteVerdict::ignore_mode_off());
        assert!(long.served_verdict_at(&long.lookup(&key), stale).is_some());
    }

    #[test]
    fn verdicts_roundtrip_through_the_ring_encoding() {
        let verdict = RouteVerdict::accept(vec!["ci-fix".into()]);
        let decoded = RouteVerdict::decode(&verdict.encode()).expect("decodes");
        assert_eq!(decoded, verdict);
        assert_eq!(decoded.outcome, "accept");
        assert_eq!(decoded.rules, vec!["ci-fix".to_string()]);
        assert_eq!(
            RouteVerdict::decode("not json").is_none(),
            true,
            "garbage never decodes into a verdict"
        );
    }

    #[test]
    fn config_defaults_are_the_cautious_ones() {
        let config = RouteReuseConfig::default();
        assert_eq!(config.capacity, 512, "the plan's ring capacity");
        assert_eq!(config.mode, DecisionMode::Shadow, "shadow first");
        assert_eq!(config.ttl_seconds, None, "policy invalidation only");

        // serde defaults keep existing configs readable.
        let parsed: RouteReuseConfig = serde_json::from_str("{}").expect("parses");
        assert_eq!(parsed, config);
        let parsed: RouteReuseConfig =
            serde_json::from_str(r#"{"capacity": 8, "mode": "live", "ttl_seconds": 300}"#)
                .expect("parses");
        assert_eq!(parsed.capacity, 8);
        assert_eq!(parsed.mode, DecisionMode::Live);
        assert_eq!(parsed.ttl_seconds, Some(300));
    }

    #[test]
    fn the_policy_version_is_the_fingerprint() {
        let ring = RouteReuse::new(RouteReuseConfig::default());
        let t = trigger();
        let key_v1 = ring.route_key(
            "policy-v1",
            &trigger_kind(&t),
            &actor_class(&inferred()),
            &thread_shape(&t),
        );
        let key_v2 = ring.route_key(
            "policy-v2",
            &trigger_kind(&t),
            &actor_class(&inferred()),
            &thread_shape(&t),
        );
        assert_ne!(key_v1.digest, key_v2.digest, "a policy bump invalidates");
        assert_eq!(
            ring.route_key(
                "policy-v1",
                &trigger_kind(&t),
                &actor_class(&inferred()),
                &thread_shape(&t)
            )
            .digest,
            key_v1.digest,
            "same inputs, same key"
        );
    }
}
