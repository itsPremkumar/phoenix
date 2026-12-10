# Legacy model-loader callers (2026-12-05)

Every reference to `catalog_loader`, the packaged `model_catalog_text` /
`provider_profiles_text` blobs, or the `PHOENIX_MODEL_CONFIG_V2` rollback flag,
with what has to happen before the legacy path can be deleted. The new path is
`phoenix-config::model_config` over `config/models.toml` + `config/providers.toml`.

## The loader and its re-export surface

| File:line | What it is | Action |
|---|---|---|
| `crates/kernel/phoenix-config/src/catalog_loader.rs` | The legacy loader (env overrides, ancestor discovery, packaged blobs in `OnceLock`s) | Delete only after every row below is migrated and one rollback release has shipped |
| `crates/kernel/phoenix-config/src/lib.rs:14` | `pub mod catalog_loader;` | Remove with the loader |
| `crates/kernel/phoenix-config/src/lib.rs:27` | `pub use catalog_loader::{model_catalog_text, provider_profiles_text};` | Point callers at `model_config` first |
| `crates/kernel/phoenix-config/src/profile.rs:13` | `pub use crate::catalog_loader::provider_profiles_text;` | Same |

## The rollback flag readers

| File:line | What it decides | Action |
|---|---|---|
| `crates/kernel/phoenix-core/src/cost.rs:172-228` | Which cost authority prices a model | New path already available; delete the `off` branch with the flag |
| `crates/contracts/phoenix-provider-contracts/src/canonical/registry.rs:60-197` | Whether the canonical registry is authoritative | New path already available; same |
| `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:11-210` | Runtime catalogue transport | `shadow` already means on; remove `off` |
| `crates/plugins/models/phoenix-models/src/model_catalog/chain.rs:67` (struct doc), `:105` (`PHOENIX_MODEL_CONFIG_V2=off` in `ModelCatalog::with_urls`) | Legacy clone fallback | Remove the fallback branch |
| `crates/plugins/models/phoenix-models/src/model_catalog/bundled.rs:95` | Packaged blob fallback | Remove with the blobs |
| `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs:83-345` | Provider overlay switch | Remove the flag and keep the authority path |
| `crates/hosts/phoenix-cli/src/server/serve.rs:340` | Comment only | Update the comment |

## Catalog-file env readers (added 2026-12-10)

Same-env readers not in the flag table above; both honour
`PHOENIX_MODEL_CATALOG_FILE`:

| File:line | What it is | Action |
|---|---|---|
| `crates/contracts/phoenix-provider-contracts/src/canonical/registry.rs:20` | `GENERATED_CATALOG_FILE_ENV` constant | Dies with the loader env overrides |
| `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:24` | `RUNTIME_MODEL_CATALOG_FILE_ENV` constant | Same |

`scripts/qa/rust-bypass-baseline.json` also references `catalog_loader.rs`
(line 1835); update that baseline when the loader is deleted.

## Classification summary

- **Already on the new path:** every runtime reader above defaults to V2; the
  legacy branch runs only with an explicit `PHOENIX_MODEL_CONFIG_V2=off`.
- **Needs a new-path equivalent before deletion:** nothing found in this scan -
  the flag readers all have a V2 branch. The packaged blobs in `lib.rs` /
  `profile.rs` are the only artifacts without a direct replacement, and they are
  consumed only through the re-exports listed above.
- **External surface to keep documented:** `PHOENIX_MODEL_CATALOG_FILE` /
  `PHOENIX_PROFILE_CATALOG_FILE` env overrides die with the loader; their
  replacement is the authority files themselves. Note this in the release notes.

## Deletion order

1. Move re-export consumers (`lib.rs:27`, `profile.rs:13`) to `model_config`.
2. Delete the `off` branches in the flag readers, one file per commit, with the
   existing tests updated to the authority behavior (never deleted).
3. Remove the flag constant and env handling.
4. Delete `catalog_loader.rs` and the packaged blobs.
5. Run `rg "catalog_loader|PHOENIX_MODEL_CONFIG_V2" crates` → expected: no matches.
