//! Versioned, compile-time embedded SurrealDB schema migrations.
//!
//! The DDL now lives solely in `.surql` files under `migrations/` (crate root).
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
//!
//! ## Auditable checksum re-baseline (HC-10 / S-16)
//!
//! Commit `affd903` replaced the historical quoted owner literals in seven
//! `.surql` files with `__PHOENIX_OWNER__` / `__PHOENIX_LEGACY_OWNER__`
//! tokens. The substituted DDL is byte-identical to the old DDL when the
//! configured owners are the defaults, but the *raw file* checksums changed,
//! so existing datastores would fail [`verify_applied_migrations`] forever.
//!
//! Re-baselining is never silent. It requires the explicit opt-in
//! `PHOENIX_MIGRATION_REBASELINE=1` and is only offered when an applied row's
//! checksum is the exact SHA-256 of the known pre-token file bytes (listed in
//! `LEGACY_TOKEN_CHECKSUMS`). Migration [`REBASELINE_MIGRATION_VERSION`]
//! then performs a narrow `UPDATE schema_version SET checksum = ...` guarded
//! by both the old checksum and the migration name: no data row is touched,
//! so table row counts are unchanged by construction. Any other checksum,
//! rename or unknown version still fails closed.
//!
//! ## W2 consolidation files (phase 0/1, staged)
//!
//! - `0026_project_unification` - `migration_attestation` ledger plus
//!   owner-scoped grants on every canonical `phoenix_project*` table. The typed
//!   legacy-row copy stays in code behind the explicit consolidation flags.
//! - `0027_audit_unification` - owner/source `audit_source_cursor` backfill
//!   from `MAX(source_sequence)` with a typed collision guard; the global
//!   `audit_cursor:global` row is not touched.
//! - `0028_proactive_cursor_unification` - per-owner cursor seeding from the
//!   global proactive cursor; read-only against the global table.
//! - `0029_canonical_dto_fields` - owner/state index on `phoenix_project`. The
//!   serde-defaulted DTO columns already exist in `0001_base`, so no column is
//!   rewritten and no data is lost.
//! - `0031_project_permissions` - intentionally absent: the grants live in
//!   0026, so the cross-tenant fix lands with the first file and is never
//!   double-defined.
//! - `0030` destructive drop is deliberately absent until cutover phase 6.
//!
//! These files are staged in `CONSOLIDATION_MIGRATION_FILES`, not yet in the
//! boot set: applying data migrations requires the explicit `CONSOLIDATION_*`
//! opt-ins and a captured attestation. `consolidation_migrations` embeds them
//! with the same checksum/substitution rules so their pins stay verifiable by
//! read-only tests.
//!
//! ## W3 boot wiring
//!
//! The engine applies the staged files only when `PHOENIX_STORAGE_CONSOLIDATION`
//! is exactly `1`, after the normal migrations and their checksum verification.
//! [`all_embedded_migrations`] lets that verification recognise recorded
//! staged versions even while the opt-in is off, so a staged row is never
//! reported as an unknown version or silently ignored. [`CONSOLIDATION_ATTESTATION_TARGETS`]
//! enumerates the (version, table) pairs the boot path asserts through
//! `fn::phoenix::assert_migration_attestation` before it applies any data DDL.

use std::fmt;
use std::fmt::Write as _;

/// Token that is replaced with the configured local owner value.
pub const OWNER_TOKEN: &str = "__PHOENIX_OWNER__";

/// Token that is replaced with the configured legacy owner value.
pub const LEGACY_OWNER_TOKEN: &str = "__PHOENIX_LEGACY_OWNER__";

/// Built-in fallback for `config/owner.json::local_owner_scope`.
pub const DEFAULT_LOCAL_OWNER: &str = "local-user";

/// Built-in fallback for `config/owner.json::legacy_owner`.
pub const DEFAULT_LEGACY_OWNER: &str = "__legacy__";

/// Environment opt-in for the one-shot checksum re-baseline. Anything other
/// than the exact value `1` leaves strict drift checking in force.
pub const REBASELINE_ENV: &str = "PHOENIX_MIGRATION_REBASELINE";

/// Migration that rewrites only the checksum fields of the eight files whose
/// DDL was rewritten. It is generated from the embedded files so
/// the new checksums cannot be transcribed incorrectly.
pub const REBASELINE_MIGRATION_VERSION: u32 = 25;
pub const REBASELINE_MIGRATION_NAME: &str = "0025_checksum_rebaseline";
const OWNER_SCOPED_AUDIT_MIGRATION_CHECKSUM: &str =
    "4a945c8e7bd5f4df71cd9fd808c271bbcfbe08d0b81928e73ebc83f604604bff";

/// Explicit opt-ins for the W2 consolidation/dual-write window. The two legacy
/// flags require the exact value `1`; anything else (including unset) leaves
/// the canonical-only path in force.
pub const CONSOLIDATION_WRITE_LEGACY_ENV: &str = "PHOENIX_CONSOLIDATION_WRITE_LEGACY";
pub const CONSOLIDATION_READ_LEGACY_ENV: &str = "PHOENIX_CONSOLIDATION_READ_LEGACY";
pub const CONSOLIDATION_ALLOW_UNSCOPED_ENV: &str = "PHOENIX_CONSOLIDATION_ALLOW_UNSCOPED";

/// The safe default for `PHOENIX_CONSOLIDATION_ALLOW_UNSCOPED`: unscoped access
/// is off. An env var alone never grants it; unscoped reads/writes also require
/// the `storage.admin.unscoped` capability, so a loose value cannot open a
/// cross-tenant path.
pub const CONSOLIDATION_ALLOW_UNSCOPED_DISABLED_VALUE: &str = "0";

/// Explicit boot opt-in for the staged 0026-0029 consolidation files. Only the
/// exact value `1` enables them; unset or any other value leaves them staged.
/// Unlike the re-baseline opt-in this one is *repeatable*: the staged files are
/// idempotent and every boot still verifies their recorded checksums.
pub const CONSOLIDATION_BOOT_ENV: &str = "PHOENIX_STORAGE_CONSOLIDATION";

/// Pure form of the boot opt-in, so tests can pin the exact-value semantics
/// without touching process-global environment state.
pub fn consolidation_enabled(value: Option<&str>) -> bool {
    value == Some("1")
}

/// Whether this process explicitly enabled the staged consolidation boot.
pub fn consolidation_boot_enabled() -> bool {
    consolidation_enabled(std::env::var(CONSOLIDATION_BOOT_ENV).ok().as_deref())
}

/// Explicit opt-in for running data backfills during boot. Unset means a boot
/// applies pure DDL only: the data groups listed in [`DATA_BACKFILL_GROUPS`]
/// are recorded as pending in `schema_backfill` and run from the release step
/// (`phoenix db migrate`) instead. Only the exact value `1` enables them.
pub const DATA_BACKFILL_ENV: &str = "PHOENIX_SCHEMA_DATA_BACKFILLS";

/// Pure form of the backfill opt-in, so tests can pin the exact-value
/// semantics without touching process-global environment state.
pub fn data_backfills_requested(value: Option<&str>) -> bool {
    value == Some("1")
}

/// Whether this process explicitly enabled boot-time data backfills.
pub fn data_backfills_enabled() -> bool {
    data_backfills_requested(std::env::var(DATA_BACKFILL_ENV).ok().as_deref())
}

/// Statement groups that mutate data rather than define schema, as
/// `(migration version, index into Migration::statements)`.
///
/// Boot only runs *reviewed* data groups: every group in the boot migration
/// set whose first top-level statement is `UPDATE` must be listed here or
/// recorded as an already-applied exception in `REVIEWED_BOOT_DATA_GROUPS`
/// (the `every_boot_time_data_group_is_classified_or_reviewed` test enforces
/// this). Listed groups are kept out of the unconditional boot path: the
/// per-group `schema_backfill` ledger records them as pending and
/// `phoenix db migrate` runs them as an explicit release step. New data groups
/// must be ledgered here rather than silently riding along with boot DDL.
/// Entries are never renumbered; an entry is removed only when its group is
/// shown to carry DDL that a fresh database needs (see the note in the list),
/// because the group then belongs in the boot path.
pub const DATA_BACKFILL_GROUPS: &[(u32, usize)] = &[
    // 0004_core groups 1 and 35, and 0016_artifact group 0, are deliberately
    // absent: their `UPDATE ...` legacy defaults share a statement group with
    // table/field DDL (`thread`, `mcp_task`, `capability_doc`, artifact
    // lineage). Deferring them also deferred that DDL on a fresh database, so
    // they stay in the boot path; the UPDATEs are idempotent.
    // 0101_task_legacy_defaults: full `task` backfill + checksum rebaseline.
    (101, 0),
    // 0113_memory_item_defaults: fills NONE pillar/category/trust.
    (113, 0),
    // 0120_desktop_record_privacy_backfill: redacts text, chords and titles
    // already written by the first desktop control revision.
    (120, 0),
];

/// Boot migration groups that mutate data but are already applied, so they
/// cannot be moved to [`DATA_BACKFILL_GROUPS`]: the backfill ledger only
/// defers groups that have not run yet. Each entry is
/// `(migration version, group index, why it stays in the boot path)`.
/// Mixed DDL+data groups belong here rather than in the backfill list,
/// because deferring them would also defer their DDL on a fresh database.
#[cfg(test)]
const REVIEWED_BOOT_DATA_GROUPS: &[(u32, usize, &str)] = &[
    (
        110,
        0,
        "mixed DDL+owner backfill, already applied; splitting would violate append-only",
    ),
    (111, 1, "search_text recompute, idempotent, already applied"),
];

/// One deferred data group: where it lives and the SQL to run.
#[derive(Debug, Clone)]
pub struct DataBackfill {
    pub version: u32,
    /// Index into the migration's statement groups.
    pub group_index: usize,
    pub name: &'static str,
    pub statement: String,
}

/// Every data backfill group in the boot migration set, with owner values
/// substituted exactly like the migration runner does. Used by the release
/// step to execute groups that a boot recorded as pending.
pub fn data_backfills(owners: OwnerConfig<'_>) -> Vec<DataBackfill> {
    let mut backfills = Vec::with_capacity(DATA_BACKFILL_GROUPS.len());
    for migration in migrations(owners) {
        for (group_index, statement) in migration.statements.iter().enumerate() {
            if !DATA_BACKFILL_GROUPS.contains(&(migration.version, group_index)) {
                continue;
            }
            backfills.push(DataBackfill {
                version: migration.version,
                group_index,
                name: migration.name,
                statement: statement.clone(),
            });
        }
    }
    backfills
}

/// Resolve one `(version, group index)` from the embedded boot migration set,
/// whether or not the group is still classified as a data backfill.
///
/// A database created while a group was deferred keeps a `pending` row in
/// `schema_backfill` even after a later binary reclassifies the group into the
/// boot path (mixed DDL+data groups must run at boot). The release step still
/// has to drain that row: boot statements are idempotent by design, so the
/// group runs once more and is recorded applied. `None` means the version or
/// the group no longer exists in the boot set at all - a genuinely unknown
/// ledger reference.
pub fn data_backfill_group(
    version: u32,
    group_index: usize,
    owners: OwnerConfig<'_>,
) -> Option<DataBackfill> {
    migrations(owners)
        .into_iter()
        .find(|migration| migration.version == version)
        .and_then(|migration| {
            migration
                .statements
                .get(group_index)
                .map(|statement| DataBackfill {
                    version: migration.version,
                    group_index,
                    name: migration.name,
                    statement: statement.clone(),
                })
        })
}

/// Exact SHA-256 checksums of the *pre-change* bytes of the files whose DDL
/// was rewritten. Version 21 was additionally changed to add `owner_id` to
/// `unification_audit` (S-07); its pin is the original file at `55c66da^`.
/// Derived by replacing `__PHOENIX_LEGACY_OWNER__` with
/// `__legacy__` and `__PHOENIX_OWNER__` with `local-user` in the current file;
/// the re-baseline path refuses any other recorded value. These are audit
/// pins, not install-specific values: they describe the released DDL bytes.
const LEGACY_TOKEN_CHECKSUMS: &[(u32, &str)] = &[
    (
        1,
        "803fb0ca995971069b3da1b8eaecead99e776603b12fa89465bd463c9b53fb75",
    ),
    (
        2,
        "ebb715a92208fdf55d88a1c3bdb3e1315a38e4c887fc75e13f1176cfb455dc3d",
    ),
    (
        3,
        "ad03be35b87b851c30c40aa253d71055604ebcc1e4b46d8a9f444887513b8bcf",
    ),
    (
        4,
        "c04f65d1f51801aebe242e3630cde8a99bf70a5472b20edbe21f1641c6e3d721",
    ),
    (
        14,
        "7eecf54aac8da93f66cdab505eb2990e97a8e8dc003c34c7641ff100dee5e5d7",
    ),
    (
        20,
        "d242d844919f5954909a619d17bb1bdf49cda733d9e23f2d7224cb795571fec0",
    ),
    (
        22,
        "4ce1cbfa86e275c30fd2b9646b08119b7cc8c93d6bb138dd9061bfb537bf470e",
    ),
];
const LEGACY_AUDIT_DDL_CHECKSUM: &str =
    "b74ee081faad524b2e391211add6ccad12595ddceeaeae6c9277906f4ec2125f";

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
/// Seven checked-in `.surql` files carry the explicit `__PHOENIX_*` tokens;
/// the historical quoted literals `'local-user'` and `'__legacy__'` are still
/// honoured so older or third-party migration files keep working.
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
    /// For the seven owner-token migrations, the audited checksum of the exact
    /// pre-token file bytes. `None` for every other migration. Only this value
    /// may be re-baselined, and only with the explicit env opt-in.
    pub legacy_checksum: Option<String>,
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
    content: include_str!("../migrations/0003_substrate.surql"),
    kind: MigrationKind::Base,
};

/// Base schema files, in `crate::schema::all_statements()` order.
const MIGRATION_FILES: &[MigrationFile] = &[
    MigrationFile {
        version: 1,
        name: "0001_base",
        content: include_str!("../migrations/0001_base.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 2,
        name: "0002_cognition",
        content: include_str!("../migrations/0002_cognition.surql"),
        kind: MigrationKind::Base,
    },
    SUBSTRATE_MIGRATION,
    MigrationFile {
        version: 4,
        name: "0004_core",
        content: include_str!("../migrations/0004_core.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 5,
        name: "0005_mod",
        content: include_str!("../migrations/0005_mod.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 6,
        name: "0006_company_os",
        content: include_str!("../migrations/0006_company_os.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 7,
        name: "0007_skill",
        content: include_str!("../migrations/0007_skill.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 8,
        name: "0008_evolution",
        content: include_str!("../migrations/0008_evolution.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 9,
        name: "0009_capability",
        content: include_str!("../migrations/0009_capability.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 10,
        name: "0010_workflow",
        content: include_str!("../migrations/0010_workflow.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 11,
        name: "0011_assistant",
        content: include_str!("../migrations/0011_assistant.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 12,
        name: "0012_learning",
        content: include_str!("../migrations/0012_learning.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 13,
        name: "0013_group_graph",
        content: include_str!("../migrations/0013_group_graph.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 14,
        name: "0014_graph",
        content: include_str!("../migrations/0014_graph.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 15,
        name: "0015_project_domain",
        content: include_str!("../migrations/0015_project_domain.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 16,
        name: "0016_artifact",
        content: include_str!("../migrations/0016_artifact.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 17,
        name: "0017_event",
        content: include_str!("../migrations/0017_event.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 18,
        name: "0018_proactive",
        content: include_str!("../migrations/0018_proactive.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 19,
        name: "0019_execution",
        content: include_str!("../migrations/0019_execution.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 20,
        name: "0020_surrealdb4_agentic",
        content: include_str!("../migrations/0020_surrealdb4_agentic.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 21,
        name: "0021_unification",
        content: include_str!("../migrations/0021_unification.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 22,
        name: "0022_delegation",
        content: include_str!("../migrations/0022_delegation.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 23,
        name: "0023_facade_operations",
        content: include_str!("../migrations/0023_facade_operations.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 24,
        name: "0024_durability",
        content: include_str!("../migrations/0024_durability.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 100,
        name: "0100_usage_cost_micros_optional",
        content: include_str!("../migrations/0100_usage_cost_micros_optional.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 101,
        name: "0101_task_legacy_defaults",
        content: include_str!("../migrations/0101_task_legacy_defaults.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 102,
        name: "0102_bot_settings",
        content: include_str!("../migrations/0102_bot_settings.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 103,
        name: "0103_runtime_config",
        content: include_str!("../migrations/0103_runtime_config.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 104,
        name: "0104_index_optimization",
        content: include_str!("../migrations/0104_index_optimization.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 105,
        name: "0105_agent_workspace",
        content: include_str!("../migrations/0105_agent_workspace.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 106,
        name: "0106_scheduled_job_keyset_index",
        content: include_str!("../migrations/0106_scheduled_job_keyset_index.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 107,
        name: "0107_index_cleanup",
        content: include_str!("../migrations/0107_index_cleanup.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 108,
        name: "0108_index_gap_fill",
        content: include_str!("../migrations/0108_index_gap_fill.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 109,
        name: "0109_permissions_hardening",
        content: include_str!("../migrations/0109_permissions_hardening.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 110,
        name: "0110_schema_typing",
        content: include_str!("../migrations/0110_schema_typing.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 111,
        name: "0111_search_text_defaults",
        content: include_str!("../migrations/0111_search_text_defaults.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 112,
        name: "0112_memory_fact_schemafull",
        content: include_str!("../migrations/0112_memory_fact_schemafull.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 113,
        name: "0113_memory_item_defaults",
        content: include_str!("../migrations/0113_memory_item_defaults.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 114,
        name: "0114_subagent_tables",
        content: include_str!("../migrations/0114_subagent_tables.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 115,
        name: "0115_swarm_tables",
        content: include_str!("../migrations/0115_swarm_tables.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 116,
        name: "0116_evolution_decision_audit",
        content: include_str!("../migrations/0116_evolution_decision_audit.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 117,
        name: "0117_reapply_deferred_schema_ddl",
        content: include_str!("../migrations/0117_reapply_deferred_schema_ddl.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 118,
        name: "0118_plan_revision_unique",
        content: include_str!("../migrations/0118_plan_revision_unique.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 119,
        name: "0119_desktop_embodiment",
        content: include_str!("../migrations/0119_desktop_embodiment.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 120,
        name: "0120_desktop_record_privacy_backfill",
        content: include_str!("../migrations/0120_desktop_record_privacy_backfill.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 121,
        name: "0121_remove_unused_computed_fields",
        content: include_str!("../migrations/0121_remove_unused_computed_fields.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 122,
        name: "0122_subagent_batch_cancelled_counter",
        content: include_str!("../migrations/0122_subagent_batch_cancelled_counter.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 123,
        name: "0123_run_lease",
        content: include_str!("../migrations/0123_run_lease.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 124,
        name: "0124_proactive_project_scope",
        content: include_str!("../migrations/0124_proactive_project_scope.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 125,
        name: "0125_proactive_dispatch_marker",
        content: include_str!("../migrations/0125_proactive_dispatch_marker.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 126,
        name: "0126_bot_learning",
        content: include_str!("../migrations/0126_bot_learning.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 127,
        name: "0127_provider_key",
        content: include_str!("../migrations/0127_provider_key.surql"),
        kind: MigrationKind::Base,
    },
];

/// Server-scoped permission overrides, applied only by remote engines.
const SERVER_PERMISSIONS_FILE: MigrationFile = MigrationFile {
    version: 99,
    name: "0099_server_permissions",
    content: include_str!("../migrations/0099_server_permissions.surql"),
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
    let mut latest = REBASELINE_MIGRATION_VERSION;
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

fn migration_for_file(file: &MigrationFile, owners: OwnerConfig<'_>) -> Migration {
    let checksum = sha256_hex(file.content.as_bytes());
    Migration {
        version: file.version,
        name: file.name,
        legacy_checksum: legacy_token_checksum(file.version, file.content, &checksum),
        checksum,
        kind: file.kind,
        statements: split_statements(file.content)
            .map(|statement| apply_owner_values(statement, owners))
            .collect(),
    }
}

/// Rebuild the exact pre-token bytes of a migration file and accept the
/// re-baseline only when they match the audited SHA-256 pin. A file with any
/// *other* change never gets a free pass, even with the env opt-in set.
fn legacy_token_checksum(version: u32, content: &str, current_checksum: &str) -> Option<String> {
    if version == 21 {
        return (current_checksum == OWNER_SCOPED_AUDIT_MIGRATION_CHECKSUM)
            .then(|| LEGACY_AUDIT_DDL_CHECKSUM.to_string());
    }
    let (_, pinned) = LEGACY_TOKEN_CHECKSUMS
        .iter()
        .find(|(pinned_version, _)| *pinned_version == version)?;
    if !content.contains(OWNER_TOKEN) && !content.contains(LEGACY_OWNER_TOKEN) {
        return None;
    }
    let legacy = replace_once(
        content,
        &[
            (OWNER_TOKEN, DEFAULT_LOCAL_OWNER),
            (LEGACY_OWNER_TOKEN, DEFAULT_LEGACY_OWNER),
        ],
    );
    let derived = sha256_hex(legacy.as_bytes());
    if derived.eq_ignore_ascii_case(pinned) && !derived.eq_ignore_ascii_case(current_checksum) {
        Some(derived)
    } else {
        None
    }
}

/// One-shot migration that rewrites *only* the checksum column of the seven
/// audited `schema_version` rows. Every update is guarded by the old checksum
/// and the migration name, so no data row and no other migration can change.
fn rebaseline_migration(base: &[Migration]) -> Migration {
    let mut statements = Vec::new();
    // Version 21's audit-scope DDL is handled by additive migration 101. Keep
    // this synthetic migration byte-for-byte stable: deployed databases have
    // already recorded its seven owner-token checksum rewrites.
    for migration in base
        .iter()
        .filter(|migration| migration.legacy_checksum.is_some() && migration.version != 21)
    {
        let legacy = migration.legacy_checksum.as_ref().expect("filtered above");
        statements.push(format!(
            "-- audited owner-token checksum re-baseline for version {} ({})\n\
             UPDATE schema_version SET checksum = '{}' \
             WHERE version = {} AND name = '{}' AND checksum = '{}' AND checksum != '{}';",
            migration.version,
            migration.name,
            migration.checksum,
            migration.version,
            migration.name,
            legacy,
            migration.checksum,
        ));
    }
    let checksum = sha256_hex(statements.join("\n").as_bytes());
    Migration {
        version: REBASELINE_MIGRATION_VERSION,
        name: REBASELINE_MIGRATION_NAME,
        checksum,
        legacy_checksum: None,
        kind: MigrationKind::Base,
        statements,
    }
}

/// Load every embedded migration, computing checksums and substituting owner
/// values. Sorted by version: 99 is the server-permissions file; 100 and later
/// are additive base migrations that do not touch table permissions.
///
/// Includes the generated [`REBASELINE_MIGRATION_VERSION`] entry so an opt-in
/// upgrade can persist the corrected checksums instead of skipping drift.
pub fn migrations(owners: OwnerConfig<'_>) -> Vec<Migration> {
    let mut all: Vec<Migration> = MIGRATION_FILES
        .iter()
        .map(|file| migration_for_file(file, owners))
        .collect();
    let rebaseline = rebaseline_migration(&all);
    all.push(rebaseline);
    all.push(migration_for_file(&SERVER_PERMISSIONS_FILE, owners));
    all.sort_by_key(|migration| migration.version);
    all
}

/// Staged W2 migration files. Deliberately *not* in `MIGRATION_FILES`: these
/// migrations move data, so they must run from the opt-in code path only after
/// an `migration_attestation` capture, not as unconditional boot DDL. Keeping
/// them embedded here still makes their raw bytes compile-time visible and
/// their checksums pin-able.
const CONSOLIDATION_MIGRATION_FILES: &[MigrationFile] = &[
    MigrationFile {
        version: 26,
        name: "0026_project_unification",
        content: include_str!("../migrations/0026_project_unification.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 27,
        name: "0027_audit_unification",
        content: include_str!("../migrations/0027_audit_unification.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 28,
        name: "0028_proactive_cursor_unification",
        content: include_str!("../migrations/0028_proactive_cursor_unification.surql"),
        kind: MigrationKind::Base,
    },
    MigrationFile {
        version: 29,
        name: "0029_canonical_dto_fields",
        content: include_str!("../migrations/0029_canonical_dto_fields.surql"),
        kind: MigrationKind::Base,
    },
];

/// SHA-256 pins of the staged files as reviewed in W2 phase 0/1. Boot drift
/// checking keeps computing checksums from the embedded bytes; these pins let
/// review and read-only tests notice an edit to a staged file immediately.
#[cfg(test)]
const CONSOLIDATION_CHECKSUM_PINS: &[(u32, &str)] = &[
    (
        26,
        "ebb7b515362be9f222729faf7fca36f675d80b5ba0b4d4a39bfc35cad4ecfc49",
    ),
    (
        27,
        "d843c2f39c23829a3e76369bbb9ce10501b6ea0611de3fd642771e12907bf814",
    ),
    (
        28,
        "4fc1e02915a9658fa8539249103389c16228ad81ea08c9f3d29debda260f9bbe",
    ),
    (
        29,
        "773ab791ecd14acd1083986aacc443e8a6289fee76b18807fb96dcbcf91e70de",
    ),
];

/// Build the staged migrations with the same checksum and owner-substitution
/// rules as the boot set. Pure and DB-free: reads no flags and applies nothing.
/// There is intentionally no version 30 (destructive) or 31 (duplicate grants):
/// see the module docs above.
pub fn consolidation_migrations(owners: OwnerConfig<'_>) -> Vec<Migration> {
    CONSOLIDATION_MIGRATION_FILES
        .iter()
        .map(|file| migration_for_file(file, owners))
        .collect()
}

/// (migration version, tables) pairs whose rows the staged files touch. The
/// boot path calls `fn::phoenix::assert_migration_attestation(version, table,
/// owner)` for every pair and both configured owners before applying any data
/// DDL; a missing or ambiguous capture aborts startup. `migration_attestation`
/// itself is deliberately absent: version 26 creates that ledger, so no row
/// for it can predate the migration.
pub const CONSOLIDATION_ATTESTATION_TARGETS: &[(u32, &[&str])] = &[
    (
        26,
        &[
            "phoenix_project",
            "phoenix_project_decision",
            "phoenix_project_lock",
            "phoenix_project_lock_request",
            "phoenix_project_handoff",
            "phoenix_project_conflict",
            "phoenix_project_checkpoint",
            "phoenix_project_claim",
            "phoenix_project_evidence",
            "phoenix_project_approval",
            "phoenix_project_crew",
            "phoenix_project_presence",
            "phoenix_project_event",
            "phoenix_project_goal",
            "phoenix_project_trajectory",
        ],
    ),
    (27, &["audit_event", "audit_source_cursor"]),
    (
        28,
        &[
            "proactive_signal_inbox",
            "proactive_source_cursor",
            "proactive_owner_cursor",
        ],
    ),
    (29, &["phoenix_project"]),
];

/// Every embedded migration, including the staged consolidation files, for
/// *read-only* drift verification. This is intentionally separate from
/// [`migrations`], which is the boot/apply set: a recorded staged row must be
/// recognised (and checksum-verified) whether or not the boot opt-in is set.
pub fn all_embedded_migrations(owners: OwnerConfig<'_>) -> Vec<Migration> {
    let mut all = migrations(owners);
    all.extend(consolidation_migrations(owners));
    all.sort_by_key(|migration| migration.version);
    all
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
    /// The row carries the exact audited pre-token checksum, so a safe
    /// one-shot re-baseline is available but was not explicitly requested.
    RebaselineRequired {
        version: u32,
        name: String,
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
            MigrationDrift::RebaselineRequired {
                version,
                name,
                expected,
                recorded,
            } => write!(
                formatter,
                "migration {version} (`{name}`) uses the audited pre-token checksum {recorded}; \
                 the current file checksum is {expected}. Phoenix refuses to skip this drift silently: \
                 after confirming table row counts are unchanged, set {REBASELINE_ENV}=1 for one start \
                 to record the new checksums via migration {REBASELINE_MIGRATION_VERSION}. \
                 That migration only updates schema_version.checksum rows guarded by the old checksum and name."
            ),
            MigrationDrift::UnknownVersion(version) => write!(
                formatter,
                "the database records migration version {version}, which this binary does not contain (a downgrade?)"
            ),
        }
    }
}

/// One planned checksum rewrite, for audit logs and restore drills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebaselineEntry {
    pub version: u32,
    pub name: String,
    pub recorded_checksum: String,
    pub replacement_checksum: String,
}

/// The re-baseline migration may only run while it is still pending and is
/// actually embedded in the set being checked.
fn rebaseline_available(applied: &[AppliedMigration], embedded: &[Migration]) -> bool {
    embedded
        .iter()
        .any(|migration| migration.version == REBASELINE_MIGRATION_VERSION)
        && !applied
            .iter()
            .any(|row| row.version == REBASELINE_MIGRATION_VERSION)
}

/// Pure form of the preflight check: `rebaseline_opt_in` mirrors the env var
/// and is a parameter so it can be tested without process-global state.
pub fn verify_applied_migrations_with_policy(
    applied: &[AppliedMigration],
    embedded: &[Migration],
    rebaseline_opt_in: bool,
) -> Result<(), MigrationDrift> {
    let available = rebaseline_available(applied, embedded);
    for row in applied {
        let Some(migration) = embedded
            .iter()
            .find(|migration| migration.version == row.version)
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
        if row.checksum.eq_ignore_ascii_case(&migration.checksum) {
            continue;
        }
        if migration.version == 21
            && migration
                .legacy_checksum
                .as_ref()
                .is_some_and(|legacy| row.checksum.eq_ignore_ascii_case(legacy))
        {
            // The owner-scoped audit DDL was added after migration 25 had
            // shipped. Migration 101 updates this exact ledger row; never add
            // it to migration 25, whose checksum is already persisted.
            continue;
        }
        if available {
            if let Some(legacy) = &migration.legacy_checksum {
                if row.checksum.eq_ignore_ascii_case(legacy) {
                    if rebaseline_opt_in {
                        continue;
                    }
                    return Err(MigrationDrift::RebaselineRequired {
                        version: row.version,
                        name: migration.name.to_string(),
                        expected: migration.checksum.clone(),
                        recorded: row.checksum.clone(),
                    });
                }
            }
        }
        return Err(MigrationDrift::ChecksumChanged {
            version: row.version,
            name: migration.name.to_string(),
            expected: migration.checksum.clone(),
            recorded: row.checksum.clone(),
        });
    }
    Ok(())
}

/// Fail before touching the schema if any recorded migration disagrees with
/// the embedded file. This is the append-only guarantee for migration files.
///
/// The only exception is the explicit, audited owner-token re-baseline: with
/// `PHOENIX_MIGRATION_REBASELINE=1`, checksums that are provably the released
/// pre-token bytes are accepted once while migration 25 is pending. Migration
/// 25 then persists the corrected checksums; nothing is ever silently skipped.
pub fn verify_applied_migrations(
    applied: &[AppliedMigration],
    embedded: &[Migration],
) -> Result<(), MigrationDrift> {
    let opt_in = std::env::var(REBASELINE_ENV)
        .ok()
        .is_some_and(|value| value == "1");
    verify_applied_migrations_with_policy(applied, embedded, opt_in)
}

/// Checksums migration 25 would rewrite, in embedded version order. Empty
/// unless the env opt-in is set and the exact audited legacy rows are present.
pub fn rebaseline_plan(
    applied: &[AppliedMigration],
    embedded: &[Migration],
    rebaseline_opt_in: bool,
) -> Vec<RebaselineEntry> {
    if !rebaseline_opt_in || !rebaseline_available(applied, embedded) {
        return Vec::new();
    }
    embedded
        .iter()
        .filter_map(|migration| {
            if migration.version == 21 {
                return None;
            }
            let legacy = migration.legacy_checksum.as_ref()?;
            let row = applied
                .iter()
                .find(|row| row.version == migration.version)?;
            if row.name == migration.name
                && row.checksum.eq_ignore_ascii_case(legacy)
                && !row.checksum.eq_ignore_ascii_case(&migration.checksum)
            {
                Some(RebaselineEntry {
                    version: migration.version,
                    name: migration.name.to_string(),
                    recorded_checksum: row.checksum.clone(),
                    replacement_checksum: migration.checksum.clone(),
                })
            } else {
                None
            }
        })
        .collect()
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

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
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
    use std::collections::{BTreeMap, BTreeSet};

    /// The `.surql` files replaced the old Rust literals one-for-one: 260 base
    /// statement groups (of which five are the former `SUBSTRATE_SCHEMA`, plus
    /// the additive 0100 cost field redefinition, the 0102 bot settings
    /// table, the 0103 runtime configuration tables, the 0104 index
    /// additions, the 0105 agent workspace tables, the 0106 scheduled-job
    /// keyset index, the 0107 index cleanup, the
    /// 0108 gap fill, the four 0109 permission-hardening groups, the 0110
    /// schema typing groups, the 0111 search_text redefinition plus backfill,
    /// the 0112 memory_fact schemafull repair, the 0113 memory_item
    /// defaults backfill, the three 0114 subagent plus three 0115 swarm
    /// table groups, the 0116 evolution decision audit columns, the three
    /// 0117 reissued-DDL groups, the 0118 plan revision unique index, the
    /// five 0119 desktop record tables, the one 0120 desktop privacy
    /// backfill group, the 0121 computed-field removal, the 0122
    /// subagent-batch cancelled counter, the 0123 run lease fields, the 0124
    /// proactive project scope field/index, the 0125 dispatch marker field and
    /// the 0126 bot learning ledger tables) plus one
    /// server-permissions
    /// group. The generated re-baseline adds eight narrow
    /// UPDATE groups to `migrations()` but is not part of `migration_statements()`.
    /// The staged 0026-0029 files add eight groups in their own list and are
    /// deliberately absent from the boot count. Pinning all four counts catches
    /// accidental file deletions, duplicate separators or a staged file leaking
    /// into the unconditional boot set.
    #[test]
    fn migration_statement_counts_are_stable() {
        assert_eq!(migration_statements().len(), 264);
        assert_eq!(substrate_statements().len(), 5);
        assert_eq!(server_permissions_statements().len(), 1);
        let staged: usize = CONSOLIDATION_MIGRATION_FILES
            .iter()
            .map(|file| split_statements(file.content).count())
            .sum();
        assert_eq!(staged, 8);
        assert_eq!(
            migrations(OwnerConfig::defaults()).len(),
            MIGRATION_FILES.len() + 2
        );
    }

    /// `(table, field)` from one `DEFINE FIELD` or `REMOVE FIELD` DDL line.
    ///
    /// Handles the optional `IF [NOT] EXISTS` / `OVERWRITE` clause and the
    /// optional `TABLE` keyword, so it reads both the historical definition
    /// and the removal statements.
    fn field_target(line: &str, keyword: &str) -> Option<(String, String)> {
        let rest = line.trim().strip_prefix(keyword)?.trim();
        let rest = rest
            .strip_prefix("IF NOT EXISTS")
            .or_else(|| rest.strip_prefix("IF EXISTS"))
            .or_else(|| rest.strip_prefix("OVERWRITE"))
            .map(str::trim)
            .unwrap_or(rest);
        let (field, location) = rest.split_once(" ON ")?;
        let table = location
            .trim()
            .strip_prefix("TABLE ")
            .unwrap_or(location.trim());
        let table = table.split_whitespace().next()?.trim_end_matches(';');
        Some((table.to_string(), field.trim().to_string()))
    }

    /// Computed fields defined by one embedded migration, as `(table, field)`.
    fn computed_fields(version: u32) -> BTreeSet<(String, String)> {
        let mut fields = BTreeSet::new();
        for statement in statements_for_version(version) {
            // One field definition per `;`-terminated chunk: a chunk is
            // computed only when its own DDL carries the COMPUTED clause.
            for chunk in statement.split(';') {
                if !chunk.contains("COMPUTED") {
                    continue;
                }
                for line in chunk.lines() {
                    if let Some(target) = field_target(line, "DEFINE FIELD") {
                        fields.insert(target);
                    }
                }
            }
        }
        fields
    }

    /// Fields removed by one embedded migration, as `(table, field)`.
    fn removed_fields(version: u32) -> BTreeSet<(String, String)> {
        statements_for_version(version)
            .iter()
            .flat_map(|statement| statement.lines())
            .filter_map(|line| field_target(line, "REMOVE FIELD"))
            .collect()
    }

    /// Every `(relative file, field)` mention of `fields` in the `.rs` and
    /// `.surql` files under `root`. Paths use `/` separators so assertions are
    /// platform independent.
    fn field_name_mentions(
        root: &std::path::Path,
        fields: &BTreeSet<(String, String)>,
    ) -> BTreeSet<(String, String)> {
        let mut mentions = BTreeSet::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(&directory).expect("scan the source tree") {
                let entry = entry.expect("read a directory entry");
                let path = entry.path();
                if path.is_dir() {
                    let name = entry.file_name();
                    if name == "target" || name == "node_modules" || name == ".git" {
                        continue;
                    }
                    pending.push(path);
                    continue;
                }
                let scanned = path
                    .extension()
                    .is_some_and(|extension| extension == "rs" || extension == "surql");
                if !scanned {
                    continue;
                }
                let content = std::fs::read_to_string(&path).expect("read a UTF-8 source file");
                let relative = path
                    .strip_prefix(root)
                    .expect("walked path is under the scan root")
                    .to_string_lossy()
                    .replace('\\', "/");
                for (_, field) in fields {
                    if content.contains(field.as_str()) {
                        mentions.insert((relative.clone(), field.clone()));
                    }
                }
            }
        }
        mentions
    }

    #[test]
    fn no_query_reads_a_computed_field_the_schema_does_not_define() {
        // 0020 is the historical definition of every COMPUTED field.
        let defined = computed_fields(20);
        assert_eq!(defined.len(), 3, "0020 defines three computed fields");

        // The append-only removal must drop exactly those fields, and only
        // through idempotent REMOVE FIELD IF EXISTS statements.
        let removal = statements_for_version(121);
        assert!(!removal.is_empty(), "0121 is embedded");
        assert!(
            removal
                .iter()
                .all(|statement| statement.contains("REMOVE FIELD IF EXISTS")),
            "0121 only removes fields idempotently"
        );
        assert_eq!(
            removed_fields(121),
            defined,
            "0121 removes every computed field"
        );

        // Nothing under crates/ may name a removed field again: a query left
        // behind would silently read NONE from the dropped field. The only
        // allowed mentions are the historical definition and the removal.
        let crates = std::fs::canonicalize(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        )
        .expect("the crates directory exists");
        let mentions = field_name_mentions(&crates, &defined);
        let allowed_files = [
            "platform/storage/phoenix-storage-schema/migrations/0020_surrealdb4_agentic.surql",
            "platform/storage/phoenix-storage-schema/migrations/0121_remove_unused_computed_fields.surql",
        ];
        let mut allowed = BTreeSet::new();
        for file in allowed_files {
            for (_, field) in &defined {
                allowed.insert((file.to_string(), field.clone()));
            }
        }
        assert_eq!(
            mentions, allowed,
            "a removed computed field is still named outside its definition and removal"
        );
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
                substrate
                    .iter()
                    .any(|statement| statement.contains(definition)),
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
        assert_eq!(
            versions,
            (1..=REBASELINE_MIGRATION_VERSION)
                .chain([
                    99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114,
                    115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127
                ])
                .collect::<Vec<_>>()
        );
        for (left, right) in first.iter().zip(second.iter()) {
            assert_eq!(left.name, right.name);
            assert_eq!(left.statements, right.statements);
        }
        assert_eq!(migration_statements(), migration_statements());
        assert_eq!(
            server_permissions_statements(),
            server_permissions_statements()
        );
    }

    /// 0117 reissues the schema DDL of the three mixed groups that a normal
    /// boot defers wholesale because they also carry reviewed data UPDATEs.
    /// It must stay pure, idempotent DDL: applying it to an already-migrated
    /// database may never rewrite a row or clobber a later definition.
    #[test]
    fn reapply_deferred_schema_ddl_is_embedded_idempotent_and_complete() {
        const DEFERRED_ARTIFACT_TABLES: [&str; 21] = [
            "artifact_lineage_guard",
            "artifact_lineage",
            "file_write_intent",
            "file_write_intent_resolution",
            "plan_revision",
            "assessment",
            "assessment_iteration",
            "scope_grant",
            "worktree",
            "worktree_change",
            "worktree_integration",
            "session_snapshot",
            "snapshot_import",
            "provider_diagnostic",
            "provider_route",
            "run_recovery",
            "ambiguous_outcome",
            "background_run",
            "run_progress",
            "capability_doc",
            "capability_doc_event",
        ];

        let all = migrations(OwnerConfig::defaults());
        let versions: Vec<u32> = all.iter().map(|migration| migration.version).collect();
        let reapply = all
            .iter()
            .find(|migration| migration.name == "0117_reapply_deferred_schema_ddl")
            .expect("0117 is embedded");
        assert_eq!(reapply.version, 117);
        assert_eq!(reapply.kind, MigrationKind::Base);
        assert_eq!(
            reapply.statements.len(),
            3,
            "one group per reissued source group"
        );
        assert_eq!(latest_base_migration_version(), 127);
        assert_eq!(
            versions.last().copied(),
            Some(127),
            "0127 is the highest boot migration; 0117 stays embedded"
        );
        assert!(
            versions.contains(&99),
            "the server-permissions file stays in the boot set"
        );
        // No deferred data group may start pointing at 0117.
        assert!(DATA_BACKFILL_GROUPS
            .iter()
            .all(|(version, _)| *version != 117));

        let mut ddl_statements = Vec::new();
        for statement in &reapply.statements {
            for fragment in statement.split(';') {
                let ddl: String = fragment
                    .lines()
                    .map(str::trim)
                    .filter(|line| {
                        !line.is_empty() && !line.starts_with("--") && !line.starts_with("//")
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if ddl.is_empty() {
                    continue;
                }
                assert!(
                    ddl.starts_with("DEFINE TABLE IF NOT EXISTS")
                        || ddl.starts_with("DEFINE FIELD IF NOT EXISTS")
                        || ddl.starts_with("DEFINE INDEX IF NOT EXISTS"),
                    "0117 contains a non-idempotent statement: {ddl}"
                );
                ddl_statements.push(ddl);
            }
        }

        let statements = ddl_statements.join("\n");
        for forbidden in [
            "OVERWRITE",
            "UPDATE ",
            "DELETE ",
            "CREATE ",
            "INSERT ",
            "UPSERT ",
            "RELATE ",
            "REMOVE ",
        ] {
            assert!(
                !statements.contains(forbidden),
                "0117 must stay pure additive DDL, found `{forbidden}`"
            );
        }
        // The UPDATEs stay deferred in their original groups.
        for deferred in [
            "UPDATE thread SET",
            "UPDATE mcp_task SET",
            "UPDATE capability_doc SET",
        ] {
            assert!(!statements.contains(deferred));
        }

        // thread group 1: table, every field and the session-name index.
        assert!(statements.contains("DEFINE TABLE IF NOT EXISTS thread SCHEMAFULL"));
        for field in [
            "record_id",
            "owner_id",
            "title",
            "workspace",
            "mode",
            "session_name",
            "forked_from",
            "forked_at_message_id",
            "bot_id",
            "chat_scope",
            "created_at",
            "updated_at",
            "history_seq",
        ] {
            assert!(
                statements.contains(&format!(
                    "DEFINE FIELD IF NOT EXISTS {field} ON TABLE thread "
                )),
                "0117 is missing thread field {field}"
            );
        }
        assert!(statements.contains(
            "DEFINE INDEX IF NOT EXISTS thread_session_name ON TABLE thread FIELDS session_name UNIQUE"
        ));

        // mcp_task group 35: table, the fields around both deferred UPDATEs and indexes.
        assert!(statements.contains("DEFINE TABLE IF NOT EXISTS mcp_task"));
        for field in [
            "notification_dispatch_attempt",
            "notification_capacity_wait_count",
            "notification_lease_owner",
            "lease_expires_at",
            "completed_at",
        ] {
            assert!(
                statements.contains(&format!(
                    "DEFINE FIELD IF NOT EXISTS {field} ON TABLE mcp_task "
                )),
                "0117 is missing mcp_task field {field}"
            );
        }
        for index in [
            "mcp_task_owner_record",
            "mcp_task_poll_due",
            "mcp_task_cancel_scan",
            "mcp_task_notification_due",
        ] {
            assert!(
                statements.contains(&format!(
                    "DEFINE INDEX IF NOT EXISTS {index} ON TABLE mcp_task "
                )),
                "0117 is missing mcp_task index {index}"
            );
        }

        // artifact group 0: all 21 tables plus representative fields/indexes.
        for table in DEFERRED_ARTIFACT_TABLES {
            assert!(
                statements.contains(&format!("DEFINE TABLE IF NOT EXISTS {table} ")),
                "0117 is missing artifact table {table}"
            );
        }
        for definition in [
            "DEFINE FIELD IF NOT EXISTS sequence ON TABLE artifact_lineage_guard ",
            "DEFINE INDEX IF NOT EXISTS artifact_lineage_guard_owner_path ON TABLE artifact_lineage_guard ",
            "DEFINE INDEX IF NOT EXISTS plan_revision_goal ON TABLE plan_revision ",
            "DEFINE INDEX IF NOT EXISTS capability_doc_recovery ON TABLE capability_doc ",
            "DEFINE INDEX IF NOT EXISTS capability_doc_event_seq ON TABLE capability_doc_event ",
        ] {
            assert!(
                statements.contains(definition),
                "0117 is missing `{definition}`"
            );
        }
    }

    #[test]
    fn schema_revision_tracks_the_latest_embedded_migration() {
        // The derived revision includes the synthetic checksum re-baseline
        // version, which has no .surql file of its own.
        assert_eq!(
            latest_base_migration_version(),
            REBASELINE_MIGRATION_VERSION.max(
                MIGRATION_FILES
                    .iter()
                    .map(|file| file.version)
                    .max()
                    .unwrap()
            )
        );
        assert_eq!(
            crate::schema::SCHEMA_REVISION,
            latest_base_migration_version()
        );
    }

    #[test]
    fn plan_revision_unique_migration_is_embedded_and_pinned() {
        // 0118 makes (owner, goal, revision_no) unique so a concurrent
        // proposal can never persist a duplicate revision number, and adds the
        // per-goal guard row that serializes concurrent applies. It is
        // append-only: a later schema change belongs in a new migration.
        let all = migrations(OwnerConfig::defaults());
        let migration = all
            .iter()
            .find(|migration| migration.version == 118)
            .expect("the plan revision unique migration exists");
        assert_eq!(migration.name, "0118_plan_revision_unique");
        assert_eq!(migration.statements.len(), 1);
        let statement = &migration.statements[0];
        assert!(statement.contains("REMOVE INDEX IF EXISTS plan_revision_goal ON plan_revision;"));
        assert!(statement.contains(
            "DEFINE INDEX IF NOT EXISTS plan_revision_goal_unique ON TABLE plan_revision \
             FIELDS owner_id, goal_id, revision_no UNIQUE;"
        ));
        assert!(statement.contains(
            "DEFINE TABLE IF NOT EXISTS plan_revision_guard SCHEMAFULL PERMISSIONS NONE;"
        ));
        assert!(statement.contains(
            "DEFINE FIELD IF NOT EXISTS record_id ON TABLE plan_revision_guard TYPE string;"
        ));
        assert!(statement.contains(
            "DEFINE FIELD IF NOT EXISTS updated_at ON TABLE plan_revision_guard TYPE datetime;"
        ));
        assert_eq!(
            migration.checksum,
            "b003df996ea82c32efa5257e5668e5495ffaa2dc12020af72da5c00245a210fc"
        );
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
    fn search_text_defaults_migration_is_embedded_and_pinned() {
        // 0111 redefines memory_item.search_text (a missing summary used to be
        // indexed as the literal token NONE) and backfills the polluted rows.
        // The checksum pin makes any later edit to the applied file a failure:
        // a schema change belongs in a new migration, not in this one.
        let all = migrations(OwnerConfig::defaults());
        let migration = all
            .iter()
            .find(|migration| migration.version == 111)
            .expect("the search_text defaults migration exists");
        assert_eq!(migration.name, "0111_search_text_defaults");
        assert_eq!(migration.statements.len(), 2);
        assert!(
            migration.statements[0]
                .contains("DEFINE FIELD OVERWRITE search_text ON TABLE memory_item"),
            "{}",
            migration.statements[0]
        );
        assert!(
            migration.statements[0].contains("summary ?? ''"),
            "{}",
            migration.statements[0]
        );
        assert!(
            migration.statements[1].contains("UPDATE memory_item")
                && migration.statements[1].contains("WHERE search_text CONTAINS 'NONE'"),
            "{}",
            migration.statements[1]
        );
        assert_eq!(
            migration.checksum,
            "ac9dd3da59153f382412e58c326479f57f9639066aed1aeeda6e7125aca2d7b1"
        );
    }

    /// 0118 adds the desktop embodiment record tables. The checksum pin makes
    /// any later edit to the applied file a failure: a schema change belongs
    /// in a new migration, not in this one.
    #[test]
    fn desktop_embodiment_migration_is_embedded_and_pinned() {
        let all = migrations(OwnerConfig::defaults());
        let migration = all
            .iter()
            .find(|migration| migration.version == 119)
            .expect("the desktop embodiment migration exists");
        assert_eq!(migration.name, "0119_desktop_embodiment");
        assert_eq!(migration.kind, MigrationKind::Base);
        assert_eq!(migration.legacy_checksum, None);
        assert_eq!(migration.statements.len(), 5);
        assert_eq!(
            migration.checksum,
            "50e3512e82a0f2640e298868f3ed621b4c32349b03eff20742e5f3c15282e6c5"
        );
        let statements = migration.statements.join("\n");
        for table in [
            "desktop_session",
            "desktop_observation",
            "desktop_action",
            "desktop_approval",
            "desktop_annotation",
        ] {
            assert!(
                statements.contains(&format!("DEFINE TABLE IF NOT EXISTS {table} ")),
                "0118 is missing table {table}"
            );
        }
        assert!(statements.contains(
            "DEFINE FIELD IF NOT EXISTS artifact_ref ON TABLE desktop_observation TYPE option<string>"
        ));
        assert!(
            !statements.contains("frame") && !statements.contains("blob"),
            "observations store metadata and an artifact pointer, never frame bytes"
        );
    }

    /// 0119 redacts the sensitive desktop payloads the first control revision
    /// could write (typed text, key chords, approval summary text, window
    /// titles). The checksum pin makes any later edit to the applied file a
    /// failure: further redaction belongs in a new migration.
    #[test]
    fn desktop_record_privacy_backfill_is_embedded_and_pinned() {
        let all = migrations(OwnerConfig::defaults());
        let migration = all
            .iter()
            .find(|migration| migration.version == 120)
            .expect("the desktop privacy backfill exists");
        assert_eq!(migration.name, "0120_desktop_record_privacy_backfill");
        assert_eq!(migration.kind, MigrationKind::Base);
        assert_eq!(migration.legacy_checksum, None);
        assert_eq!(migration.statements.len(), 1, "one atomic backfill group");
        assert_eq!(
            migration.checksum,
            "4ffce7c7e27ba6bc418fe033288839dcaa768d730a9a56d639541e5323d786fd"
        );
        let statements = migration.statements.join("\n");
        assert!(statements.contains("UPDATE desktop_action SET"));
        assert!(statements.contains("redacted: true"));
        assert!(statements
            .contains("UPDATE desktop_approval SET summary = 'redacted by migration 0119'"));
        assert!(statements.contains("UPDATE desktop_observation SET window = NONE"));
        for table in ["desktop_action", "desktop_approval", "desktop_observation"] {
            assert!(
                statements.contains(&format!("UPDATE {table} ")),
                "0119 does not redact {table}"
            );
        }
        assert!(
            !statements.contains("DELETE"),
            "the backfill redacts; it never deletes audit rows"
        );
    }

    #[test]
    fn unification_audit_owner_remains_optional_for_legacy_rows() {
        let unification = statements_for_version(21);
        assert!(unification.iter().any(|statement| {
            statement.contains(
                "DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE unification_audit TYPE option<string>",
            )
        }));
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
    fn index_cleanup_migration_is_embedded() {
        // 0107 removes only indexes that an EXPLAIN pass proved redundant (see
        // task-7-8-report.md): each dropped index was either never chosen or
        // fully replaced by a longer index with the same leading fields.
        let all = migrations(OwnerConfig::defaults());
        let cleanup = all
            .iter()
            .find(|migration| migration.version == 107)
            .expect("0107 index cleanup migration is embedded");
        assert_eq!(cleanup.name, "0107_index_cleanup");
        assert_eq!(cleanup.checksum.len(), 64);
        assert!(cleanup
            .checksum
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit()));
        let statements = cleanup.statements.join("\n");
        for index in [
            "run_event_run",
            "usage_record_owner_created_v2",
            "context_window_thread_seq",
            "evolution_version_history",
            "audit_event_owner_created",
            "message_run",
            "usage_record_owner_run",
            "memory_item_owner",
            "recipe_runs_owner",
            "memory_blackboard_topic",
        ] {
            assert!(
                statements.contains(&format!("REMOVE INDEX IF EXISTS {index} ON")),
                "0107 is missing the removal of {index}"
            );
        }
    }

    #[test]
    fn index_gap_fill_migration_is_embedded() {
        // 0108 adds only indexes that an EXPLAIN pass showed were needed (a
        // table scan or an unbounded owner-partition scan before the addition).
        let all = migrations(OwnerConfig::defaults());
        let gap_fill = all
            .iter()
            .find(|migration| migration.version == 108)
            .expect("0108 index gap fill migration is embedded");
        assert_eq!(gap_fill.name, "0108_index_gap_fill");
        assert_eq!(gap_fill.checksum.len(), 64);
        assert!(gap_fill
            .checksum
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit()));
        for statement in &gap_fill.statements {
            assert!(
                statement.contains("DEFINE INDEX IF NOT EXISTS")
                    || statement.contains("REMOVE INDEX IF EXISTS"),
                "0108 contains a non-idempotent statement: {statement}"
            );
        }
        let statements = gap_fill.statements.join("\n");
        for index in [
            "goal_owner_record",
            "run_state_finished",
            "memory_vector_owner_record",
            "scheduled_run_status_finished",
            "phoenix_group_owner_name",
        ] {
            assert!(
                statements.contains(index),
                "0108 is missing the proven index {index}"
            );
        }
    }

    #[test]
    fn schema_typing_migration_is_embedded() {
        // 0110 hardens owner fields, pins the Rust state enums, normalizes the
        // mixed timestamps and makes the phoenix_project_* family SCHEMAFULL.
        let all = migrations(OwnerConfig::defaults());
        let typing = all
            .iter()
            .find(|migration| migration.version == 110)
            .expect("0110 schema typing migration is embedded");
        assert_eq!(typing.name, "0110_schema_typing");
        assert_eq!(typing.checksum.len(), 64);
        assert!(typing.checksum.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let statements = typing.statements.join("\n");
        for marker in [
            "DEFINE FIELD OVERWRITE owner_id ON TABLE run TYPE string ASSERT",
            "DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_experiment TYPE string ASSERT",
            "DEFINE FIELD OVERWRITE state ON TABLE run TYPE string ASSERT",
            "DEFINE FIELD OVERWRITE state ON TABLE task TYPE string ASSERT",
            "DEFINE FIELD OVERWRITE state ON TABLE goal TYPE string ASSERT",
            "DEFINE TABLE OVERWRITE phoenix_project_decision SCHEMAFULL",
        ] {
            assert!(statements.contains(marker), "0110 is missing `{marker}`");
        }
        // A datetime field change needs paired Rust changes (the row structs
        // still use String), so 0110 must not normalize timestamps.
        assert!(
            !statements.contains("TYPE datetime MIGRATE"),
            "0110 must not change a timestamp type without the code change"
        );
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
        assert_eq!(first.len(), MIGRATION_FILES.len() + 2);
        let mut versions = BTreeSet::new();
        for migration in &first {
            assert!(versions.insert(migration.version));
            assert_eq!(migration.checksum.len(), 64);
            assert!(migration
                .checksum
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit()));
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
    fn default_owner_values_reproduce_the_audited_legacy_statements() {
        // The seven token migrations substituted with the built-in defaults
        // must be byte-identical to the released pre-token DDL. Every other
        // file must be untouched by substitution.
        let all = migrations(OwnerConfig::defaults());
        for migration in all
            .iter()
            .filter(|migration| migration.version != REBASELINE_MIGRATION_VERSION)
        {
            let content = if migration.version == SERVER_PERMISSIONS_FILE.version {
                SERVER_PERMISSIONS_FILE.content
            } else {
                MIGRATION_FILES
                    .iter()
                    .find(|file| file.version == migration.version)
                    .map(|file| file.content)
                    .expect("embedded migration has source content")
            };
            let expected_source = match &migration.legacy_checksum {
                Some(_) if migration.version == 21 => content.to_string(),
                Some(legacy) => {
                    let restored = replace_once(
                        content,
                        &[
                            (OWNER_TOKEN, DEFAULT_LOCAL_OWNER),
                            (LEGACY_OWNER_TOKEN, DEFAULT_LEGACY_OWNER),
                        ],
                    );
                    assert_eq!(sha256_hex(restored.as_bytes()), *legacy);
                    restored
                }
                None => content.to_string(),
            };
            let expected: Vec<String> = expected_source
                .split(STATEMENT_SEPARATOR)
                .skip(1)
                .map(str::to_string)
                .collect();
            assert_eq!(
                migration.statements, expected,
                "version {}",
                migration.version
            );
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

    #[test]
    fn token_migrations_have_audited_legacy_checksums() {
        let all = migrations(OwnerConfig::defaults());
        let token_migrations: Vec<&Migration> = all
            .iter()
            .filter(|migration| migration.legacy_checksum.is_some() && migration.version != 21)
            .collect();
        assert_eq!(token_migrations.len(), LEGACY_TOKEN_CHECKSUMS.len());
        for migration in token_migrations {
            let legacy = migration.legacy_checksum.as_ref().expect("filtered above");
            assert!(
                LEGACY_TOKEN_CHECKSUMS.iter().any(|(version, checksum)| {
                    *version == migration.version && checksum.eq_ignore_ascii_case(legacy)
                }),
                "version {} has an unpinned legacy checksum {legacy}",
                migration.version
            );
            assert_ne!(&migration.checksum, legacy);
        }

        let rebaseline = all
            .iter()
            .find(|migration| migration.version == REBASELINE_MIGRATION_VERSION)
            .expect("generated re-baseline migration exists");
        assert_eq!(rebaseline.statements.len(), LEGACY_TOKEN_CHECKSUMS.len());
        assert_eq!(
            rebaseline.checksum,
            "2cdbe727878e6451823bfd7cd288f6b98d7c991d7d451e9ccd5433063445c8b0"
        );
        for statement in &rebaseline.statements {
            assert!(statement.starts_with("-- audited owner-token checksum re-baseline"));
            assert!(statement.contains("UPDATE schema_version SET checksum = "));
            assert!(statement.contains("WHERE version = "));
            assert!(statement.contains("AND name = "));
            assert!(statement.contains("AND checksum = "));
            assert!(!statement.contains("DELETE"));
            assert!(!statement.contains("REMOVE"));
        }
        assert_eq!(
            crate::schema::SCHEMA_REVISION,
            latest_base_migration_version()
        );
    }

    #[test]
    fn additive_task_migration_preserves_the_applied_rebaseline_and_repairs_audit_checksum() {
        let all = migrations(OwnerConfig::defaults());
        let audit = all
            .iter()
            .find(|migration| migration.version == 21)
            .expect("unification migration exists");
        assert_eq!(audit.checksum, OWNER_SCOPED_AUDIT_MIGRATION_CHECKSUM);
        assert_eq!(
            audit.legacy_checksum.as_deref(),
            Some(LEGACY_AUDIT_DDL_CHECKSUM)
        );

        let rebaseline = all
            .iter()
            .find(|migration| migration.version == REBASELINE_MIGRATION_VERSION)
            .expect("rebaseline migration exists");
        assert_eq!(
            rebaseline.checksum,
            "2cdbe727878e6451823bfd7cd288f6b98d7c991d7d451e9ccd5433063445c8b0"
        );

        let applied: Vec<AppliedMigration> = all
            .iter()
            .filter(|migration| migration.version != 101)
            .map(|migration| AppliedMigration {
                version: migration.version,
                name: migration.name.to_string(),
                checksum: if migration.version == 21 {
                    LEGACY_AUDIT_DDL_CHECKSUM.to_string()
                } else {
                    migration.checksum.clone()
                },
            })
            .collect();
        assert!(verify_applied_migrations_with_policy(&applied, &all, false).is_ok());
        assert!(pending_migrations(&applied, &all)
            .iter()
            .any(|migration| migration.version == 101));

        let task_defaults = all
            .iter()
            .find(|migration| migration.version == 101)
            .expect("task defaults migration exists");
        assert!(task_defaults.statements[0].contains("UPDATE schema_version SET checksum ="));
        assert!(task_defaults.statements[0].contains(LEGACY_AUDIT_DDL_CHECKSUM));
        assert!(task_defaults.statements[0].contains(OWNER_SCOPED_AUDIT_MIGRATION_CHECKSUM));
    }

    #[test]
    fn rebaseline_requires_explicit_opt_in_and_audited_checksum() {
        let all = migrations(OwnerConfig::defaults());
        let applied: Vec<AppliedMigration> = all
            .iter()
            .filter(|migration| migration.version != REBASELINE_MIGRATION_VERSION)
            .map(|migration| AppliedMigration {
                version: migration.version,
                name: migration.name.to_string(),
                checksum: migration
                    .legacy_checksum
                    .clone()
                    .unwrap_or_else(|| migration.checksum.clone()),
            })
            .collect();

        // Without the opt-in the drift is reported with an actionable error,
        // never skipped.
        assert!(matches!(
            verify_applied_migrations_with_policy(&applied, &all, false),
            Err(MigrationDrift::RebaselineRequired { version: 1, .. })
        ));
        assert!(rebaseline_plan(&applied, &all, false).is_empty());

        // With the opt-in, only the seven owner-token rows are tolerated and the
        // re-baseline migration remains pending so it can persist them.
        assert!(verify_applied_migrations_with_policy(&applied, &all, true).is_ok());
        assert!(pending_migrations(&applied, &all)
            .iter()
            .any(|migration| migration.version == REBASELINE_MIGRATION_VERSION));
        let plan = rebaseline_plan(&applied, &all, true);
        assert_eq!(plan.len(), LEGACY_TOKEN_CHECKSUMS.len());
        for entry in &plan {
            let embedded = all
                .iter()
                .find(|migration| migration.version == entry.version)
                .expect("entry has an embedded migration");
            assert_eq!(entry.name, embedded.name);
            assert_eq!(entry.replacement_checksum, embedded.checksum);
            assert_eq!(
                entry.recorded_checksum,
                embedded.legacy_checksum.clone().expect("audited legacy")
            );
        }

        // Once migration 25 is recorded, an old checksum is real drift again.
        let rebaseline = all
            .iter()
            .find(|migration| migration.version == REBASELINE_MIGRATION_VERSION)
            .expect("generated migration");
        let mut already_ran = applied.clone();
        already_ran.push(AppliedMigration {
            version: rebaseline.version,
            name: rebaseline.name.to_string(),
            checksum: rebaseline.checksum.clone(),
        });
        assert!(matches!(
            verify_applied_migrations_with_policy(&already_ran, &all, true),
            Err(MigrationDrift::ChecksumChanged { version: 1, .. })
        ));

        // Arbitrary checksum drift, renames and unknown versions are never
        // excused by the opt-in.
        let mut tampered = applied.clone();
        tampered[0].checksum = "deadbeef".into();
        assert!(matches!(
            verify_applied_migrations_with_policy(&tampered, &all, true),
            Err(MigrationDrift::ChecksumChanged { version: 1, .. })
        ));
        let mut renamed = applied.clone();
        renamed[0].name = "renamed".into();
        assert!(matches!(
            verify_applied_migrations_with_policy(&renamed, &all, true),
            Err(MigrationDrift::NameChanged { version: 1, .. })
        ));
        tampered[0].checksum = all[0].checksum.clone();
        tampered.push(AppliedMigration {
            version: 9999,
            name: "ghost".into(),
            checksum: "0".into(),
        });
        assert!(matches!(
            verify_applied_migrations_with_policy(&tampered, &all, true),
            Err(MigrationDrift::UnknownVersion(9999))
        ));
    }

    #[test]
    fn rebaseline_env_opt_in_requires_the_exact_value() {
        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ENV_LOCK.lock().expect("env lock");
        let previous = std::env::var_os(REBASELINE_ENV);
        let all = migrations(OwnerConfig::defaults());
        let applied: Vec<AppliedMigration> = all
            .iter()
            .filter(|migration| migration.version != REBASELINE_MIGRATION_VERSION)
            .map(|migration| AppliedMigration {
                version: migration.version,
                name: migration.name.to_string(),
                checksum: migration
                    .legacy_checksum
                    .clone()
                    .unwrap_or_else(|| migration.checksum.clone()),
            })
            .collect();

        std::env::set_var(REBASELINE_ENV, "1");
        assert!(verify_applied_migrations(&applied, &all).is_ok());
        for value in ["true", "1 ", "0", ""] {
            std::env::set_var(REBASELINE_ENV, value);
            assert!(matches!(
                verify_applied_migrations(&applied, &all),
                Err(MigrationDrift::RebaselineRequired { .. })
            ));
        }
        match previous {
            Some(value) => std::env::set_var(REBASELINE_ENV, value),
            None => std::env::remove_var(REBASELINE_ENV),
        }
    }

    #[test]
    fn consolidation_files_are_pinned_and_ordered() {
        let files = CONSOLIDATION_MIGRATION_FILES;
        let versions: Vec<u32> = files.iter().map(|file| file.version).collect();
        // No destructive 0030 and no duplicate-grant 0031 in this phase.
        assert_eq!(versions, vec![26, 27, 28, 29]);
        assert_eq!(CONSOLIDATION_CHECKSUM_PINS.len(), files.len());
        for file in files {
            let checksum = sha256_hex(file.content.as_bytes());
            let (_, pin) = CONSOLIDATION_CHECKSUM_PINS
                .iter()
                .find(|(version, _)| *version == file.version)
                .expect("staged file has a checksum pin");
            assert_eq!(checksum, *pin, "version {} drifted", file.version);
            assert_eq!(checksum.len(), 64);
            assert!(checksum
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()));
            assert!(file.content.contains(STATEMENT_SEPARATOR));
        }
        let defaults = consolidation_migrations(OwnerConfig::defaults());
        let customized = consolidation_migrations(OwnerConfig {
            local_owner_scope: "team-a",
            legacy_owner: "old-team",
        });
        assert_eq!(defaults.len(), files.len());
        for (left, right) in defaults.iter().zip(customized.iter()) {
            assert_eq!(left.checksum, right.checksum);
            assert_eq!(left.legacy_checksum, None);
            assert!(!left.statements.is_empty());
        }
    }

    #[test]
    fn consolidation_files_fail_closed_without_silent_skips() {
        let files = CONSOLIDATION_MIGRATION_FILES;
        let projects = files[0].content;
        assert!(projects.contains("DEFINE TABLE IF NOT EXISTS migration_attestation"));
        for field in [
            "version",
            "table_name",
            "owner_id",
            "rows_before",
            "checksum_before",
            "captured_at",
        ] {
            assert!(
                projects.contains(&format!("DEFINE FIELD IF NOT EXISTS {field} ")),
                "missing attestation field {field}"
            );
        }
        for table in [
            "phoenix_project",
            "phoenix_project_decision",
            "phoenix_project_lock",
            "phoenix_project_lock_request",
            "phoenix_project_handoff",
            "phoenix_project_conflict",
            "phoenix_project_checkpoint",
            "phoenix_project_claim",
            "phoenix_project_evidence",
            "phoenix_project_approval",
            "phoenix_project_crew",
            "phoenix_project_presence",
            "phoenix_project_event",
            "phoenix_project_goal",
            "phoenix_project_trajectory",
        ] {
            assert!(
                projects.contains(&format!("DEFINE TABLE OVERWRITE {table} ")),
                "missing owner-scoped grant for {table}"
            );
        }
        assert!(projects.contains(
            "PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner"
        ));
        assert!(projects.contains("CONSOLIDATION_ATTESTATION_MISSING"));

        let audit = files[1].content;
        for forbidden in [
            "UPDATE audit_cursor",
            "UPSERT audit_cursor",
            "CREATE audit_cursor",
            "DELETE audit_cursor",
            "REMOVE audit_cursor",
        ] {
            assert!(
                !audit.contains(forbidden),
                "global audit cursor was written: {forbidden}"
            );
        }
        assert!(audit.contains("CONSOLIDATION_COLLISION"));
        assert!(audit.contains("math::max(source_sequence)"));
        assert!(audit.contains("UPSERT type::record('audit_source_cursor', $key)"));

        let proactive = files[2].content;
        for forbidden in [
            "UPDATE proactive_source_cursor",
            "UPSERT proactive_source_cursor",
            "CREATE proactive_source_cursor",
            "DELETE proactive_source_cursor",
            "REMOVE proactive_source_cursor",
        ] {
            assert!(
                !proactive.contains(forbidden),
                "global proactive cursor was written: {forbidden}"
            );
        }
        assert!(proactive.contains("CONSOLIDATION_COLLISION"));
        assert!(proactive.contains("UPSERT type::record('proactive_owner_cursor', $key)"));

        let dto = files[3].content;
        assert!(dto.contains("DEFINE INDEX IF NOT EXISTS phoenix_project_owner_state"));
        for forbidden in [
            "UPDATE ", "CREATE ", "UPSERT ", "DELETE ", "REMOVE ", "DROP ",
        ] {
            assert!(
                !dto.to_ascii_uppercase().contains(forbidden),
                "0029 must not write data: {forbidden}"
            );
        }

        for file in files {
            let upper = file.content.to_ascii_uppercase();
            for escape in ["IGNORE ", "SKIP ", "RETURN NONE"] {
                assert!(
                    !upper.contains(escape),
                    "version {} has a silent-skip path: {escape}",
                    file.version
                );
            }
        }
    }

    #[test]
    fn consolidation_checksum_drift_is_never_skipped() {
        let embedded = consolidation_migrations(OwnerConfig::defaults());
        let applied: Vec<AppliedMigration> = embedded
            .iter()
            .map(|migration| AppliedMigration {
                version: migration.version,
                name: migration.name.to_string(),
                checksum: migration.checksum.clone(),
            })
            .collect();
        assert!(verify_applied_migrations_with_policy(&applied, &embedded, true).is_ok());
        assert!(pending_migrations(&applied, &embedded).is_empty());
        assert_eq!(pending_migrations(&[], &embedded).len(), embedded.len());

        for index in 0..embedded.len() {
            let mut changed = applied.clone();
            changed[index].checksum = "deadbeef".into();
            assert_eq!(
                verify_applied_migrations_with_policy(&changed, &embedded, true),
                Err(MigrationDrift::ChecksumChanged {
                    version: embedded[index].version,
                    name: embedded[index].name.to_string(),
                    expected: embedded[index].checksum.clone(),
                    recorded: "deadbeef".into(),
                })
            );
            let mut renamed = applied.clone();
            renamed[index].name = "renamed".into();
            assert!(matches!(
                verify_applied_migrations_with_policy(&renamed, &embedded, true),
                Err(MigrationDrift::NameChanged { version, .. })
                    if version == embedded[index].version
            ));
        }
        let mut unknown = applied.clone();
        unknown.push(AppliedMigration {
            version: 30,
            name: "0030_destructive".into(),
            checksum: "0".into(),
        });
        assert!(matches!(
            verify_applied_migrations_with_policy(&unknown, &embedded, true),
            Err(MigrationDrift::UnknownVersion(30))
        ));
    }

    #[test]
    fn consolidation_boot_opt_in_requires_the_exact_value() {
        assert!(consolidation_enabled(Some("1")));
        for value in [None, Some("0"), Some("true"), Some("1 "), Some("")] {
            assert!(
                !consolidation_enabled(value),
                "value {value:?} must stay staged"
            );
        }
    }

    /// The reviewed data-backfill list must keep pointing at the exact legacy
    /// UPDATE groups: an inserted separator or a re-split file would silently
    /// shift an index onto a pure-DDL group and either defer DDL or run data at
    /// boot. Each entry is pinned to a distinctive fragment of its statement.
    ///
    /// 0004 group 1 (`thread`), 0004 group 35 (`mcp_task`) and 0016 group 0
    /// (`capability_doc`, artifact lineage) are deliberately absent: they mix
    /// the legacy UPDATE defaults with table/field DDL, so deferring them left
    /// a fresh database without those fields while still recording the
    /// migration as applied.
    #[test]
    fn data_backfill_groups_point_at_the_reviewed_legacy_updates() {
        assert!(data_backfills_requested(Some("1")));
        for value in [None, Some("0"), Some("true"), Some("1 "), Some("")] {
            assert!(
                !data_backfills_requested(value),
                "value {value:?} must keep data out of the boot path"
            );
        }

        let expected = [
            (101, 0, "UPDATE task SET priority = priority ?? 0"),
            (113, 0, "pillar = pillar ?? 'experiential'"),
            (120, 0, "redacted by migration 0119"),
        ];
        assert_eq!(
            DATA_BACKFILL_GROUPS,
            &expected.map(|(version, index, _)| (version, index))
        );
        let backfills = data_backfills(OwnerConfig::defaults());
        assert_eq!(backfills.len(), expected.len());
        for (backfill, (version, index, fragment)) in backfills.iter().zip(expected) {
            assert_eq!(backfill.version, version);
            assert_eq!(backfill.group_index, index);
            assert!(
                backfill.statement.contains(fragment),
                "({version}, {index}) is not the reviewed group: {}",
                backfill.statement
            );
        }

        // Every deferred group is a real group of an embedded boot migration.
        let all = migrations(OwnerConfig::defaults());
        for (version, index) in DATA_BACKFILL_GROUPS {
            let migration = all
                .iter()
                .find(|migration| migration.version == *version)
                .unwrap_or_else(|| panic!("version {version} is not embedded"));
            assert!(
                *index < migration.statements.len(),
                "version {version} has no group {index}"
            );
        }
    }

    /// Mixed DDL+data groups stay in the boot path.
    ///
    /// These groups carry table and field definitions next to idempotent
    /// legacy UPDATE defaults. Deferring them skipped the DDL on a fresh
    /// database while the migration was still recorded as applied, so those
    /// tables kept only the fields re-declared later.
    #[test]
    fn mixed_ddl_and_data_groups_are_not_deferred() {
        let all = migrations(OwnerConfig::defaults());
        for (version, index, needle) in [
            (4u32, 1usize, "DEFINE TABLE IF NOT EXISTS thread"),
            (4, 35, "DEFINE TABLE IF NOT EXISTS mcp_task"),
            (16, 0, "DEFINE TABLE IF NOT EXISTS artifact_lineage"),
        ] {
            let migration = all
                .iter()
                .find(|migration| migration.version == version)
                .unwrap_or_else(|| panic!("{version} is not embedded"));
            assert!(
                migration.statements[index].contains(needle),
                "{version} group {index} no longer defines its table"
            );
            assert!(
                !DATA_BACKFILL_GROUPS.contains(&(version, index)),
                "{version} group {index} would defer its DDL to the release step"
            );
        }
    }

    /// A ledger row can outlive a group's data classification: the group is
    /// still in the boot set, so the release step must resolve it by identity.
    #[test]
    fn a_ledgered_group_resolves_from_the_boot_set_after_reclassification() {
        let owners = OwnerConfig::defaults();
        let group = data_backfill_group(4, 1, owners).expect("0004 group 1 is a boot group");
        let all = migrations(owners);
        let migration = all
            .iter()
            .find(|migration| migration.version == 4)
            .expect("0004 is embedded");
        assert_eq!(group.statement, migration.statements[1]);
        assert!(group
            .statement
            .contains("DEFINE TABLE IF NOT EXISTS thread"));
        assert!(
            !DATA_BACKFILL_GROUPS.contains(&(4, 1)),
            "the group is no longer data-classified, which is exactly the stale-ledger case"
        );
        assert!(data_backfill_group(9_999, 0, owners).is_none());
        assert!(data_backfill_group(4, 9_999, owners).is_none());
    }

    /// First SQL keyword of a statement group, after skipping leading
    /// whitespace and comments. Only the group's first top-level statement is
    /// classified: UPDATEs nested later inside a DDL group are not data groups
    /// of their own.
    fn first_statement_keyword(group: &str) -> Option<&str> {
        let mut rest = group;
        loop {
            rest = rest.trim_start();
            if rest.starts_with("--") || rest.starts_with("//") {
                rest = rest.split_once('\n').map_or("", |(_, tail)| tail);
            } else if let Some(comment) = rest.strip_prefix("/*") {
                rest = comment.split_once("*/").map_or("", |(_, tail)| tail);
            } else {
                break;
            }
        }
        rest.split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
            .next()
            .filter(|keyword| !keyword.is_empty())
    }

    /// Guards migration discipline: every boot group whose first top-level
    /// statement is `UPDATE` mutates data, so it must be deferred through
    /// [`DATA_BACKFILL_GROUPS`] or explicitly reviewed in
    /// [`REVIEWED_BOOT_DATA_GROUPS`]. A new data group cannot slip into the
    /// unconditional boot path unnoticed.
    #[test]
    fn every_boot_time_data_group_is_classified_or_reviewed() {
        let mut data_groups = Vec::new();
        for migration in migrations(OwnerConfig::defaults()) {
            // The generated re-baseline migration only rewrites
            // `schema_version` checksums, guarded by the old checksum and the
            // migration name, under the explicit PHOENIX_MIGRATION_REBASELINE
            // opt-in. It never touches data rows, so it is not a data group.
            if migration.version == REBASELINE_MIGRATION_VERSION {
                continue;
            }
            for (group_index, statement) in migration.statements.iter().enumerate() {
                if first_statement_keyword(statement)
                    .is_some_and(|keyword| keyword.eq_ignore_ascii_case("UPDATE"))
                {
                    data_groups.push((migration.version, group_index));
                }
            }
        }

        let unclassified: Vec<(u32, usize)> = data_groups
            .iter()
            .copied()
            .filter(|(version, index)| {
                !DATA_BACKFILL_GROUPS.contains(&(*version, *index))
                    && !REVIEWED_BOOT_DATA_GROUPS.iter().any(
                        |(reviewed_version, reviewed_index, _)| {
                            (reviewed_version, reviewed_index) == (version, index)
                        },
                    )
            })
            .collect();
        assert!(
            unclassified.is_empty(),
            "boot-time data groups must be in DATA_BACKFILL_GROUPS or \
             REVIEWED_BOOT_DATA_GROUPS: {unclassified:?}"
        );

        // A reviewed entry must stay a real data group with a reason: a stale
        // or mistyped index would otherwise silently widen the exception list.
        for (version, index, reason) in REVIEWED_BOOT_DATA_GROUPS {
            assert!(
                data_groups.contains(&(*version, *index)),
                "REVIEWED_BOOT_DATA_GROUPS entry ({version}, {index}) is not a boot-time data group"
            );
            assert!(
                !reason.is_empty(),
                "REVIEWED_BOOT_DATA_GROUPS entry ({version}, {index}) needs a reason"
            );
        }
    }

    #[test]
    fn consolidation_boot_env_reads_the_exact_opt_in() {
        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ENV_LOCK.lock().expect("env lock");
        let previous = std::env::var_os(CONSOLIDATION_BOOT_ENV);
        std::env::set_var(CONSOLIDATION_BOOT_ENV, "1");
        assert!(consolidation_boot_enabled());
        for value in ["true", "1 ", "0", ""] {
            std::env::set_var(CONSOLIDATION_BOOT_ENV, value);
            assert!(
                !consolidation_boot_enabled(),
                "value {value:?} must stay staged"
            );
        }
        match previous {
            Some(value) => std::env::set_var(CONSOLIDATION_BOOT_ENV, value),
            None => std::env::remove_var(CONSOLIDATION_BOOT_ENV),
        }
    }

    #[test]
    fn consolidation_files_stay_out_of_the_boot_set_but_are_verified() {
        let defaults = OwnerConfig::defaults();
        let boot = migrations(defaults);
        let staged = consolidation_migrations(defaults);
        let verification = all_embedded_migrations(defaults);

        let boot_versions: Vec<u32> = boot.iter().map(|migration| migration.version).collect();
        assert!(!boot_versions
            .iter()
            .any(|version| (26..=29).contains(version)));
        let staged_versions: Vec<u32> = staged.iter().map(|migration| migration.version).collect();
        assert_eq!(staged_versions, vec![26, 27, 28, 29]);

        let applied: Vec<AppliedMigration> = verification
            .iter()
            .map(|migration| AppliedMigration {
                version: migration.version,
                name: migration.name.to_string(),
                checksum: migration.checksum.clone(),
            })
            .collect();
        // A recorded staged row is recognised even with the opt-in off: it is
        // checksum-verified, never silently ignored or called unknown.
        assert!(verify_applied_migrations_with_policy(&applied, &verification, false).is_ok());
        assert!(verify_applied_migrations_with_policy(&applied, &boot, false).is_err());
        let mut tampered = applied.clone();
        let staged_row = tampered
            .iter_mut()
            .find(|row| row.version == staged[0].version)
            .expect("staged version is recorded");
        staged_row.checksum = "deadbeef".into();
        assert_eq!(
            verify_applied_migrations_with_policy(&tampered, &verification, true),
            Err(MigrationDrift::ChecksumChanged {
                version: staged[0].version,
                name: staged[0].name.to_string(),
                expected: staged[0].checksum.clone(),
                recorded: "deadbeef".into(),
            })
        );
    }

    #[test]
    fn attestation_targets_cover_every_table_touched_by_staged_files() {
        for (version, tables) in CONSOLIDATION_ATTESTATION_TARGETS {
            let file = CONSOLIDATION_MIGRATION_FILES
                .iter()
                .find(|file| file.version == *version)
                .expect("target version has a staged file");
            for table in *tables {
                assert!(
                    file.content.contains(*table),
                    "version {version} attests an untouched table {table}"
                );
            }
            assert!(!tables.contains(&"migration_attestation"));
        }
        assert_eq!(
            CONSOLIDATION_ATTESTATION_TARGETS
                .iter()
                .map(|(version, _)| *version)
                .collect::<Vec<_>>(),
            vec![26, 27, 28, 29]
        );
        assert!(CONSOLIDATION_ATTESTATION_TARGETS
            .iter()
            .all(|(_, tables)| !tables.is_empty()));
    }

    /// The cross-tenant fix in 0026 must cover the whole canonical project
    /// family. This reads the embedded `.surql` sources instead of duplicating
    /// a list of table names, so a newly defined `phoenix_project*` table fails
    /// the gate until its owner-scoped grants are added.
    #[test]
    fn consolidation_permissions_cover_every_phoenix_project_table() {
        let mut defined = BTreeSet::new();
        for file in MIGRATION_FILES
            .iter()
            .chain(CONSOLIDATION_MIGRATION_FILES.iter())
        {
            for line in file.content.lines() {
                let Some(rest) = line.trim().strip_prefix("DEFINE TABLE ") else {
                    continue;
                };
                let rest = rest
                    .strip_prefix("IF NOT EXISTS ")
                    .or_else(|| rest.strip_prefix("OVERWRITE "))
                    .unwrap_or(rest);
                let name = rest
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches(';');
                if name.starts_with("phoenix_project") {
                    defined.insert(name.to_string());
                }
            }
        }
        assert!(!defined.is_empty());

        let projects = CONSOLIDATION_MIGRATION_FILES[0].content;
        const SCOPED_GRANT: &str =
            "PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner";
        for table in &defined {
            let marker = format!("DEFINE TABLE OVERWRITE {table} ");
            let start = projects
                .find(&marker)
                .unwrap_or_else(|| panic!("0026 is missing the grant for {table}"));
            let statement = &projects[start..];
            let statement = statement
                .split("\n-- @phoenix-statement")
                .next()
                .expect("statement boundary");
            assert!(
                statement.contains(SCOPED_GRANT),
                "0026 grants on {table} are not owner scoped"
            );
            assert!(
                !statement.contains("PERMISSIONS FULL") && !statement.contains("WHERE true"),
                "0026 grants on {table} allow unscoped access"
            );
        }
        assert_eq!(projects.matches(SCOPED_GRANT).count(), defined.len());
        assert!(projects.contains("fn::phoenix::assert_migration_attestation"));
    }

    /// The permission-hardening migration and its reviewed checksum. Migration
    /// files are append-only: an intentional change must be a new migration, so
    /// this pin fails first if 0109 is edited after being applied.
    const PERMISSIONS_HARDENING_VERSION: u32 = 109;
    const PERMISSIONS_HARDENING_CHECKSUM: &str =
        "521a03cad25a4ac547dcd8d468e58fb6094da71131eee8142439ea76dc5b832b";
    const OWNER_SCOPED_GRANT: &str =
        "PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner";

    fn normalize_spaces(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The `DEFINE TABLE` statements of one migration file, normalized to one
    /// line each. A definition starts a line and ends at its first `;`;
    /// continuation lines are folded in and comment lines are skipped.
    fn table_definitions(content: &str) -> Vec<String> {
        let mut definitions = Vec::new();
        let mut pending = String::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("--") || trimmed.starts_with("//") {
                continue;
            }
            if pending.is_empty() && !trimmed.starts_with("DEFINE TABLE ") {
                continue;
            }
            if !pending.is_empty() {
                pending.push(' ');
            }
            pending.push_str(trimmed);
            if let Some(end) = pending.find(';') {
                definitions.push(normalize_spaces(&pending[..end]));
                pending.clear();
            }
        }
        assert!(pending.is_empty(), "unterminated DEFINE TABLE statement");
        definitions
    }

    /// Table name and options of a normalized `DEFINE TABLE` statement.
    fn split_table_definition(definition: &str) -> Option<(String, String)> {
        let rest = definition.strip_prefix("DEFINE TABLE ")?;
        let rest = rest
            .strip_prefix("IF NOT EXISTS ")
            .or_else(|| rest.strip_prefix("OVERWRITE "))
            .unwrap_or(rest);
        let mut parts = rest.splitn(2, ' ');
        let name = parts.next()?.to_string();
        let options = match parts.next() {
            Some(options) => options.to_string(),
            None => String::new(),
        };
        Some((name, options))
    }

    /// Effective table options after applying `contents` in order, with
    /// SurrealDB's semantics: `IF NOT EXISTS` keeps the first definition until
    /// an `OVERWRITE` replaces it.
    fn effective_table_definitions(contents: &[&str]) -> BTreeMap<String, String> {
        let mut tables = BTreeMap::new();
        for content in contents {
            for definition in table_definitions(content) {
                let Some((name, options)) = split_table_definition(&definition) else {
                    continue;
                };
                if definition.starts_with("DEFINE TABLE IF NOT EXISTS ")
                    && tables.contains_key(&name)
                {
                    continue;
                }
                tables.insert(name, options);
            }
        }
        tables
    }

    fn table_options(definition: &str) -> &str {
        match definition.find("PERMISSIONS") {
            Some(index) => definition[..index].trim(),
            None => definition.trim(),
        }
    }

    fn permission_clause(definition: &str) -> Option<&str> {
        definition
            .find("PERMISSIONS")
            .map(|index| definition[index..].trim())
    }

    #[test]
    fn permissions_hardening_migration_is_embedded_and_checksummed() {
        let all = migrations(OwnerConfig::defaults());
        let hardening = all
            .iter()
            .find(|migration| migration.version == PERMISSIONS_HARDENING_VERSION);
        assert!(hardening.is_some(), "0109 must be embedded");
        let Some(hardening) = hardening else { return };
        assert_eq!(hardening.name, "0109_permissions_hardening");
        assert_eq!(hardening.kind, MigrationKind::Base);
        assert_eq!(hardening.checksum, PERMISSIONS_HARDENING_CHECKSUM);
        assert_eq!(hardening.legacy_checksum, None);
        assert_eq!(hardening.statements.len(), 4);
        assert!(hardening
            .statements
            .iter()
            .all(|statement| !statement.contains("PERMISSIONS FULL")));
    }

    /// 0109 is the final permission authority: it restates every table in the
    /// schema with the reviewed posture, so no table can keep SurrealDB's
    /// implicit FULL default. It also restores the two changefeeds 0099 changed
    /// by accident, which is why those two tables are compared to explicit
    /// pre-0099 values instead of the effective definition.
    #[test]
    fn permissions_hardening_restates_every_table_and_closes_the_full_default() {
        let defaults = OwnerConfig::defaults();
        let boot = migrations(defaults);
        let hardening = boot
            .iter()
            .find(|migration| migration.version == PERMISSIONS_HARDENING_VERSION);
        assert!(hardening.is_some(), "0109 must be embedded");
        let Some(hardening) = hardening else { return };

        // Everything applied before 0109, including the staged 0026 grants:
        // they define the reviewed posture of the phoenix_project* family.
        let before: Vec<&str> = MIGRATION_FILES
            .iter()
            .filter(|file| file.version != PERMISSIONS_HARDENING_VERSION)
            .map(|file| file.content)
            .chain([SERVER_PERMISSIONS_FILE.content])
            .chain(
                CONSOLIDATION_MIGRATION_FILES
                    .iter()
                    .map(|file| file.content),
            )
            .collect();
        let effective_before = effective_table_definitions(&before);

        let definitions = table_definitions(&hardening.statements.join("\n"));
        // 0109 restates every table that existed when it was authored. Two
        // kinds of table are legitimately absent from it: migration_attestation
        // only exists when the staged 0026 runs (and 0026 defines it with
        // PERMISSIONS NONE), and later-authored migrations (0105's agent
        // workspace tables, 0114's subagent journal, 0115's swarm store and
        // 0118's desktop records, 0124's bot learning ledger) are
        // versioned after 0109 but did not exist when it was written. Name the
        // reviewed exceptions so the exact-count guarantee stays, and require
        // an explicit NONE posture for each: nothing may keep SurrealDB's
        // implicit FULL default.
        const NOT_RESTATED_BY_0109: [&str; 25] = [
            "bot_learning_active",
            "bot_learning_proposal",
            "bot_learning_revision",
            "bot_learning_timeline",
            "bot_roster",
            "bot_section",
            "desktop_action",
            "desktop_annotation",
            "desktop_approval",
            "desktop_observation",
            "desktop_session",
            "migration_attestation",
            "phoenix_subagent_run",
            "phoenix_subagent_event",
            "phoenix_subagent_event_cursor",
            "phoenix_swarm_credential",
            "phoenix_swarm_session",
            "phoenix_swarm_task_lease",
            "phoenix_swarm_message",
            "phoenix_swarm_swarm_event",
            "phoenix_swarm_note",
            "phoenix_swarm_proposal",
            "phoenix_swarm_schema_version",
            "plan_revision_guard",
            "provider_key",
        ];
        assert_eq!(
            definitions.len(),
            effective_before.len() - NOT_RESTATED_BY_0109.len(),
            "0109 must restate every table except {NOT_RESTATED_BY_0109:?}"
        );
        for name in NOT_RESTATED_BY_0109 {
            assert!(
                effective_before.contains_key(name),
                "{name} is listed as a reviewed exception but is not part of the schema"
            );
            assert!(
                !definitions
                    .iter()
                    .any(|definition| split_table_definition(definition)
                        .is_some_and(|(defined, _)| defined == name)),
                "{name} is a reviewed exception and must not be restated by 0109"
            );
            assert_eq!(
                effective_before
                    .get(name)
                    .and_then(|definition| permission_clause(definition)),
                Some("PERMISSIONS NONE"),
                "{name} is not restated by 0109 and must carry an explicit NONE posture"
            );
        }

        for definition in &definitions {
            let Some((name, options)) = split_table_definition(definition) else {
                continue;
            };
            assert!(
                effective_before.contains_key(&name),
                "{name} is not part of the schema"
            );
            let Some(previous) = effective_before.get(&name) else {
                continue;
            };
            let expected_options = match name.as_str() {
                "memory_item" => "SCHEMAFULL CHANGEFEED 7d",
                "project" => "SCHEMAFULL CHANGEFEED 30d",
                _ => table_options(previous),
            };
            assert_eq!(
                table_options(&options),
                expected_options,
                "{name} changed an option other than permissions"
            );
            let expected_permission = if permission_clause(previous) == Some(OWNER_SCOPED_GRANT) {
                OWNER_SCOPED_GRANT
            } else {
                "PERMISSIONS NONE"
            };
            assert_eq!(
                permission_clause(definition),
                Some(expected_permission),
                "{name} has an unreviewed permission posture"
            );
        }

        // The real application order: base files, 0099, 0109, then the staged
        // consolidation files.
        let hardening_content = MIGRATION_FILES
            .iter()
            .find(|file| file.version == PERMISSIONS_HARDENING_VERSION)
            .map(|file| file.content);
        assert!(hardening_content.is_some(), "0109 must be embedded");
        let mut after: Vec<&str> = MIGRATION_FILES
            .iter()
            .filter(|file| file.version != PERMISSIONS_HARDENING_VERSION)
            .map(|file| file.content)
            .chain([SERVER_PERMISSIONS_FILE.content])
            .collect();
        if let Some(content) = hardening_content {
            after.push(content);
        }
        after.extend(
            CONSOLIDATION_MIGRATION_FILES
                .iter()
                .map(|file| file.content),
        );
        let effective_after = effective_table_definitions(&after);
        let mut owner_scoped = 0;
        for (name, definition) in &effective_after {
            let posture = permission_clause(definition);
            assert!(
                posture == Some(OWNER_SCOPED_GRANT) || posture == Some("PERMISSIONS NONE"),
                "{name} has no reviewed posture after 0109: {posture:?}"
            );
            if posture == Some(OWNER_SCOPED_GRANT) {
                owner_scoped += 1;
            }
        }
        assert!(
            owner_scoped >= 20,
            "the reviewed owner predicates were reduced to {owner_scoped}"
        );
        for table in [
            "phoenix_peer_pairing",
            "kv",
            "auth_user",
            "auth_session",
            "personal_access_token",
            "phoenix_peer_invite",
            "phoenix_meta",
            "scope_grant",
            "brain_file",
            "brain_proposal",
            "recipe_runs",
        ] {
            assert_eq!(
                effective_after
                    .get(table)
                    .and_then(|definition| permission_clause(definition)),
                Some("PERMISSIONS NONE"),
                "{table} must not keep implicit or explicit FULL access"
            );
        }
    }
}
