use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use crate::letta::error::{LettaError, LettaResult};
use crate::letta::schema::{BLOCK_REVISION_TABLE, BLOCK_TABLE};
use crate::letta::store::LettaStore;

pub const DEFAULT_BLOCK_LIMIT: usize = 8_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    Agent,
    Operator,
}

impl Actor {
    pub fn as_str(self) -> &'static str {
        match self {
            Actor::Agent => "agent",
            Actor::Operator => "operator",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryBlock {
    pub label: String,
    pub value: String,
    pub description: String,
    pub limit: Option<i64>,
    pub read_only: bool,
    pub version: i64,
    pub owner_id: String,
    pub scope: String,
    #[serde(default)]
    pub metadata: Option<Json>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockRevision {
    pub label: String,
    pub version: i64,
    pub value: String,
    pub author: String,
    pub reason: Option<String>,
    pub owner_id: String,
    pub scope: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockEdit {
    pub block: MemoryBlock,
    pub characters: usize,
    pub changed: bool,
}

pub fn block_key(owner_id: &str, scope: &str, label: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(owner_id.as_bytes());
    hasher.update([0x1f]);
    hasher.update(scope.as_bytes());
    hasher.update([0x1f]);
    hasher.update(label.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn block_record_id(owner_id: &str, scope: &str, label: &str) -> String {
    block_key(owner_id, scope, label)
}

pub fn character_count(value: &str) -> usize {
    value.chars().count()
}

#[derive(Clone)]
pub struct BlockStore {
    store: LettaStore,
}

impl BlockStore {
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    pub async fn put(&self, block: &MemoryBlock) -> LettaResult<()> {
        let key = block_key(&block.owner_id, &block.scope, &block.label);
        let body = serde_json::json!({
            "label": block.label,
            "value": block.value,
            "description": block.description,
            "limit": block.limit,
            "read_only": block.read_only,
            "version": block.version,
            "owner_id": block.owner_id,
            "scope": block.scope,
            "metadata": block.metadata,
            "created_at": block.created_at,
            "updated_at": block.updated_at,
        });
        self.store.engine().upsert(BLOCK_TABLE, &key, body).await
    }

    pub async fn get(
        &self,
        owner_id: &str,
        scope: &str,
        label: &str,
    ) -> LettaResult<Option<MemoryBlock>> {
        let key = block_key(owner_id, scope, label);
        let Some(value) = self.store.engine().select_one(BLOCK_TABLE, &key).await? else {
            return Ok(None);
        };
        match serde_json::from_value(value) {
            Ok(block) => Ok(Some(block)),
            Err(error) => Err(LettaError::Storage(format!(
                "cannot read the memory block: {error}"
            ))),
        }
    }

    pub async fn list(&self, owner_id: &str, scope: &str) -> LettaResult<Vec<MemoryBlock>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM memory_block \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY label ASC;",
                serde_json::json!({ "owner": owner_id, "scope": scope }),
            )
            .await
    }

    pub async fn delete(&self, owner_id: &str, scope: &str, label: &str) -> LettaResult<()> {
        let key = block_key(owner_id, scope, label);
        self.store.engine().delete(BLOCK_TABLE, &key).await
    }

    pub async fn edit(
        &self,
        owner_id: &str,
        scope: &str,
        label: &str,
        value: &str,
        actor: Actor,
        reason: Option<&str>,
        expected_version: Option<i64>,
    ) -> LettaResult<BlockEdit> {
        let Some(mut block) = self.get(owner_id, scope, label).await? else {
            return Err(LettaError::not_found("memory block", label));
        };

        if block.read_only && actor == Actor::Agent {
            return Err(LettaError::Protected(format!(
                "the memory block `{label}` is read-only and the agent may not write it"
            )));
        }

        if let Some(expected) = expected_version {
            if block.version != expected {
                return Err(LettaError::Invalid(format!(
                    "the memory block `{label}` is at version {}, not {expected}",
                    block.version
                )));
            }
        }

        let characters = character_count(value);
        if let Some(limit) = block.limit {
            let limit = limit.max(0) as usize;
            if characters > limit {
                return Err(LettaError::Limit(format!(
                    "the memory block `{label}` holds {characters} characters, over its limit of {limit}"
                )));
            }
        }

        let changed = block.value != value;
        if changed {
            let now = crate::letta::time::now();
            let previous_version = block.version;
            block.value = value.to_string();
            block.version = previous_version + 1;
            block.updated_at = now.clone();
            self.put(&block).await?;
            self.write_revision(&block, previous_version, &block.value, actor, reason, now)
                .await?;
        }

        Ok(BlockEdit {
            block,
            characters,
            changed,
        })
    }

    async fn write_revision(
        &self,
        block: &MemoryBlock,
        version: i64,
        value: &str,
        actor: Actor,
        reason: Option<&str>,
        created_at: String,
    ) -> LettaResult<()> {
        let key = format!(
            "{}:{}",
            block_key(&block.owner_id, &block.scope, &block.label),
            version
        );
        let body = serde_json::json!({
            "label": block.label,
            "version": version,
            "value": value,
            "author": actor.as_str(),
            "reason": reason,
            "owner_id": block.owner_id,
            "scope": block.scope,
            "created_at": created_at,
        });
        self.store
            .engine()
            .upsert(BLOCK_REVISION_TABLE, &key, body)
            .await
    }

    pub async fn revisions(
        &self,
        owner_id: &str,
        scope: &str,
        label: &str,
        limit: usize,
    ) -> LettaResult<Vec<BlockRevision>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM memory_block_revision \
                 WHERE owner_id = $owner AND scope = $scope AND label = $label \
                 ORDER BY version DESC LIMIT $limit;",
                serde_json::json!({
                    "owner": owner_id,
                    "scope": scope,
                    "label": label,
                    "limit": limit.clamp(1, 256) as i64,
                }),
            )
            .await
    }

    pub async fn render_context(&self, owner_id: &str, scope: &str) -> LettaResult<String> {
        let blocks = self.list(owner_id, scope).await?;
        Ok(render_blocks(&blocks))
    }
}

pub fn render_blocks(blocks: &[MemoryBlock]) -> String {
    if blocks.is_empty() {
        return String::new();
    }
    let mut out = String::from("# Standing context\n\n");
    for block in blocks {
        out.push_str("## ");
        out.push_str(&block.label);
        if block.read_only {
            out.push_str(" (read-only)");
        }
        out.push('\n');
        if !block.description.is_empty() {
            out.push_str(&block.description);
            out.push('\n');
        }
        out.push('\n');
        out.push_str(&block.value);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_derived_from_the_triple() {
        let first = block_key("owner", "workspace", "persona");
        let second = block_key("owner", "workspace", "persona");
        let third = block_key("owner", "workspace", "human");
        let fourth = block_key("other", "workspace", "persona");
        assert_eq!(first, second);
        assert_ne!(first, third);
        assert_ne!(first, fourth);
    }

    #[test]
    fn characters_are_counted_not_bytes() {
        assert_eq!(character_count("abc"), 3);
        assert_eq!(character_count("naïve"), 5);
        assert_eq!(character_count("🎉"), 1);
    }

    #[test]
    fn the_rendering_names_every_block() {
        let blocks = vec![MemoryBlock {
            label: "persona".into(),
            value: "I am Phoenix.".into(),
            description: "Who I am.".into(),
            limit: Some(100),
            read_only: true,
            version: 1,
            owner_id: "owner".into(),
            scope: "workspace".into(),
            metadata: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }];
        let rendered = render_blocks(&blocks);
        assert!(rendered.contains("## persona (read-only)"));
        assert!(rendered.contains("I am Phoenix."));
        assert!(rendered.contains("Who I am."));
    }

    #[test]
    fn no_blocks_render_to_nothing() {
        assert_eq!(render_blocks(&[]), "");
    }
}
