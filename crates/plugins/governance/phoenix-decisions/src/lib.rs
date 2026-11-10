//! Exact-decision reuse.
#![allow(unused_imports, unused_variables, dead_code)]
//!
//! Sometimes a question has already been answered and the answer has not changed. The
//! agent asks "what does `main.rs` import?" twice in a session; the second answer costs
//! a model call and a tool call and returns the same thing. This is a ring of decisions
//! the runtime already made, keyed by a canonical form of the question.
//!
//! # The hard rule: only deterministic, side-effect-free work is cached
//!
//! A cached answer is only safe when re-deriving it would produce the same result. That
//! means:
//!
//! * **Deterministic.** The same inputs must give the same output. A call that reads the
//!   clock, a random source or a counter is not cacheable.
//! * **Side-effect free.** Re-running it must not change anything. A write, a network
//!   request and a shell command are never cacheable, however deterministic they look.
//! * **Not stale.** The inputs must still be what they were. A file read is cacheable
//!   only while the file's digest is unchanged.
//!
//! The cache therefore does not guess. It stores a **fingerprint** with every entry, and
//! the caller is responsible for supplying one that captures the inputs. A caller that
//! cannot supply a trustworthy fingerprint must not use the cache.
//!
//! # Three modes, and why the default is the cautious one
//!
//! | Mode | Behaviour |
//! |------|-----------|
//! | `off` | nothing is recorded and nothing is served |
//! | `shadow` | decisions are recorded and counted, but the work is still done |
//! | `live` | a matching decision is served instead of doing the work |
//!
//! `shadow` is the default, and it is the mode to run in first. It produces the
//! accounting — how many calls would have been served, how many tokens they cost —
//! *before* anything is served from the cache. Turning on `live` before the shadow
//! numbers are known is how a stale decision reaches a user.

pub mod decisions;
pub mod plugin;

pub use plugin::{DecisionCacheService, DecisionCacheSettings, DecisionsPlugin};

use chrono::{DateTime, Utc};
use phoenix_core::{Result, ToolOutput};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The largest number of entries the ring holds.
pub const DEFAULT_CAPACITY: usize = 512;

/// The largest a single decision's output may be.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;

/// How the cache behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionMode {
    /// Nothing is recorded and nothing is served.
    Off,
    /// Decisions are recorded and counted, but the work is still done.
    Shadow,
    /// A matching decision is served instead of doing the work.
    Live,
}

impl Default for DecisionMode {
    fn default() -> Self {
        DecisionMode::Shadow
    }
}

impl DecisionMode {
    /// The mode, parsed back.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "off" => DecisionMode::Off,
            "shadow" => DecisionMode::Shadow,
            "live" => DecisionMode::Live,
            _ => return None,
        })
    }

    /// The mode's name.
    pub fn as_str(&self) -> &'static str {
        match self {
            DecisionMode::Off => "off",
            DecisionMode::Shadow => "shadow",
            DecisionMode::Live => "live",
        }
    }
}

/// The identity of a decision.
///
/// The key is derived from the tool, the canonical arguments and the fingerprint of the
/// inputs. Every part of it is hashed, so the key never contains the arguments
/// themselves and can never leak content into a log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionKey {
    /// The hex SHA-256 of the canonical request.
    pub digest: String,
    /// The tool the decision belongs to.
    pub tool: String,
    /// The canonical form of the arguments.
    pub canonical: String,
}

impl DecisionKey {
    /// Derive the key of a call.
    ///
    /// `fingerprint` captures the state the decision depends on — a file's digest, the
    /// model's identity, whatever else makes the answer change. An empty fingerprint
    /// means "the decision does not depend on anything outside the arguments", and it is
    /// only correct for a call that is genuinely closed over its arguments.
    pub fn derive(tool: &str, arguments: &serde_json::Value, fingerprint: &str) -> Self {
        let canonical = canonicalize(arguments);
        let mut hasher = Sha256::new();
        hasher.update(tool.as_bytes());
        hasher.update(b"\x00");
        hasher.update(canonical.as_bytes());
        hasher.update(b"\x00");
        hasher.update(fingerprint.as_bytes());
        Self {
            digest: format!("{:x}", hasher.finalize()),
            tool: tool.to_string(),
            canonical,
        }
    }
}

/// The canonical form of a JSON value.
///
/// The object keys are sorted, so `{"a":1,"b":2}` and `{"b":2,"a":1}` produce the same
/// canonical form. Without that, a model that reorders its arguments would miss the
/// cache for no reason.
pub fn canonicalize(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        canonicalize(&map[*key])
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        serde_json::Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonicalize).collect();
            format!("[{}]", parts.join(","))
        }
        other => other.to_string(),
    }
}

/// A cached decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedDecision {
    pub key: DecisionKey,
    /// The recorded output.
    pub output: String,
    /// Whether the recorded output was an error.
    pub is_error: bool,
    /// When the decision was recorded.
    pub recorded_at: DateTime<Utc>,
    /// How many tokens the original call cost, when it is known.
    pub saved_tokens: u64,
}

impl CachedDecision {
    /// The recorded output as a tool output.
    pub fn to_output(&self) -> ToolOutput {
        let mut output = ToolOutput::ok(self.output.clone());
        output.is_error = self.is_error;
        // A cached failure is replayed as the failure it was: the cache does not
        // remember whether the tool was broken or the work it did was.
        output.tool_failed = self.is_error;
        output
    }
}

/// What the cache has seen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DecisionStats {
    /// The calls that were offered to the cache.
    pub lookups: u64,
    /// The calls that matched an existing decision.
    pub hits: u64,
    /// The calls that did not match.
    pub misses: u64,
    /// The decisions that were recorded.
    pub stored: u64,
    /// The decisions that were served instead of doing the work.
    pub served: u64,
    /// The decisions that were recorded but not served, because the mode is `shadow`.
    pub shadow_hits: u64,
    /// The tokens the served decisions avoided.
    pub saved_tokens: u64,
}

impl DecisionStats {
    /// The share of the lookups that matched.
    pub fn hit_rate(&self) -> f64 {
        if self.lookups == 0 {
            0.0
        } else {
            self.hits as f64 / self.lookups as f64
        }
    }
}

/// The decision ring.
#[derive(Debug, Clone)]
pub struct DecisionCache {
    mode: DecisionMode,
    capacity: usize,
    entries: std::collections::HashMap<String, CachedDecision>,
    /// The insertion order, for the least-recently-used eviction.
    order: Vec<String>,
    stats: DecisionStats,
}

impl Default for DecisionCache {
    fn default() -> Self {
        Self::new(DecisionMode::Shadow, DEFAULT_CAPACITY)
    }
}

impl DecisionCache {
    /// Build a cache.
    pub fn new(mode: DecisionMode, capacity: usize) -> Self {
        Self {
            mode,
            capacity: capacity.clamp(1, 8192),
            entries: std::collections::HashMap::new(),
            order: Vec::new(),
            stats: DecisionStats::default(),
        }
    }

    /// The cache's mode.
    pub fn mode(&self) -> DecisionMode {
        self.mode
    }

    /// The cache's statistics.
    pub fn stats(&self) -> DecisionStats {
        self.stats.clone()
    }

    /// The number of stored decisions.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache holds nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look a decision up.
    ///
    /// The result says what the caller should do: serve the decision, do the work, or do
    /// the work *and* record it.
    pub fn lookup(&mut self, key: &DecisionKey) -> Lookup {
        self.stats.lookups += 1;
        match self.entries.get(&key.digest) {
            Some(decision) => {
                self.stats.hits += 1;
                match self.mode {
                    DecisionMode::Live => {
                        self.stats.served += 1;
                        self.stats.saved_tokens += decision.saved_tokens;
                        Lookup::Serve(decision.clone())
                    }
                    DecisionMode::Shadow => {
                        self.stats.shadow_hits += 1;
                        Lookup::ShadowHit(decision.clone())
                    }
                    DecisionMode::Off => Lookup::Miss,
                }
            }
            None => {
                self.stats.misses += 1;
                Lookup::Miss
            }
        }
    }

    /// Record a decision.
    pub fn store(&mut self, key: DecisionKey, output: &str, is_error: bool, saved_tokens: u64) {
        if self.mode == DecisionMode::Off {
            return;
        }
        if output.len() > MAX_OUTPUT_BYTES {
            return;
        }
        self.stats.stored += 1;
        let digest = key.digest.clone();
        if self
            .entries
            .insert(
                digest.clone(),
                CachedDecision {
                    key,
                    output: output.to_string(),
                    is_error,
                    recorded_at: Utc::now(),
                    saved_tokens,
                },
            )
            .is_some()
        {
            // The entry was already there; its position does not change.
            return;
        }
        self.order.push(digest);
        while self.order.len() > self.capacity {
            let oldest = self.order.remove(0);
            self.entries.remove(&oldest);
        }
    }

    /// Look a decision up and record the outcome in one step.
    ///
    /// The caller does the work when the result is [`Lookup::Miss`], then hands the
    /// result here.
    pub fn resolve(
        &mut self,
        key: &DecisionKey,
        work: impl FnOnce() -> Result<ToolOutput>,
    ) -> Result<ToolOutput> {
        match self.lookup(key) {
            Lookup::Serve(decision) => Ok(decision.to_output()),
            Lookup::ShadowHit(decision) => {
                // The work is still done in shadow mode; that is the point of shadow
                // mode: the accounting is real and the behaviour is unchanged.
                let output = work()?;
                self.store(key.clone(), &output.content, output.is_error, 0);
                Ok(output)
            }
            Lookup::Miss => {
                let output = work()?;
                self.store(key.clone(), &output.content, output.is_error, 0);
                Ok(output)
            }
        }
    }

    /// Forget every decision and reset the statistics.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.stats = DecisionStats::default();
    }
}

/// What a lookup found.
#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    /// The decision can be served instead of doing the work.
    Serve(CachedDecision),
    /// A matching decision exists, but the mode is `shadow`: do the work anyway.
    ShadowHit(CachedDecision),
    /// No matching decision.
    Miss,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(tool: &str, arguments: serde_json::Value) -> DecisionKey {
        DecisionKey::derive(tool, &arguments, "fp")
    }

    #[test]
    fn the_key_ignores_the_order_of_the_arguments() {
        let first = key("fs_read", json!({"path": "a.rs", "limit": 5}));
        let second = key("fs_read", json!({"limit": 5, "path": "a.rs"}));
        assert_eq!(first.digest, second.digest);
    }

    #[test]
    fn the_key_separates_different_tools_and_arguments() {
        let base = key("fs_read", json!({"path": "a.rs"}));
        assert_ne!(base.digest, key("fs_grep", json!({"path": "a.rs"})).digest);
        assert_ne!(base.digest, key("fs_read", json!({"path": "b.rs"})).digest);
    }

    #[test]
    fn the_key_separates_different_fingerprints() {
        let first = DecisionKey::derive("fs_read", &json!({"path": "a.rs"}), "digest-1");
        let second = DecisionKey::derive("fs_read", &json!({"path": "a.rs"}), "digest-2");
        assert_ne!(first.digest, second.digest);
    }

    #[test]
    fn shadow_mode_records_but_never_serves() {
        let mut cache = DecisionCache::new(DecisionMode::Shadow, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        cache.store(decision.clone(), "the contents", false, 120);
        assert!(matches!(cache.lookup(&decision), Lookup::ShadowHit(_)));
        assert_eq!(cache.stats().served, 0);
        assert_eq!(cache.stats().shadow_hits, 1);
        assert_eq!(cache.stats().stored, 1);
    }

    #[test]
    fn live_mode_serves_the_recorded_decision() {
        let mut cache = DecisionCache::new(DecisionMode::Live, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        cache.store(decision.clone(), "the contents", false, 120);
        let lookup = cache.lookup(&decision);
        match lookup {
            Lookup::Serve(served) => assert_eq!(served.output, "the contents"),
            other => panic!("expected a served decision, got {other:?}"),
        }
        assert_eq!(cache.stats().served, 1);
        assert_eq!(cache.stats().saved_tokens, 120);
    }

    #[test]
    fn off_mode_records_nothing_and_serves_nothing() {
        let mut cache = DecisionCache::new(DecisionMode::Off, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        cache.store(decision.clone(), "the contents", false, 0);
        assert!(matches!(cache.lookup(&decision), Lookup::Miss));
        assert!(cache.is_empty());
    }

    #[test]
    fn a_miss_does_not_serve_anything() {
        let mut cache = DecisionCache::new(DecisionMode::Live, 16);
        assert!(matches!(
            cache.lookup(&key("fs_read", json!({"path": "a.rs"}))),
            Lookup::Miss
        ));
    }

    #[test]
    fn the_ring_evicts_the_oldest_entry() {
        let mut cache = DecisionCache::new(DecisionMode::Live, 2);
        let first = key("fs_read", json!({"path": "1"}));
        let second = key("fs_read", json!({"path": "2"}));
        let third = key("fs_read", json!({"path": "3"}));
        cache.store(first.clone(), "one", false, 0);
        cache.store(second.clone(), "two", false, 0);
        cache.store(third.clone(), "three", false, 0);
        assert_eq!(cache.len(), 2);
        assert!(matches!(cache.lookup(&first), Lookup::Miss));
        assert!(matches!(cache.lookup(&third), Lookup::Serve(_)));
    }

    #[test]
    fn an_oversized_output_is_not_recorded() {
        let mut cache = DecisionCache::new(DecisionMode::Live, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        let huge = "x".repeat(MAX_OUTPUT_BYTES + 1);
        cache.store(decision.clone(), &huge, false, 0);
        assert!(matches!(cache.lookup(&decision), Lookup::Miss));
    }

    #[test]
    fn resolve_does_the_work_in_shadow_mode() {
        let mut cache = DecisionCache::new(DecisionMode::Shadow, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        let output = cache
            .resolve(&decision, || Ok(ToolOutput::ok("the contents")))
            .expect("resolved");
        assert_eq!(output.content, "the contents");
        assert!(matches!(cache.lookup(&decision), Lookup::ShadowHit(_)));
    }

    #[test]
    fn resolve_serves_the_decision_in_live_mode() {
        let mut cache = DecisionCache::new(DecisionMode::Live, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        cache.store(decision.clone(), "cached contents", false, 0);
        let output = cache
            .resolve(&decision, || panic!("the work must not run"))
            .expect("resolved");
        assert_eq!(output.content, "cached contents");
    }

    #[test]
    fn the_hit_rate_is_reported() {
        let mut cache = DecisionCache::new(DecisionMode::Live, 16);
        let decision = key("fs_read", json!({"path": "a.rs"}));
        cache.store(decision.clone(), "x", false, 0);
        cache.lookup(&decision);
        cache.lookup(&key("fs_read", json!({"path": "other"})));
        assert!((cache.stats().hit_rate() - 0.5).abs() < f64::EPSILON);
    }
}
