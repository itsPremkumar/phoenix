//! Versioned, compile-time embedded SurrealDB schema migrations.
//!
//! The DDL now lives solely in `.surql` files under `config/migrations/`.
//! This module embeds those files with `include_str!`, so there is no runtime
//! filesystem access and no behaviour change for existing deployments.
//!
//! `schema::all_statements()` delegates to [`migration_statements`], keeping
//! the historical statement sequence intact for every existing consumer. No
//! DDL remains in Rust: callers that consumed the former `schema::SUBSTRATE_SCHEMA`
//! constant now use [`substrate_statements`], which returns the same five
//! statement groups embedded from `0003_substrate.surql`.
//!
//! Each returned `&'static str` from [`migration_statements`] is one
//! *statement group*: the exact contents of one of the original raw string
//! literals. A group can contain several semicolon-separated DDL statements,
//! mirroring the legacy `&[&str]` slices one-for-one. The unit tests at the
//! bottom of this file guard the resulting statement counts, key table
//! definitions, deterministic ordering and non-empty groups.
//!
//! ## Runtime use
//!
//! [`migrations`] returns one [`Migration`] per embedded file, with a stable
//! version, a SHA-256 checksum of the *raw file* and the statement groups with
//! owner values substituted. The store initialization path records those
//! versions/checksums and applies only pending migrations;
//! [`verify_applied_migrations`] refuses to start when an applied file has
//! changed. All of that logic is DB-free and unit tested here.

use std::fmt;
use std::fmt::Write as _;

/// Token that is replaced with the configured local owner value. Supported so
/// future `.surql` files can use an explicit placeholder instead of the
/// historical literal (the files are intentionally left unchanged for now).
pub const OWNER_TOKEN: &str = "__PHOENIX_OWNER__";

/// Token that is replaced with the configured legacy owner value.
pub const LEGACY_OWNER_TOKEN: &str = "__PHOENIX_LEGACY_OWNER__";

/// Built-in fallback for `config/owner.json::local_owner_scope`.
pub const DEFAULT_LOCAL_OWNER: &str = "local-user";

/// Built-in fallback for `config/owner.json::legacy_owner`.
pub const DEFAULT_LEGACY_OWNER: &str = "__legacy__";

/// Line that separates statement groups inside a migration file.
///
/// It is a SurrealDB line comment, so the `.surql` files stay valid SQL. The
/// first occurrence in each file is preceded by a human-readable header that
/// is skipped when splitting.
const STATEMENT_SEPARATOR: &str = "\n-- @phoenix-statement\n";

/// Owner values used when parameterizing the loaded DDL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerConfig<'a> {
    pub local_owner_scope: &'a str,
    pub legacy_owner: &'a str,
}

impl<'a> OwnerConfig<'a> {
    pub const fn defaults() -> Self {
        Self {
            local_owner_scope: DEFAULT_LOCAL_OWNER,
            legacy_owner: DEFAULT_LEGACY_OWNER,
        }
    }

    /// Owner values go straight into quoted SurrealQL string literals, so
    /// reject anything that could escape those quotes or otherwise break the
    /// generated DDL. Callers fall back to the built-in literals on error.
    pub fn validate(&self) -> Result<(), String> {
        validate_owner_value("local_owner_scope", self.local_owner_scope)?;
        validate_owner_value("legacy_owner", self.legacy_owner)?;
        if self.local_owner_scope == self.legacy_owner {
            return Err("owner.local_owner_scope and owner.legacy_owner must differ".into());
        }
        Ok(())
    }
}

fn validate_owner_value(field: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 128 {
        return Err(format!("owner.{field} must contain 1..128 characters"));
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(format!(
            "owner.{field} may contain only letters, digits, '_' and '-'"
        ));
    }
    Ok(())
}

/// Replace every occurrence of the earliest matching needle, without ever
/// scanning text that was just inserted. This prevents a configured value
/// that happens to look like another token (or like the old literal) from
/// being rewritten a second time.
fn replace_once(input: &str, replacements: &[(&str, &str)]) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        let mut earliest: Option<(usize, usize)> = None;
        for (index, (needle, _)) in replacements.iter().enumerate() {
            if let Some(position) = rest.find(needle) {
                if earliest.is_none_or(|(best_position, _)| position < best_position) {
                    earliest = Some((position, index));
                }
            }
        }
        match earliest {
            Some((position, index)) => {
                output.push_str(&rest[..position]);
                output.push_str(replacements[index].1);
                rest = &rest[position + replacements[index].0.len()..];
            }
            None => {
                output.push_str(rest);
                break;
            }
        }
    }
    output
}

/// Substitute the configured owner values into one loaded statement.
///
/// The checked-in `.surql` files still carry the historical quoted literals
/// `'local-user'` and `'__legacy__'`; those are the primary tokens replaced
/// here. Explicit `__PHOENIX_*` placeholders are also honoured so migration
/// files can be updated in a later release without changing this loader.
pub fn apply_owner_values(statement: &str, owners: OwnerConfig<'_>) -> String {
    let local_literal = format!("'{DEFAULT_LOCAL_OWNER}'");
    let legacy_literal = format!("'{DEFAULT_LEGACY_OWNER}'");
    let local_value = format!("'{}'", owners.local_owner_scope);
    let legacy_value = format!("'{}'", owners.legacy_owner);
    replace_once(
        statement,
        &[
            (local_literal.as_str(), local_value.as_str()),
            (legacy_literal.as_str(), legacy_value.as_str()),
            (OWNER_TOKEN, owners.local_owner_scope),
            (LEGACY_OWNER_TOKEN, owners.legacy_owner),
        ],
    )
}

/// Whether a migration defines the base schema or the server-scoped
/// permission overrides (which the engine only applies to remote endpoints).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationKind {
    Base,
    ServerPermissions,
}

/// One embedded, versioned migration file.
#[derive(Debug, Clone)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    /// SHA-256 of the raw embedded file (hex, lowercase). Computed before
    /// owner substitution so changing `owner.json` never looks like drift.
    pub checksum: String,
    pub kind: MigrationKind,
    /// DDL groups, with owner values already substituted.
    pub statements: Vec<String>,
}

struct MigrationFile {
    version: u32,
    name: &'static str,
    content: &'static str,
    kind: MigrationKind,
}

/// The `0003_substrate` file. Also exposed directly via
/// [`substrate_statements`] for callers that previously consumed the Rust
/// `SUBSTRATE_SCHEMA` constant; declared once so both paths embed the exact
/// same bytes.
const SUBSTRATE_MIGRATION: MigrationFile = MigrationFile {
    version: 3,
    name: "0003_substrate",
    content: include_str!("../../../../../config/migrations/0003_substrate.surql"),
    kind: MigrationKind::Base,
};

/// Base schema files, in `crate::schema::all_statements()` order.
const MIGRATION_FILES: &[MigrationFile] = &[
    MigrationFile { version: 1, name: "0001_base", content: include_str!("../../../../../config/migrations/0001_base.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 2, name: "0002_cognition", content: include_str!("../../../../../config/migrations/0002_cognition.surql"), kind: MigrationKind::Base },
    SUBSTRATE_MIGRATION,
    MigrationFile { version: 4, name: "0004_core", content: include_str!("../../../../../config/migrations/0004_core.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 5, name: "0005_mod", content: include_str!("../../../../../config/migrations/0005_mod.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 6, name: "0006_company_os", content: include_str!("../../../../../config/migrations/0006_company_os.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 7, name: "0007_skill", content: include_str!("../../../../../config/migrations/0007_skill.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 8, name: "0008_evolution", content: include_str!("../../../../../config/migrations/0008_evolution.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 9, name: "0009_capability", content: include_str!("../../../../../config/migrations/0009_capability.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 10, name: "0010_workflow", content: include_str!("../../../../../config/migrations/0010_workflow.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 11, name: "0011_assistant", content: include_str!("../../../../../config/migrations/0011_assistant.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 12, name: "0012_learning", content: include_str!("../../../../../config/migrations/0012_learning.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 13, name: "0013_group_graph", content: include_str!("../../../../../config/migrations/0013_group_graph.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 14, name: "0014_graph", content: include_str!("../../../../../config/migrations/0014_graph.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 15, name: "0015_project_domain", content: include_str!("../../../../../config/migrations/0015_project_domain.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 16, name: "0016_artifact", content: include_str!("../../../../../config/migrations/0016_artifact.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 17, name: "0017_event", content: include_str!("../../../../../config/migrations/0017_event.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 18, name: "0018_proactive", content: include_str!("../../../../../config/migrations/0018_proactive.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 19, name: "0019_execution", content: include_str!("../../../../../config/migrations/0019_execution.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 20, name: "0020_surrealdb4_agentic", content: include_str!("../../../../../config/migrations/0020_surrealdb4_agentic.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 21, name: "0021_unification", content: include_str!("../../../../../config/migrations/0021_unification.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 22, name: "0022_delegation", content: include_str!("../../../../../config/migrations/0022_delegation.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 23, name: "0023_facade_operations", content: include_str!("../../../../../config/migrations/0023_facade_operations.surql"), kind: MigrationKind::Base },
    MigrationFile { version: 24, name: "0024_durability", content: include_str!("../../../../../config/migrations/0024_durability.surql"), kind: MigrationKind::Base },
];

/// Server-scoped permission overrides, applied only by remote engines.
const SERVER_PERMISSIONS_FILE: MigrationFile = MigrationFile {
    version: 99,
    name: "0099_server_permissions",
    content: include_str!("../../../../../config/migrations/0099_server_permissions.surql"),
    kind: MigrationKind::ServerPermissions,
};

/// Split an embedded migration file into its statement groups.
///
/// The leading chunk is the file header comment and is discarded.
fn split_statements(file: &'static str) -> impl Iterator<Item = &'static str> {
    file.split(STATEMENT_SEPARATOR).skip(1)
}

/// Highest base migration version embedded in this binary.
///
/// Backup compatibility (`schema::SCHEMA_REVISION`) is derived from this
/// value so adding a migration always advances the revision; a separately
/// maintained constant could silently lag behind on-disk layout changes.
pub const fn latest_base_migration_version() -> u32 {
    let mut latest = 0;
    let mut index = 0;
    while index < MIGRATION_FILES.len() {
        let version = MIGRATION_FILES[index].version;
        if version > latest {
            latest = version;
        }
        index += 1;
    }
    latest
}

/// Statement groups from one embedded base migration, by version.
///
/// Used by legacy `execution_schema` consumers so their DDL comes from the
/// same `.surql` file the migration runner applies.
pub fn statements_for_version(version: u32) -> Vec<&'static str> {
    MIGRATION_FILES
        .iter()
        .find(|file| file.version == version)
        .map(|file| split_statements(file.content).collect())
        .unwrap_or_default()
}

/// All base-schema DDL statement groups, in `all_statements()` order.
///
/// This is the single source of truth behind `schema::all_statements()`; the
/// returned strings preserve the historical statement sequence byte-for-byte.
pub fn migration_statements() -> Vec<&'static str> {
    MIGRATION_FILES
        .iter()
        .flat_map(|file| split_statements(file.content))
        .collect()
}

/// DDL statement groups for server-scoped permission overrides.
///
/// Applied last, after all base-schema migration groups.
pub fn server_permissions_statements() -> Vec<&'static str> {
    split_statements(SERVER_PERMISSIONS_FILE.content).collect()
}

/// The five statement groups formerly exposed as `schema::SUBSTRATE_SCHEMA`.
///
/// These are the exact groups embedded from `0003_substrate.surql`, in file
/// order. No owner substitution is applied: the former Rust constant carried
/// the file's literals verbatim, and callers executing them one-by-one must
/// see identical DDL.
pub fn substrate_statements() -> Vec<&'static str> {
    split_statements(SUBSTRATE_MIGRATION.content).collect()
}

/// Load every embedded migration, computing checksums and substituting owner
/// values. Sorted by version; the server-permissions file is last (99).
pub fn migrations(owners: OwnerConfig<'_>) -> Vec<Migration> {
    MIGRATION_FILES
        .iter()
        .chain(std::iter::once(&SERVER_PERMISSIONS_FILE))
        .map(|file| Migration {
            version: file.version,
            name: file.name,
            checksum: sha256_hex(file.content.as_bytes()),
            kind: file.kind,
            statements: split_statements(file.content)
                .map(|statement| apply_owner_values(statement, owners))
                .collect(),
        })
        .collect()
}

/// A row read from the store's `schema_version` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedMigration {
    pub version: u32,
    pub name: String,
    pub checksum: String,
}

/// Why starting up would be unsafe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationDrift {
    ChecksumChanged {
        version: u32,
        name: String,
        expected: String,
        recorded: String,
    },
    NameChanged {
        version: u32,
        expected: String,
        recorded: String,
    },
    UnknownVersion(u32),
}

impl fmt::Display for MigrationDrift {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MigrationDrift::ChecksumChanged {
                version,
                name,
                expected,
                recorded,
            } => write!(
                formatter,
                "migration {version} (`{name}`) changed after it was applied: expected checksum {expected}, database records {recorded}"
            ),
            MigrationDrift::NameChanged {
                version,
                expected,
                recorded,
            } => write!(
                formatter,
                "migration {version} was renamed: expected `{expected}`, database records `{recorded}`"
            ),
            MigrationDrift::UnknownVersion(version) => write!(
                formatter,
                "the database records migration version {version}, which this binary does not contain (a downgrade?)"
            ),
        }
    }
}

/// Fail before touching the schema if any recorded migration disagrees with
/// the embedded file. This is the append-only guarantee for migration files.
pub fn verify_applied_migrations(
    applied: &[AppliedMigration],
    embedded: &[Migration],
) -> Result<(), MigrationDrift> {
    for row in applied {
        let Some(migration) = embedded.iter().find(|migration| migration.version == row.version)
        else {
            return Err(MigrationDrift::UnknownVersion(row.version));
        };
        if row.name != migration.name {
            return Err(MigrationDrift::NameChanged {
                version: row.version,
                expected: migration.name.to_string(),
                recorded: row.name.clone(),
            });
        }
        if !row.checksum.eq_ignore_ascii_case(&migration.checksum) {
            return Err(MigrationDrift::ChecksumChanged {
                version: row.version,
                name: migration.name.to_string(),
                expected: migration.checksum.clone(),
                recorded: row.checksum.clone(),
            });
        }
    }
    Ok(())
}

/// Embedded migrations that have not been recorded yet, in version order.
pub fn pending_migrations<'a>(
    applied: &'a [AppliedMigration],
    embedded: &'a [Migration],
) -> Vec<&'a Migration> {
    embedded
        .iter()
        .filter(|migration| !applied.iter().any(|row| row.version == migration.version))
        .collect()
}

// Minimal SHA-256 implementation. The workspace already declares `sha2`, but
// this crate intentionally has no dependencies (it is embedded by several
// tools), and migration checksums must never depend on a feature flag.

#[allow(clippy::unreadable_literal)]
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
    0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
    0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
    0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
    0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
    0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state = [
        0x6a09e667u32, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&(data.len() as u64).wrapping_mul(8).to_be_bytes());

    for block in padded.chunks_exact(64) {
        let mut words = [0u32; 64];
        for (index, word) in words.iter_mut().enumerate().take(16) {
            let offset = index * 4;
            *word = u32::from_be_bytes([
                block[offset],
                block[offset + 1],
                block[offset + 2],
                block[offset + 3],
            ]);
        }
        for index in 16..64 {
            let left = words[index - 15];
            let right = words[index - 2];
            let small_0 = left.rotate_right(7) ^ left.rotate_right(18) ^ (left >> 3);
            let small_1 = right.rotate_right(17) ^ right.rotate_right(19) ^ (right >> 10);
            words[index] = words[index - 16]
                .wrapping_add(small_0)
                .wrapping_add(words[index - 7])
                .wrapping_add(small_1);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for index in 0..64 {
            let big_1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let temp_1 = h
                .wrapping_add(big_1)
                .wrapping_add(choose)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(words[index]);
            let big_0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp_2 = big_0.wrapping_add(majority);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp_1);
            d = c;
            c = b;
            b = a;
            a = temp_1.wrapping_add(temp_2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256(data);
    let mut text = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The `.surql` files replaced the old Rust literals one-for-one: 213 base
    /// statement groups (of which five are the former `SUBSTRATE_SCHEMA`) plus
    /// one server-permissions group. Pinning the counts catches accidental
    /// file deletions or duplicate separators.
    #[test]
    fn migration_statement_counts_are_stable() {
        assert_eq!(migration_statements().len(), 220);
        assert_eq!(substrate_statements().len(), 5);
        assert_eq!(server_permissions_statements().len(), 1);
    }

    #[test]
    fn substrate_statements_match_the_embedded_migration() {
        let substrate = substrate_statements();
        assert_eq!(substrate.len(), 5);

        // All five groups appear, in order, in the full base-schema sequence.
        let all = migration_statements();
        let mut cursor = 0;
        for group in &substrate {
            let position = all[cursor..]
                .iter()
                .position(|statement| *statement == *group)
                .expect("substrate group missing from embedded migrations");
            cursor += position + 1;
        }

        // Each historical group is still represented by its defining DDL.
        for definition in [
            "DEFINE FIELD IF NOT EXISTS trigger_when",
            "DEFINE INDEX IF NOT EXISTS memory_item_hnsw",
            "DEFINE TABLE IF NOT EXISTS linked_to",
            "DEFINE TABLE IF NOT EXISTS corroborated_by",
            "DEFINE FIELD IF NOT EXISTS payload ON TABLE memory_blackboard",
        ] {
            assert!(
                substrate.iter().any(|statement| statement.contains(definition)),
                "substrate groups are missing `{definition}`"
            );
        }
    }

    #[test]
    fn migration_statements_define_key_tables() {
        let all: Vec<&'static str> = migration_statements()
            .into_iter()
            .chain(server_permissions_statements())
            .collect();
        for definition in [
            "DEFINE TABLE IF NOT EXISTS memory_item",
            "DEFINE TABLE IF NOT EXISTS session_peer",
            "DEFINE TABLE IF NOT EXISTS phoenix_project",
        ] {
            assert!(
                all.iter().any(|statement| statement.contains(definition)),
                "migrations are missing `{definition}`"
            );
        }
    }

    #[test]
    fn migration_statements_have_deterministic_order() {
        let first = migrations(OwnerConfig::defaults());
        let second = migrations(OwnerConfig::defaults());
        let versions: Vec<u32> = first.iter().map(|migration| migration.version).collect();
        assert_eq!(versions, (1..=24).chain(std::iter::once(99)).collect::<Vec<_>>());
        for (left, right) in first.iter().zip(second.iter()) {
            assert_eq!(left.name, right.name);
            assert_eq!(left.statements, right.statements);
        }
        assert_eq!(migration_statements(), migration_statements());
        assert_eq!(server_permissions_statements(), server_permissions_statements());
    }

    #[test]
    fn schema_revision_tracks_the_latest_embedded_migration() {
        assert_eq!(
            latest_base_migration_version(),
            MIGRATION_FILES.iter().map(|file| file.version).max().unwrap()
        );
        assert_eq!(crate::schema::SCHEMA_REVISION, latest_base_migration_version());
    }

    #[test]
    fn statements_for_version_returns_only_the_requested_migration() {
        let execution = statements_for_version(19);
        assert_eq!(execution.len(), 2);
        assert!(execution
            .iter()
            .any(|group| group.contains("DEFINE TABLE IF NOT EXISTS side_effect")));
        assert!(statements_for_version(u32::MAX).is_empty());
    }

    #[test]
    fn migration_statement_groups_are_not_empty() {
        for (index, statement) in migration_statements().iter().enumerate() {
            assert!(
                !statement.trim().is_empty(),
                "base statement group {index} is empty"
            );
        }
        for (index, statement) in server_permissions_statements().iter().enumerate() {
            assert!(
                !statement.trim().is_empty(),
                "server permissions statement group {index} is empty"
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

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"phoenix"),
            "03a8f0dd8edb33781a836ac497800b5f9c5c47c2ddbfd0f89581140589725a85"
        );
    }

    #[test]
    fn embedded_migrations_have_unique_versions_and_stable_checksums() {
        let first = migrations(OwnerConfig::defaults());
        let second = migrations(OwnerConfig::defaults());
        assert_eq!(first.len(), MIGRATION_FILES.len() + 1);
        let mut versions = BTreeSet::new();
        for migration in &first {
            assert!(versions.insert(migration.version));
            assert_eq!(migration.checksum.len(), 64);
            assert!(migration.checksum.bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert!(!migration.statements.is_empty());
        }
        for (left, right) in first.iter().zip(second.iter()) {
            assert_eq!(left.version, right.version);
            assert_eq!(left.checksum, right.checksum);
            assert_eq!(left.statements, right.statements);
        }
    }

    #[test]
    fn checksums_do_not_depend_on_owner_values() {
        let defaults = migrations(OwnerConfig::defaults());
        let customized = migrations(OwnerConfig {
            local_owner_scope: "team-a",
            legacy_owner: "old-team",
        });
        for (left, right) in defaults.iter().zip(customized.iter()) {
            assert_eq!(left.checksum, right.checksum);
        }
        assert!(customized[0]
            .statements
            .iter()
            .any(|statement| statement.contains("'team-a'")));
    }

    #[test]
    fn default_owner_values_leave_statements_byte_identical() {
        for statement in migration_statements()
            .into_iter()
            .chain(server_permissions_statements())
        {
            assert_eq!(apply_owner_values(statement, OwnerConfig::defaults()), statement);
        }
    }

    #[test]
    fn owner_values_and_placeholders_are_substituted_once() {
        let statement = "DEFAULT 'local-user' AND DEFAULT '__legacy__' \
                         AND DEFAULT '__PHOENIX_OWNER__' AND DEFAULT '__PHOENIX_LEGACY_OWNER__';";
        let output = apply_owner_values(
            statement,
            OwnerConfig {
                local_owner_scope: "custom-owner",
                legacy_owner: "old-owner",
            },
        );
        assert_eq!(output.matches("'custom-owner'").count(), 2);
        assert_eq!(output.matches("'old-owner'").count(), 2);
        assert!(!output.contains("'local-user'"));
        assert!(!output.contains("'__legacy__'"));
        assert!(!output.contains(OWNER_TOKEN));
        assert!(!output.contains(LEGACY_OWNER_TOKEN));

        // A replacement value that resembles the old literal must not be
        // rewritten on a second pass.
        let output = apply_owner_values(
            "DEFAULT 'local-user';",
            OwnerConfig {
                local_owner_scope: "custom-owner",
                legacy_owner: "local-user",
            },
        );
        assert_eq!(output, "DEFAULT 'custom-owner';");
    }

    #[test]
    fn owner_config_validation_rejects_unsafe_values() {
        assert!(OwnerConfig::defaults().validate().is_ok());
        let owners = OwnerConfig {
            local_owner_scope: "owner's",
            legacy_owner: "__legacy__",
        };
        assert!(owners.validate().is_err());
        let owners = OwnerConfig {
            local_owner_scope: "",
            legacy_owner: "__legacy__",
        };
        assert!(owners.validate().is_err());
        let owners = OwnerConfig {
            local_owner_scope: "same",
            legacy_owner: "same",
        };
        assert!(owners.validate().is_err());
    }

    #[test]
    fn checksum_and_version_drift_is_detected_before_any_write() {
        let all = migrations(OwnerConfig::defaults());
        let applied: Vec<AppliedMigration> = all
            .iter()
            .map(|migration| AppliedMigration {
                version: migration.version,
                name: migration.name.to_string(),
                checksum: migration.checksum.clone(),
            })
            .collect();

        assert!(verify_applied_migrations(&applied, &all).is_ok());
        assert!(pending_migrations(&applied, &all).is_empty());
        assert_eq!(pending_migrations(&[], &all).len(), all.len());

        let mut changed = applied.clone();
        changed[0].checksum = "deadbeef".into();
        assert!(matches!(
            verify_applied_migrations(&changed, &all),
            Err(MigrationDrift::ChecksumChanged { version: 1, .. })
        ));

        changed[0].checksum = all[0].checksum.clone();
        changed[0].name = "renamed".into();
        assert!(matches!(
            verify_applied_migrations(&changed, &all),
            Err(MigrationDrift::NameChanged { version: 1, .. })
        ));

        changed[0].name = all[0].name.to_string();
        changed.push(AppliedMigration {
            version: 9999,
            name: "ghost".into(),
            checksum: "0".into(),
        });
        assert!(matches!(
            verify_applied_migrations(&changed, &all),
            Err(MigrationDrift::UnknownVersion(9999))
        ));
    }
}
