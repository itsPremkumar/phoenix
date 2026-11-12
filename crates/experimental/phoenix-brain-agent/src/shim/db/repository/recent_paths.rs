//! Recent paths repository over `brain_recent_path` — the working
//! directory's recently touched paths, for smart path completion.

use surrealdb::types::SurrealValue;
use crate::shim::db::store::{value, BrainStore};
/// Recent-path reads and writes.
pub struct RecentPathsRepository {
    pool: BrainStore,
}
impl RecentPathsRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }
    /// Record one path touch under a working directory; repeat touches
    /// bump the row's counter so frequency ranks into [`Self::top_for_dir`].
    pub async fn record(&self, working_directory: &str, path: &str) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_recent_path', $key) SET \
                 working_directory: $wd, path: $path, hits += 1, updated_at: $now;",
            )
            .bind(("key", value(format!("{working_directory}|{path}"))))
            .bind(("wd", value(working_directory.to_string())))
            .bind(("path", value(path.to_string())))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("recent path record failed: {e}"))?
            .check()
            .map_err(|e| format!("recent path record failed: {e}"))?;
        Ok(())
    }
    /// The most-touched paths under a working directory.
    pub async fn top_for_dir(
        &self,
        working_directory: &str,
        cap: usize,
    ) -> Result<Vec<String>, String> {
        #[derive(surrealdb::types::SurrealValue)]
        struct Row {
            path: String,
        }
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT path FROM brain_recent_path WHERE working_directory = $wd \
                 ORDER BY hits DESC, updated_at DESC LIMIT $cap;",
            )
            .bind(("wd", value(working_directory.to_string())))
            .bind(("cap", value(cap as u32)))
            .await
            .map_err(|e| format!("recent path query failed: {e}"))?
            .check()
            .map_err(|e| format!("recent path query failed: {e}"))?;
        let rows: Vec<Row> = response
            .take(0)
            .map_err(|e| format!("recent path decode failed: {e}"))?;
        Ok(rows.into_iter().map(|r| r.path).collect())
    }
}
fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
