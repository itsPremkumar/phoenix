use surrealdb::Surreal;
use surrealdb::engine::local::Db;

use crate::core::MemoryError;

/// Graph helpers over the `memory_rel` relation table.
///
/// Relations are typed, scopes-aware, and carry confidence + validity so graph
/// traversal can rank and bound fan-out (default depth ≤ 2).
impl super::SurrealDbBackend {
    /// Create a typed relation `from -> to` (ids are `memory_item:<id>`).
    pub async fn relate(
        &self,
        from: &str,
        to: &str,
        kind: &str,
        confidence: f32,
    ) -> Result<(), MemoryError> {
        self.db
            .query(
                "RELATE type::record('memory_item', $from) -> memory_rel -> type::record('memory_item', $to) SET kind = $kind, confidence = $conf",
            )
            .bind(("from", from.to_string()))
            .bind(("to", to.to_string()))
            .bind(("kind", kind.to_string()))
            .bind(("conf", confidence))
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        Ok(())
    }

    /// Bounded 1–2 hop expansion returning related record ids (scoped).
    pub async fn expand(
        &self,
        root: &str,
        hops: u8,
        owner: &str,
        scope: &str,
    ) -> Result<Vec<String>, MemoryError> {
        let hops = hops.min(2);
        let q = format!(
            "SELECT value ->memory_rel[..{h}]->memory_item.id FROM type::record('memory_item', $root) \
             WHERE owner = $owner AND scope = $scope",
            h = hops as usize
        );
        let mut res = self
            .db
            .query(&q)
            .bind(("root", root.to_string()))
            .bind(("owner", owner.to_string()))
            .bind(("scope", scope.to_string()))
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        let ids: Vec<String> = res
            .take(0)
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        Ok(ids)
    }
}

// Keep Surreal import used even if methods are feature-gated.
#[allow(unused_imports)]
use Surreal as _SurrealAlias;
#[allow(dead_code)]
fn _assert_db(_: &Surreal<Db>) {}
