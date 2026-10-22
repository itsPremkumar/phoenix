//! Memory blocks: the named, bounded, editable pieces of an agent's standing context.
//!
//! A memory block is a labelled piece of text the agent carries with it. The name
//! "block" comes from the research it descends from: the model's context is a
//! *window*, and a block is a slot inside that window with a fixed size. A block is
//! addressed by its label, it has a limit, and it can be rewritten while the agent
//! runs.
//!
//! # The three things a block carries
//!
//! | Field | What it is |
//! |---|---|
//! | `label` | The name it is addressed by. `persona`, `human`, `project` — the name is the API. |
//! | `value` | The text itself. |
//! | `description` | What the block is *for*, in one line. This is what the agent reads when it decides what to write where. |
//!
//! # The two protections
//!
//! **A limit.** A block with a limit of 4 000 characters holds at most 4 000
//! characters. A write that would exceed the limit is refused, and the refusal says
//! by how much. A block without a limit is unbounded, which is a real state and not
//! an oversight — some blocks are a single line and some are the whole identity.
//!
//! **Read-only.** A read-only block belongs to the operator. The agent may read it,
//! and the agent may *not* write it, no matter how the write is phrased. This is the
//! rule that makes the block system safe to expose to a model: the model controls the
//! parts of its own context that are supposed to be the model's, and nothing else.
//!
//! # The revision history
//!
//! Every accepted write leaves a revision behind. A block that has been overwritten
//! five times can be read at version three. The history is append-only: a revision is
//! never edited and never deleted, so the record of what the agent believed over time
//! survives the agent's own memory of it.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use crate::error::{LettaError, LettaResult};
use crate::schema::{BLOCK_REVISION_TABLE, BLOCK_TABLE};
use crate::store::LettaStore;

/// The default limit for a block that names one.
pub const DEFAULT_BLOCK_LIMIT: usize = 8_000;

/// Who is writing to a block.
///
/// The distinction is the whole point of `read_only`, so it is a type rather than a
/// boolean: a caller cannot accidentally pass "true" and mean "the agent".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    /// The model, acting on its own initiative.
    Agent,
    /// A human, acting through the operator surface.
    Operator,
}

impl Actor {
    /// The actor's name, for the revision history.
    pub fn as_str(self) -> &'static str {
        match self {
            Actor::Agent => "agent",
            Actor::Operator => "operator",
        }
    }
}

/// A memory block, as it is stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryBlock {
    /// The name the block is addressed by.
    pub label: String,
    /// The text.
    pub value: String,
    /// What the block is for.
    pub description: String,
    /// The character limit, when there is one.
    pub limit: Option<i64>,
    /// Whether the block belongs to the operator.
    pub read_only: bool,
    /// How many times the block has been written.
    pub version: i64,
    /// The owner.
    pub owner_id: String,
    /// The scope.
    pub scope: String,
    /// Anything else the block carries.
    #[serde(default)]
    pub metadata: Option<Json>,
    /// When the block was created.
    pub created_at: String,
    /// When the block was last written.
    pub updated_at: String,
}

/// One revision of a block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockRevision {
    /// The block the revision belongs to.
    pub label: String,
    /// The version the revision holds.
    pub version: i64,
    /// The text at that version.
    pub value: String,
    /// Who wrote it.
    pub author: String,
    /// Why it was written.
    pub reason: Option<String>,
    /// The owner.
    pub owner_id: String,
    /// The scope.
    pub scope: String,
    /// When it was written.
    pub created_at: String,
}

/// The result of a write to a block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockEdit {
    /// The block as it now is.
    pub block: MemoryBlock,
    /// How many characters the new value has.
    pub characters: usize,
    /// Whether anything actually changed.
    pub changed: bool,
}

/// The digest that identifies a block.
///
/// A block is identified by the triple *(owner, scope, label)*. The digest lets the
/// block be fetched directly, without a scan, and guarantees that two owners never
/// collide on the same label.
pub fn block_key(owner_id: &str, scope: &str, label: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(owner_id.as_bytes());
    hasher.update([0x1f]);
    hasher.update(scope.as_bytes());
    hasher.update([0x1f]);
    hasher.update(label.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// The record id of a block.
pub fn block_record_id(owner_id: &str, scope: &str, label: &str) -> String {
    block_key(owner_id, scope, label)
}

/// Count the characters in a value, the way the limit counts them.
///
/// The limit is a limit on *characters*, not bytes, because the thing an operator
/// cares about is how much of the model's window a block takes, and the window is
/// measured in characters.
pub fn character_count(value: &str) -> usize {
    value.chars().count()
}

/// The store of memory blocks.
#[derive(Clone)]
pub struct BlockStore {
    store: LettaStore,
}

impl BlockStore {
    /// Open the block store.
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    /// The store underneath.
    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    /// Write a block.
    ///
    /// This is the raw write: it does not check the limit, does not check
    /// read-only, and does not leave a revision. It is what the operator surface
    /// uses to *define* a block, and what the store uses internally.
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

    /// Read a block.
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

    /// List the blocks in a scope.
    pub async fn list(
        &self,
        owner_id: &str,
        scope: &str,
    ) -> LettaResult<Vec<MemoryBlock>> {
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

    /// Delete a block.
    pub async fn delete(&self, owner_id: &str, scope: &str, label: &str) -> LettaResult<()> {
        let key = block_key(owner_id, scope, label);
        self.store.engine().delete(BLOCK_TABLE, &key).await
    }

    /// Write to a block, honouring every protection.
    ///
    /// The checks, in order:
    ///
    /// 1. **Existence.** A write to a block that does not exist is a not-found
    ///    error, not a creation. Creating a block is a different operation, and it
    ///    goes through the operator surface.
    /// 2. **Read-only.** An agent may not write a read-only block. An operator may,
    ///    because that is how the operator changes the rules.
    /// 3. **The limit.** A value that would exceed the block's limit is refused, and
    ///    the refusal says how many characters it has and how many it may have.
    /// 4. **The version.** When the caller names a version, the write only lands if
    ///    the block is still at that version. This is what stops two writers from
    ///    overwriting each other.
    ///
    /// An accepted write leaves a revision behind and bumps the version.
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
            let now = crate::time::now();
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

    /// Write a revision.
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

    /// The revisions of a block, newest first.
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

    /// Render the blocks as the standing context of a turn.
    ///
    /// The rendering is deliberately plain: a heading, the description, and the text.
    /// The agent reads this on every turn, so it has to be short, and the shape has
    /// to be predictable enough that the model can address a block by its label.
    ///
    /// A read-only block is marked as such, because a model that is told a block is
    /// the operator's voice behaves differently from one that is told nothing.
    pub async fn render_context(
        &self,
        owner_id: &str,
        scope: &str,
    ) -> LettaResult<String> {
        let blocks = self.list(owner_id, scope).await?;
        Ok(render_blocks(&blocks))
    }
}

/// Render a set of blocks as standing context.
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
