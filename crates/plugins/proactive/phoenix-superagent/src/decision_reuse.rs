use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

use phoenix_decisions::{DecisionCache, DecisionKey, DecisionMode, DecisionStats, Lookup};

use crate::domain::model::Trigger;
use crate::gate::Admission;

pub const ROUTE_TOOL: &str = "superagent_route";

pub const DEFAULT_ROUTE_CAPACITY: usize = phoenix_decisions::DEFAULT_CAPACITY;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteReuseConfig {
    #[serde(default = "default_capacity")]
    pub capacity: usize,
    #[serde(default)]
    pub mode: DecisionMode,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteVerdict {
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub rules: Vec<String>,
    #[serde(default)]
    pub recorded_at: String,
}

impl RouteVerdict {
    pub fn ignore_mode_off() -> Self {
        Self {
            outcome: "ignore:mode_off".into(),
            rules: Vec::new(),
            recorded_at: Utc::now().to_rfc3339(),
        }
    }

    pub fn accept(rules: Vec<String>) -> Self {
        Self {
            outcome: "accept".into(),
            rules,
            recorded_at: Utc::now().to_rfc3339(),
        }
    }

    pub fn observed(rule: String) -> Self {
        Self {
            outcome: "observed".into(),
            rules: vec![rule],
            recorded_at: Utc::now().to_rfc3339(),
        }
    }

    pub fn decode(output: &str) -> Option<Self> {
        serde_json::from_str(output).ok()
    }

    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| self.outcome.clone())
    }
}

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
    pub fn new(config: RouteReuseConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(DecisionCache::new(config.mode, config.capacity))),
            config: Arc::new(config),
        }
    }

    pub fn config(&self) -> &RouteReuseConfig {
        &self.config
    }

    pub fn stats(&self) -> DecisionStats {
        self.lock().stats()
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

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

    pub fn lookup(&self, key: &DecisionKey) -> Lookup {
        self.lock().lookup(key)
    }

    pub fn served_verdict(&self, lookup: &Lookup) -> Option<RouteVerdict> {
        self.served_verdict_at(lookup, Utc::now())
    }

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

    pub fn record(&self, key: DecisionKey, verdict: &RouteVerdict) {
        self.lock().store(key, &verdict.encode(), false, 0);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, DecisionCache> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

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

        let mut different_content = trigger();
        different_content.payload = serde_json::json!({ "comment": "entirely other words" });
        assert_eq!(thread_shape(&t), thread_shape(&different_content));
        let mut different_shape = trigger();
        different_shape.payload = serde_json::json!({ "comment": "x", "extra": 1 });
        assert_ne!(thread_shape(&t), thread_shape(&different_shape));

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

        assert!(matches!(ring.lookup(&key), Lookup::Miss));
        assert!(ring.is_empty());

        ring.record(key.clone(), &RouteVerdict::ignore_mode_off());
        assert_eq!(ring.len(), 1);
        let served = ring
            .served_verdict(&ring.lookup(&key))
            .expect("live mode serves");
        assert_eq!(served.outcome, "ignore:mode_off");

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
        let fresh = Utc::now();
        let stale = Utc::now() + chrono::Duration::seconds(3_600);

        assert!(ring.served_verdict_at(&lookup, fresh).is_some());
        assert!(
            ring.served_verdict_at(&lookup, stale).is_none(),
            "a verdict older than the freshness window is a miss"
        );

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
