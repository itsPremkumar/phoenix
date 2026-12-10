# Why `catalog.v1.json` is still here (KEEP — blocked deletion)

This file is **not** a model-configuration authority. It is an offline snapshot of the
legacy third-party PrimeIntellect `catalog.v1.json` payload, kept solely so
`tests/integration/phoenix-models/parity.rs` can exercise
`parse_model_catalog` / `parse_provider_model_catalog` against a real
`schemaVersion: 1` payload (1,197 entries, 31 providers).

Current authorities are `config/models.toml` and `config/providers.toml`, with the
generated cache `config/generated/model-catalog.json` (8,875 canonical entries).

Deletion is blocked because the two formats are **not interchangeable**:

- `config/generated/model-catalog.json` uses `schema_version`, `canonical_id`,
  `capabilities`, `cost_per_million`, `upstream_name` (see
  `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:82-106`);
  `parse_model_catalog` requires `schemaVersion: 1` plus `id`, `name`, `api`,
  `provider`, `baseUrl`, `reasoning`, `input`, `cost`, `contextWindow`,
  `maxTokens` (`.../model_catalog/schema.rs:24-46,62-75`).
- `parity.rs:6` consumes the fixture with `include_str!`, while
  `docs/ARCHITECTURE.md` invariant I7 (`:98`; see also `:75`) requires the
  generated cache be loaded from disk, never `include_str!` (the former
  `PROFESSIONAL_MODEL_CONFIG_ARCHITECTURE.md:70` citation is now a generated
  stub pointing at Appendix F).
- A rewrite of the Rust assertions (1,197/31 counts and the
  `headers.is_none()` check) must be verified by running `parity.rs`.

## Provenance / integrity note

- Fixture: `tests/integration/phoenix-models/fixtures/catalog.v1.json` — legacy
  `schemaVersion: 1` payload (1,197 entries, 31 providers), intentionally KEEP.
- SHA-256 of the exact fixture bytes:
  `6b79a1edce9e5b203d4ef53e65363d8801247ef6690ca991d038e589dbc185ed`.
- Reason: `parity.rs` parses this payload with `include_str!` and asserts the
  legacy counts and headers behavior. The byte hash is recorded here, not in
  the JSON: a comment/provenance field is not valid JSON, and adding a key would
  change the parsed bytes the fixture tests assert against. The fixture is
  never edited as part of config cleanup.

When the parser tests are migrated to the canonical adapter, delete this file and
this note together.
