//! Unified SurrealDB 4.0 repositories for skills (`skill_doc`), souls (`soul_doc`),
//! prompt input history (`prompt_history`), and operator preferences (`operator_pref`).

use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use surrealdb::types::SurrealValue;

use crate::{engine::value, SurrealEngine};

/// One durable skill document stored in `skill_doc`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq)]
pub struct SkillDocRecord {
    pub owner_id: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub body_md: String,
    pub tier: String,
    #[serde(default = "default_version")]
    pub active_version: i64,
    #[serde(default)]
    pub source_hash: String,
    #[serde(default)]
    pub embedding: Option<Vec<f32>>,
}

/// One durable soul or user-persona document stored in `soul_doc`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq, Eq)]
pub struct SoulDocRecord {
    pub owner_id: String,
    pub kind: String,
    pub scope_id: String,
    pub body_md: String,
    #[serde(default = "default_version")]
    pub version: i64,
}

/// One prompt input history entry stored in `prompt_history`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq, Eq)]
pub struct PromptHistoryRecord {
    pub owner_id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    pub text: String,
}

/// One operator preference document stored in `operator_pref`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq)]
pub struct OperatorPrefRecord {
    pub owner_id: String,
    pub namespace: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

/// One read/seen cursor stored in `read_cursor`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq, Eq)]
pub struct ReadCursorRecord {
    pub owner_id: String,
    pub channel: String,
    pub scope_id: String,
    pub seen_at: String,
}

/// One kernel plugin state record stored in `plugin_state`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq, Eq)]
pub struct PluginStateRecord {
    pub owner_id: String,
    pub plugin_id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub config_json: Option<String>,
}

/// Prompt or collaboration mode template stored in `prompt_template`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq, Eq)]
pub struct PromptTemplateRecord {
    pub owner_id: String,
    pub kind: String,
    pub name: String,
    pub body_md: String,
}

/// Recipe document stored in `recipe_doc` with BM25 search.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq, Eq)]
pub struct RecipeDocRecord {
    pub owner_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub prompt: String,
    #[serde(default)]
    pub params_json: Option<String>,
}

/// Learning ledger/curator/artifact record stored in `learning_entry`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq, Eq)]
pub struct LearningEntryRecord {
    pub owner_id: String,
    pub entry_id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub metadata_json: Option<String>,
}

/// Generic JSON-backed runtime state row for roaming nodes, workflow gates, or lane state.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue, PartialEq, Eq)]
pub struct KeyedJsonRecord {
    pub key: String,
    pub payload_json: String,
}

fn default_true() -> bool {
    true
}

fn default_version() -> i64 {
    1
}

/// Compute a deterministic SHA-256 hex digest for skill content deduplication.
pub fn content_hash(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

/// Compute a deterministic 384-d L2-normalized feature-hashing embedding for DISKANN hybrid search.
pub fn deterministic_embedding_384(text: &str) -> Vec<f32> {
    let mut vec = vec![0.0_f32; 384];
    for token in text.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()) {
        let lower = token.to_ascii_lowercase();
        let digest = Sha256::digest(lower.as_bytes());
        let bucket = u16::from_le_bytes([digest[0], digest[1]]) as usize % 384;
        let sign = if digest[2] & 1 == 0 { 1.0_f32 } else { -1.0_f32 };
        vec[bucket] += sign;
    }
    let norm: f32 = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        for v in &mut vec {
            *v /= norm;
        }
    }
    vec
}

/// Typed SurrealDB repository for unified disk-to-SurrealDB domain tables.
#[derive(Clone)]
pub struct SurrealUnificationRepository {
    engine: SurrealEngine,
}

impl SurrealUnificationRepository {
    /// Construct a repository backed by `engine`.
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    /// Borrow the underlying SurrealDB engine.
    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    /// Upsert a skill document, incrementing `active_version` when `source_hash` changes.
    pub async fn upsert_skill_doc(
        &self,
        owner_id: &str,
        slug: &str,
        name: &str,
        description: &str,
        body_md: &str,
        tier: &str,
        embedding: Option<Vec<f32>>,
    ) -> Result<SkillDocRecord> {
        let hash = content_hash(body_md);
        let computed_embedding = embedding.unwrap_or_else(|| {
            deterministic_embedding_384(&format!("{name}\n{description}\n{body_md}"))
        });
        let existing = self.get_skill_doc(owner_id, slug).await?;
        let next_version = match existing {
            Some(ref row) if row.source_hash == hash => row.active_version,
            Some(ref row) => row.active_version + 1,
            None => 1,
        };
        let mut resp = self
            .engine
            .db()
            .query(
                "UPSERT skill_doc SET \
                 owner_id = $owner_id, slug = $slug, name = $name, \
                 description = $description, body_md = $body_md, tier = $tier, \
                 active_version = $version, source_hash = $hash, \
                 embedding = $embedding, updated_at = time::now() \
                 WHERE owner_id = $owner_id AND slug = $slug \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("slug", value(slug)))
            .bind(("name", value(name)))
            .bind(("description", value(description)))
            .bind(("body_md", value(body_md)))
            .bind(("tier", value(tier)))
            .bind(("version", value(next_version)))
            .bind(("hash", value(hash)))
            .bind(("embedding", value(Some(computed_embedding))))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<SkillDocRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("upsert_skill_doc returned no row".into()))
    }

    /// Fetch one skill document by `(owner_id, slug)`.
    pub async fn get_skill_doc(
        &self,
        owner_id: &str,
        slug: &str,
    ) -> Result<Option<SkillDocRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, slug, name, description, body_md, tier, \
                 active_version, source_hash, embedding \
                 FROM skill_doc WHERE owner_id = $owner_id AND slug = $slug LIMIT 1;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("slug", value(slug)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<SkillDocRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(rows.into_iter().next())
    }

    /// Search skill documents using SurrealDB `FULLTEXT BM25` (`@0@`).
    pub async fn search_skills_bm25(
        &self,
        owner_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SkillDocRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, slug, name, description, body_md, tier, \
                 active_version, source_hash, embedding, search::score(0) AS score \
                 FROM skill_doc \
                 WHERE owner_id = $owner_id AND (name @0@ $q OR description @0@ $q OR body_md @0@ $q) \
                 ORDER BY score DESC LIMIT $limit;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("q", value(query)))
            .bind(("limit", value(limit as i64)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Hybrid BM25 + DISKANN cosine vector search over `skill_doc`.
    pub async fn search_skills_hybrid(
        &self,
        owner_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SkillDocRecord>> {
        let q_vec = deterministic_embedding_384(query);
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, slug, name, description, body_md, tier, \
                 active_version, source_hash, embedding, \
                 ((IF name @1@ $q THEN search::score(1) * 3.0 ELSE 0.0 END) + \
                  (IF description @2@ $q THEN search::score(2) * 2.0 ELSE 0.0 END) + \
                  (IF body_md @3@ $q THEN search::score(3) ELSE 0.0 END) + \
                  (IF embedding != NONE THEN vector::similarity::cosine(embedding, $q_vec) * 2.0 ELSE 0.0 END)) AS _hybrid \
                 FROM skill_doc \
                 WHERE owner_id = $owner_id \
                   AND (name @1@ $q OR description @2@ $q OR body_md @3@ $q OR embedding <|5,40|> $q_vec) \
                 ORDER BY _hybrid DESC LIMIT $limit;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("q", value(query)))
            .bind(("q_vec", value(q_vec)))
            .bind(("limit", value(limit as i64)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Upsert a soul or user-persona document, incrementing `version` on change.
    pub async fn upsert_soul_doc(
        &self,
        owner_id: &str,
        kind: &str,
        scope_id: &str,
        body_md: &str,
    ) -> Result<SoulDocRecord> {
        let existing = self.get_soul_doc(owner_id, kind, scope_id).await?;
        let next_version = match existing {
            Some(ref row) if row.body_md == body_md => row.version,
            Some(ref row) => row.version + 1,
            None => 1,
        };
        let mut resp = self
            .engine
            .db()
            .query(
                "UPSERT soul_doc SET \
                 owner_id = $owner_id, kind = $kind, scope_id = $scope_id, \
                 body_md = $body_md, version = $version, updated_at = time::now() \
                 WHERE owner_id = $owner_id AND kind = $kind AND scope_id = $scope_id \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("kind", value(kind)))
            .bind(("scope_id", value(scope_id)))
            .bind(("body_md", value(body_md)))
            .bind(("version", value(next_version)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<SoulDocRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("upsert_soul_doc returned no row".into()))
    }

    /// Fetch one soul or user-persona document by `(owner_id, kind, scope_id)`.
    pub async fn get_soul_doc(
        &self,
        owner_id: &str,
        kind: &str,
        scope_id: &str,
    ) -> Result<Option<SoulDocRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, kind, scope_id, body_md, version \
                 FROM soul_doc \
                 WHERE owner_id = $owner_id AND kind = $kind AND scope_id = $scope_id LIMIT 1;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("kind", value(kind)))
            .bind(("scope_id", value(scope_id)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<SoulDocRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(rows.into_iter().next())
    }

    /// Append one prompt history entry.
    pub async fn append_prompt_history(
        &self,
        owner_id: &str,
        session_id: Option<&str>,
        text: &str,
    ) -> Result<PromptHistoryRecord> {
        let mut resp = self
            .engine
            .db()
            .query(
                "CREATE prompt_history SET \
                 owner_id = $owner_id, session_id = $session_id, text = $text, \
                 created_at = time::now() \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("session_id", value(session_id)))
            .bind(("text", value(text)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<PromptHistoryRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("append_prompt_history returned no row".into()))
    }

    /// Search prompt history using `FULLTEXT BM25` (`@0@`).
    pub async fn search_prompt_history(
        &self,
        owner_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<PromptHistoryRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, session_id, text, search::score(0) AS score \
                 FROM prompt_history \
                 WHERE owner_id = $owner_id AND text @0@ $q \
                 ORDER BY score DESC LIMIT $limit;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("q", value(query)))
            .bind(("limit", value(limit as i64)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Upsert an operator preference document by `(owner_id, namespace)`.
    pub async fn upsert_operator_pref(
        &self,
        owner_id: &str,
        namespace: &str,
        payload: serde_json::Value,
    ) -> Result<OperatorPrefRecord> {
        let mut resp = self
            .engine
            .db()
            .query(
                "UPSERT operator_pref SET \
                 owner_id = $owner_id, namespace = $namespace, payload = $payload, \
                 updated_at = time::now() \
                 WHERE owner_id = $owner_id AND namespace = $namespace \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("namespace", value(namespace)))
            .bind(("payload", value(payload)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<OperatorPrefRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("upsert_operator_pref returned no row".into()))
    }

    /// Fetch an operator preference document by `(owner_id, namespace)`.
    pub async fn get_operator_pref(
        &self,
        owner_id: &str,
        namespace: &str,
    ) -> Result<Option<OperatorPrefRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, namespace, payload \
                 FROM operator_pref \
                 WHERE owner_id = $owner_id AND namespace = $namespace LIMIT 1;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("namespace", value(namespace)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<OperatorPrefRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(rows.into_iter().next())
    }

    /// List all operator preference documents for `owner_id`.
    pub async fn list_operator_prefs(&self, owner_id: &str) -> Result<Vec<OperatorPrefRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, namespace, payload \
                 FROM operator_pref WHERE owner_id = $owner_id ORDER BY namespace ASC;",
            )
            .bind(("owner_id", value(owner_id)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Delete an operator preference namespace for `owner_id`.
    pub async fn delete_operator_pref(&self, owner_id: &str, namespace: &str) -> Result<()> {
        self.engine
            .db()
            .query("DELETE operator_pref WHERE owner_id = $owner_id AND namespace = $namespace;")
            .bind(("owner_id", value(owner_id)))
            .bind(("namespace", value(namespace)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(())
    }

    /// List recent skill documents for `owner_id`, optionally filtered by `tier`.
    pub async fn list_skill_docs(
        &self,
        owner_id: &str,
        tier: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SkillDocRecord>> {
        let query = if tier.is_some() {
            "SELECT owner_id, slug, name, description, body_md, tier, \
             active_version, source_hash, embedding \
             FROM skill_doc WHERE owner_id = $owner_id AND tier = $tier \
             ORDER BY slug ASC LIMIT $limit;"
        } else {
            "SELECT owner_id, slug, name, description, body_md, tier, \
             active_version, source_hash, embedding \
             FROM skill_doc WHERE owner_id = $owner_id \
             ORDER BY slug ASC LIMIT $limit;"
        };
        let mut resp = self
            .engine
            .db()
            .query(query)
            .bind(("owner_id", value(owner_id)))
            .bind(("tier", value(tier)))
            .bind(("limit", value(limit as i64)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// List recent prompt history entries for `owner_id`.
    pub async fn list_prompt_history(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> Result<Vec<PromptHistoryRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, session_id, text \
                 FROM prompt_history WHERE owner_id = $owner_id \
                 ORDER BY created_at DESC LIMIT $limit;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("limit", value(limit as i64)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Upsert a read/seen cursor by `(owner_id, channel, scope_id)`.
    pub async fn upsert_read_cursor(
        &self,
        owner_id: &str,
        channel: &str,
        scope_id: &str,
        seen_at: &str,
    ) -> Result<ReadCursorRecord> {
        let mut resp = self
            .engine
            .db()
            .query(
                "UPSERT read_cursor SET \
                 owner_id = $owner_id, channel = $channel, scope_id = $scope_id, \
                 seen_at = $seen_at, updated_at = time::now() \
                 WHERE owner_id = $owner_id AND channel = $channel AND scope_id = $scope_id \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("channel", value(channel)))
            .bind(("scope_id", value(scope_id)))
            .bind(("seen_at", value(seen_at)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<ReadCursorRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("upsert_read_cursor returned no row".into()))
    }

    /// List read/seen cursors for `(owner_id, channel)`.
    pub async fn list_read_cursors(
        &self,
        owner_id: &str,
        channel: &str,
    ) -> Result<Vec<ReadCursorRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, channel, scope_id, seen_at \
                 FROM read_cursor WHERE owner_id = $owner_id AND channel = $channel;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("channel", value(channel)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Upsert a kernel plugin enablement/config record by `(owner_id, plugin_id)`.
    pub async fn upsert_plugin_state(
        &self,
        owner_id: &str,
        plugin_id: &str,
        enabled: bool,
        config_json: Option<&str>,
    ) -> Result<PluginStateRecord> {
        let mut resp = self
            .engine
            .db()
            .query(
                "UPSERT plugin_state SET \
                 owner_id = $owner_id, plugin_id = $plugin_id, enabled = $enabled, \
                 config_json = $config_json, updated_at = time::now() \
                 WHERE owner_id = $owner_id AND plugin_id = $plugin_id \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("plugin_id", value(plugin_id)))
            .bind(("enabled", value(enabled)))
            .bind(("config_json", value(config_json)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<PluginStateRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("upsert_plugin_state returned no row".into()))
    }

    /// List all plugin state records for `owner_id`.
    pub async fn list_plugin_states(&self, owner_id: &str) -> Result<Vec<PluginStateRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, plugin_id, enabled, config_json \
                 FROM plugin_state WHERE owner_id = $owner_id ORDER BY plugin_id ASC;",
            )
            .bind(("owner_id", value(owner_id)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Upsert a prompt/collaboration template by `(owner_id, kind, name)`.
    pub async fn upsert_prompt_template(
        &self,
        owner_id: &str,
        kind: &str,
        name: &str,
        body_md: &str,
    ) -> Result<PromptTemplateRecord> {
        let mut resp = self
            .engine
            .db()
            .query(
                "UPSERT prompt_template SET \
                 owner_id = $owner_id, kind = $kind, name = $name, body_md = $body_md, \
                 updated_at = time::now() \
                 WHERE owner_id = $owner_id AND kind = $kind AND name = $name \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("kind", value(kind)))
            .bind(("name", value(name)))
            .bind(("body_md", value(body_md)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<PromptTemplateRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("upsert_prompt_template returned no row".into()))
    }

    /// Fetch a prompt/collaboration template by `(owner_id, kind, name)`.
    pub async fn get_prompt_template(
        &self,
        owner_id: &str,
        kind: &str,
        name: &str,
    ) -> Result<Option<PromptTemplateRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, kind, name, body_md FROM prompt_template \
                 WHERE owner_id = $owner_id AND kind = $kind AND name = $name LIMIT 1;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("kind", value(kind)))
            .bind(("name", value(name)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<PromptTemplateRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(rows.into_iter().next())
    }

    /// Upsert a recipe document by `(owner_id, slug)`.
    pub async fn upsert_recipe_doc(
        &self,
        owner_id: &str,
        slug: &str,
        title: &str,
        description: &str,
        prompt: &str,
        params_json: Option<&str>,
    ) -> Result<RecipeDocRecord> {
        let mut resp = self
            .engine
            .db()
            .query(
                "UPSERT recipe_doc SET \
                 owner_id = $owner_id, slug = $slug, title = $title, \
                 description = $description, prompt = $prompt, params_json = $params_json, \
                 updated_at = time::now() \
                 WHERE owner_id = $owner_id AND slug = $slug \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("slug", value(slug)))
            .bind(("title", value(title)))
            .bind(("description", value(description)))
            .bind(("prompt", value(prompt)))
            .bind(("params_json", value(params_json)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<RecipeDocRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("upsert_recipe_doc returned no row".into()))
    }

    /// Search recipe documents using BM25 full-text indexes.
    pub async fn search_recipes_bm25(
        &self,
        owner_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<RecipeDocRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, slug, title, description, prompt, params_json, \
                 (search::score(1) * 3.0 + search::score(2) * 2.0 + search::score(3)) AS _score \
                 FROM recipe_doc \
                 WHERE owner_id = $owner_id \
                   AND (title @1@ $q OR description @2@ $q OR prompt @3@ $q) \
                 ORDER BY _score DESC \
                 LIMIT $limit;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("q", value(query)))
            .bind(("limit", value(limit as i64)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Upsert a learning ledger/curator/artifact entry by `(owner_id, entry_id)`.
    pub async fn upsert_learning_entry(
        &self,
        owner_id: &str,
        entry_id: &str,
        kind: &str,
        title: &str,
        body: &str,
        metadata_json: Option<&str>,
    ) -> Result<LearningEntryRecord> {
        let mut resp = self
            .engine
            .db()
            .query(
                "UPSERT learning_entry SET \
                 owner_id = $owner_id, entry_id = $entry_id, kind = $kind, \
                 title = $title, body = $body, metadata_json = $metadata_json \
                 WHERE owner_id = $owner_id AND entry_id = $entry_id \
                 RETURN AFTER;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("entry_id", value(entry_id)))
            .bind(("kind", value(kind)))
            .bind(("title", value(title)))
            .bind(("body", value(body)))
            .bind(("metadata_json", value(metadata_json)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<LearningEntryRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("upsert_learning_entry returned no row".into()))
    }

    /// List learning entries by `(owner_id, kind)`.
    pub async fn list_learning_entries(
        &self,
        owner_id: &str,
        kind: &str,
        limit: usize,
    ) -> Result<Vec<LearningEntryRecord>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT owner_id, entry_id, kind, title, body, metadata_json \
                 FROM learning_entry WHERE owner_id = $owner_id AND kind = $kind \
                 ORDER BY created_at DESC LIMIT $limit;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("kind", value(kind)))
            .bind(("limit", value(limit as i64)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        resp.take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))
    }

    /// Upsert a roaming node/trust/directory record by `(owner_id, kind, node_id)`.
    pub async fn upsert_roaming_node(
        &self,
        owner_id: &str,
        kind: &str,
        node_id: &str,
        payload_json: &str,
    ) -> Result<()> {
        self.engine
            .db()
            .query(
                "UPSERT roaming_node SET \
                 owner_id = $owner_id, kind = $kind, node_id = $node_id, \
                 payload_json = $payload_json, updated_at = time::now() \
                 WHERE owner_id = $owner_id AND kind = $kind AND node_id = $node_id;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("kind", value(kind)))
            .bind(("node_id", value(node_id)))
            .bind(("payload_json", value(payload_json)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Fetch a roaming node/trust/directory record by `(owner_id, kind, node_id)`.
    pub async fn get_roaming_node(
        &self,
        owner_id: &str,
        kind: &str,
        node_id: &str,
    ) -> Result<Option<String>> {
        let mut resp = self
            .engine
            .db()
            .query(
                "SELECT node_id AS key, payload_json FROM roaming_node \
                 WHERE owner_id = $owner_id AND kind = $kind AND node_id = $node_id LIMIT 1;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("kind", value(kind)))
            .bind(("node_id", value(node_id)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<KeyedJsonRecord> = resp
            .take(0)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(rows.into_iter().next().map(|r| r.payload_json))
    }

    /// Upsert a workflow gate record by `(owner_id, gate_id)`.
    pub async fn upsert_workflow_gate(
        &self,
        owner_id: &str,
        gate_id: &str,
        payload_json: &str,
    ) -> Result<()> {
        self.engine
            .db()
            .query(
                "UPSERT workflow_gate SET \
                 owner_id = $owner_id, gate_id = $gate_id, payload_json = $payload_json, \
                 updated_at = time::now() \
                 WHERE owner_id = $owner_id AND gate_id = $gate_id;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("gate_id", value(gate_id)))
            .bind(("payload_json", value(payload_json)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Upsert a lane runtime state record by `(owner_id, lane_id)`.
    pub async fn upsert_lane_state(
        &self,
        owner_id: &str,
        lane_id: &str,
        payload_json: &str,
    ) -> Result<()> {
        self.engine
            .db()
            .query(
                "UPSERT lane_state SET \
                 owner_id = $owner_id, lane_id = $lane_id, payload_json = $payload_json, \
                 updated_at = time::now() \
                 WHERE owner_id = $owner_id AND lane_id = $lane_id;",
            )
            .bind(("owner_id", value(owner_id)))
            .bind(("lane_id", value(lane_id)))
            .bind(("payload_json", value(payload_json)))
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        Ok(())
    }

    /// List up to 100 most recent unification audit events.
    pub async fn list_audit_events(&self) -> Result<Vec<serde_json::Value>> {
        let mut resp = self
            .engine
            .db()
            .query("SELECT kind, target_id, event_name, at FROM unification_audit ORDER BY at DESC LIMIT 100;")
            .await
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let rows: Vec<serde_json::Value> = resp.take(0).unwrap_or_default();
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unification_tables_round_trip_and_bm25_search() {
        let engine = SurrealEngine::open_in_memory()
            .await
            .expect("open in-memory engine");
        let repo = SurrealUnificationRepository::new(engine);

        // Skill doc upsert + version bump + BM25 search
        let s1 = repo
            .upsert_skill_doc(
                "owner1",
                "rust-audit",
                "Rust Audit",
                "Audit Rust crates for panics and unsafe code",
                "# Rust Audit\nRun clippy and check unwrap usage.",
                "curated",
                None,
            )
            .await
            .expect("upsert skill");
        assert_eq!(s1.active_version, 1);

        let s2 = repo
            .upsert_skill_doc(
                "owner1",
                "rust-audit",
                "Rust Audit",
                "Audit Rust crates for panics and unsafe code",
                "# Rust Audit\nRun clippy, miri, and check unwrap usage.",
                "curated",
                None,
            )
            .await
            .expect("update skill");
        assert_eq!(s2.active_version, 2);

        let hits = repo
            .search_skills_bm25("owner1", "clippy", 5)
            .await
            .expect("bm25 skill search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].slug, "rust-audit");

        // Soul doc upsert + version bump
        let soul1 = repo
            .upsert_soul_doc("owner1", "soul", "default", "Be concise and accurate.")
            .await
            .expect("upsert soul");
        assert_eq!(soul1.version, 1);
        let soul2 = repo
            .upsert_soul_doc("owner1", "soul", "default", "Be concise, direct, and accurate.")
            .await
            .expect("update soul");
        assert_eq!(soul2.version, 2);

        // Prompt history append + BM25 search
        repo.append_prompt_history("owner1", Some("sess-1"), "refactor surrealdb schema")
            .await
            .expect("append prompt");
        let ph = repo
            .search_prompt_history("owner1", "surrealdb", 5)
            .await
            .expect("search prompt history");
        assert_eq!(ph.len(), 1);

        // Operator prefs round-trip
        repo.upsert_operator_pref(
            "owner1",
            "tui.keybindings",
            serde_json::json!({ "submit": "Enter" }),
        )
        .await
        .expect("upsert pref");
        let pref = repo
            .get_operator_pref("owner1", "tui.keybindings")
            .await
            .expect("get pref")
            .expect("pref exists");
        assert_eq!(pref.payload["submit"], "Enter");
    }
}
