//! Execution-schema DDL.
//!
//! The DDL itself lives only in `migrations/0019_execution.surql` at the crate root,
//! embedded by [`crate::migrations`]. This module used to carry a second
//! hand-maintained copy of the same statements; it now only exposes the
//! embedded statement groups so there is a single source of truth.

use std::sync::OnceLock;

static EXECUTION_SCHEMA_CACHE: OnceLock<Vec<&'static str>> = OnceLock::new();

/// Statement groups from `0019_execution.surql`, in file order.
///
/// Returns a cached slice because the embedded groups are produced by
/// splitting the migration file. Fails closed (empty slice) if the migration
/// is ever removed, rather than falling back to stale inline DDL.
pub fn execution_schema_statements() -> &'static [&'static str] {
    EXECUTION_SCHEMA_CACHE.get_or_init(|| crate::migrations::statements_for_version(19))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execution_ddl_comes_from_the_embedded_migration() {
        let groups = execution_schema_statements();
        assert_eq!(groups.len(), 2);
        assert!(groups
            .iter()
            .any(|group| group.contains("DEFINE TABLE IF NOT EXISTS autopilot_goal")));
        assert!(groups
            .iter()
            .any(|group| group.contains("DEFINE TABLE IF NOT EXISTS execution_delivery")));
    }

    #[test]
    fn execution_ddl_matches_the_migration_runner() {
        let from_file = crate::migrations::statements_for_version(19);
        assert_eq!(execution_schema_statements(), from_file.as_slice());
    }
}
