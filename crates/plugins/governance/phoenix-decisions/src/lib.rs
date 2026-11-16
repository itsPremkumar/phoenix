#![allow(unused_imports, unused_variables, dead_code)]

pub mod decisions;
pub mod plugin;

pub use plugin::{DecisionCacheService, DecisionCacheSettings, DecisionsPlugin};

use chrono::{DateTime, Utc};
use phoenix_core::{Result, ToolOutput};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const DEFAULT_CAPACITY: usize = 512;

pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionMode {
    Off,
    Shadow,
    Live,
}

impl Default for DecisionMode {
    fn default() -> Self {
        DecisionMode::Shadow
    }
}

impl DecisionMode {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "off" => DecisionMode::Off,
            "shadow" => DecisionMode::Shadow,
            "live" => DecisionMode::Live,
            _ => return None,
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            DecisionMode::Off => "off",
            DecisionMode::Shadow => "shadow",
            DecisionMode::Live => "live",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionKey {
    pub digest: String,
    pub tool: String,
    pub canonical: String,
}

impl DecisionKey {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedDecision {
    pub key: DecisionKey,
    pub output: String,
    pub is_error: bool,
    pub recorded_at: DateTime<Utc>,
    pub saved_tokens: u64,
}

impl CachedDecision {
    pub fn to_output(&self) -> ToolOutput {
        let mut output = ToolOutput::ok(self.output.clone());
        output.is_error = self.is_error;
        output.tool_failed = self.is_error;
        output
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DecisionStats {
    pub lookups: u64,
    pub hits: u64,
    pub misses: u64,
    pub stored: u64,
    pub served: u64,
    pub shadow_hits: u64,
    pub saved_tokens: u64,
}

impl DecisionStats {
    pub fn hit_rate(&self) -> f64 {
        if self.lookups == 0 {
            0.0
        } else {
            self.hits as f64 / self.lookups as f64
        }
    }
}

#[derive(Debug, Clone)]
pub struct DecisionCache {
    mode: DecisionMode,
    capacity: usize,
    entries: std::collections::HashMap<String, CachedDecision>,
    order: Vec<String>,
    stats: DecisionStats,
}

impl Default for DecisionCache {
    fn default() -> Self {
        Self::new(DecisionMode::Shadow, DEFAULT_CAPACITY)
    }
}

impl DecisionCache {
    pub fn new(mode: DecisionMode, capacity: usize) -> Self {
        Self {
            mode,
            capacity: capacity.clamp(1, 8192),
            entries: std::collections::HashMap::new(),
            order: Vec::new(),
            stats: DecisionStats::default(),
        }
    }

    pub fn mode(&self) -> DecisionMode {
        self.mode
    }

    pub fn stats(&self) -> DecisionStats {
        self.stats.clone()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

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
            return;
        }
        self.order.push(digest);
        while self.order.len() > self.capacity {
            let oldest = self.order.remove(0);
            self.entries.remove(&oldest);
        }
    }

    pub fn resolve(
        &mut self,
        key: &DecisionKey,
        work: impl FnOnce() -> Result<ToolOutput>,
    ) -> Result<ToolOutput> {
        match self.lookup(key) {
            Lookup::Serve(decision) => Ok(decision.to_output()),
            Lookup::ShadowHit(decision) => {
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

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.stats = DecisionStats::default();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    Serve(CachedDecision),
    ShadowHit(CachedDecision),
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
