//! Versioned, compile-time embedded SurrealDB schema migrations.
//!
//! The DDL that used to live exclusively in Rust string literals under
//! [`crate::schema`] is now also checked in as `.surql` files under
//! `config/migrations/`. This module embeds those files with `include_str!`,
//! so there is no runtime filesystem access and no behaviour change for
//! existing deployments.
//!
//! New code should prefer [`migration_statements`] over the legacy
//! `*_SCHEMA` constants. The constants remain public and unchanged for API
//! compatibility (and because a number of tools parse the Rust source as a
//! schema manifest).
//!
//! Each returned `&'static str` is one *statement group*: the exact contents
//! of one of the original raw string literals. A group can contain several
//! semicolon-separated DDL statements, mirroring the legacy `&[&str]` slices
//! one-for-one. This deliberate 1:1 mapping is verified by the unit tests at
//! the bottom of this file.

/// Line that separates statement groups inside a migration file.
///
/// It is a SurrealDB line comment, so the `.surql` files stay valid SQL. The
/// first occurrence in each file is preceded by a human-readable header that
/// is skipped when splitting.
const STATEMENT_SEPARATOR: &str = "\n-- @phoenix-statement\n";

/// Statement groups, in the same order as `crate::schema::all_statements()`.
///
/// Files are numbered to match that order so the equivalence test is a
/// straightforward zip rather than an order-independent comparison.
static MIGRATION_FILES: &[&'static str] = &[
    include_str!("../../../../../config/migrations/0001_base.surql"),
    include_str!("../../../../../config/migrations/0002_cognition.surql"),
    include_str!("../../../../../config/migrations/0003_substrate.surql"),
    include_str!("../../../../../config/migrations/0004_core.surql"),
    include_str!("../../../../../config/migrations/0005_mod.surql"),
    include_str!("../../../../../config/migrations/0006_company_os.surql"),
    include_str!("../../../../../config/migrations/0007_skill.surql"),
    include_str!("../../../../../config/migrations/0008_evolution.surql"),
    include_str!("../../../../../config/migrations/0009_capability.surql"),
    include_str!("../../../../../config/migrations/0010_workflow.surql"),
    include_str!("../../../../../config/migrations/0011_assistant.surql"),
    include_str!("../../../../../config/migrations/0012_learning.surql"),
    include_str!("../../../../../config/migrations/0013_group_graph.surql"),
    include_str!("../../../../../config/migrations/0014_graph.surql"),
    include_str!("../../../../../config/migrations/0015_project_domain.surql"),
    include_str!("../../../../../config/migrations/0016_artifact.surql"),
    include_str!("../../../../../config/migrations/0017_event.surql"),
    include_str!("../../../../../config/migrations/0018_proactive.surql"),
    include_str!("../../../../../config/migrations/0019_execution.surql"),
    include_str!("../../../../../config/migrations/0020_surrealdb4_agentic.surql"),
    include_str!("../../../../../config/migrations/0021_unification.surql"),
    include_str!("../../../../../config/migrations/0022_delegation.surql"),
];

/// Server-scoped permission overrides.
///
/// These are intentionally kept out of [`migration_statements`] because they
/// are applied separately by the engine (see
/// `phoenix-surreal-engine::connection`) after the base schema, and are not
/// part of `crate::schema::all_statements()`.
static SERVER_PERMISSIONS_MIGRATION: &str =
    include_str!("../../../../../config/migrations/0099_server_permissions.surql");

/// Split an embedded migration file into its statement groups.
///
/// The leading chunk is the file header comment and is discarded.
fn split_statements(file: &'static str) -> impl Iterator<Item = &'static str> {
    file.split(STATEMENT_SEPARATOR).skip(1)
}

/// All base-schema DDL statement groups, in `all_statements()` order.
///
/// The returned strings are byte-for-byte identical to the corresponding
/// literals in the legacy `*_SCHEMA` constants.
pub fn migration_statements() -> Vec<&'static str> {
    MIGRATION_FILES
        .iter()
        .copied()
        .flat_map(split_statements)
        .collect()
}

/// DDL statement groups for server-scoped permission overrides.
///
/// Byte-for-byte equivalent to `crate::schema::SERVER_PERMISSIONS_SCHEMA`.
pub fn server_permissions_statements() -> Vec<&'static str> {
    split_statements(SERVER_PERMISSIONS_MIGRATION).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_statement_count_matches_hardcoded_slices() {
        let embedded = migration_statements();
        let hardcoded = crate::schema::all_statements();
        assert_eq!(
            embedded.len(),
            hardcoded.len(),
            "migration files and hardcoded schema slices must contain the same number of statements"
        );
    }

    #[test]
    fn migration_statements_are_byte_identical_to_hardcoded_slices() {
        let embedded = migration_statements();
        let hardcoded = crate::schema::all_statements();
        assert_eq!(embedded.len(), hardcoded.len());
        for (index, (from_file, from_const)) in embedded.iter().zip(hardcoded.iter()).enumerate() {
            assert_eq!(
                from_file, from_const,
                "statement group {index} differs between .surql migration and Rust literal"
            );
        }
    }

    #[test]
    fn server_permissions_migration_matches_hardcoded_slice() {
        let embedded = server_permissions_statements();
        let hardcoded = crate::schema::SERVER_PERMISSIONS_SCHEMA;
        assert_eq!(embedded.len(), hardcoded.len());
        for (index, (from_file, from_const)) in embedded.iter().zip(hardcoded.iter()).enumerate() {
            assert_eq!(
                from_file, from_const,
                "server permissions statement group {index} differs"
            );
        }
    }

    #[test]
    fn migrations_contain_expected_table_names() {
        let all: Vec<&'static str> = migration_statements()
            .into_iter()
            .chain(server_permissions_statements())
            .collect();
        for table in [
            crate::schema::MEMORY_TABLE,
            crate::schema::SESSION_TABLE,
            crate::schema::META_TABLE,
            crate::schema::GRAPH_DOCUMENT_TABLE,
        ] {
            assert!(
                all.iter().any(|statement| statement.contains(table)),
                "migration files are missing table {table}"
            );
        }
    }
}
