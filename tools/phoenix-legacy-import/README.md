# Isolated legacy importer

This one-time conversion tool is **outside the production workspace**. It is not
a runtime backend, automatic startup migration, or database fallback. The legacy
source driver must never become a dependency of `phoenix-storage-surrealdb`.

Use a verified, consistent source backup with its writer stopped. The source is
opened read-only. The destination must be a new, nonexistent directory; a failed
conversion stays isolated for inspection. Existing Phoenix datastores are never
overwritten by this tool.

```powershell
cargo run --manifest-path tools/phoenix-legacy-import/Cargo.toml -- SOURCE_FILE NEW_TARGET_DIRECTORY
```

The importer preserves typed mappings and reports archive-only rows separately.
An archive is not operational parity. Do not cut over without record counts,
ownership/relationship/accounting validation, application parity tests, and a
backup/restore rehearsal. This tool has not been run against user data during the
storage consolidation.
