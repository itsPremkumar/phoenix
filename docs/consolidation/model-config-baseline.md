# Model-config consolidation baseline (2026-12-05)

Recorded from the repo at the start of the consolidation work. `.tmp` captures are not committed.

## Authorities

| File | SHA-256 | Size | Entries |
|---|---|---|---|
| `config/models.toml` | `B95EBED6672516F25C92CF04FBDBE7460DD9AB784257B9C2178BD601DC2E802B` | 4.3 MB | 8,874 `[[models]]` |
| `config/providers.toml` | `78DAFF0015F374B5340D4E9F9CAA8D831F241D39CA8B078FB00416A40849630C` | 61 KB | 232 `[[providers]]` |
| `config/spec/model-config-invariants.json` | (shared rule spec) | 6.6 KB | counts: models 8874, providers 232 |

The `providers.toml` header says "MIGRATED ... (205 providers)"; the file has 232 blocks and the spec expects 232. The header is the stale part.

## Generated artifacts

| File | SHA-256 |
|---|---|
| `config/generated/catalog-manifest.json` | `6C3474ECA38BFF7512D608DFB66DF5B573C11644489D0E7AB284D0B6260E211C` |
| `config/generated/model-catalog.json` | `610CB6BCB9367AF0112DE8A8992E2D1C49EC35E39A1F0108F4B6265A0E34A3CB` |
| `config/generated/model-pricing.json` | `D0545A83B3B4311CDDE2D7C4969E287AD6165AB596DD43741B7EE35538F26CFE` |

`node scripts/generate-model-config.mjs --check` → generated artifacts are up to date.

## Validator results

- `node scripts/check-model-config.mjs` → **10 passed, 0 failed**, 2 advisory `E_PRICE_KEY_COLLISION` groups:
  - `moark/deepseek-v4-flash` (input 0.15/output 0.3) vs `moark/DeepSeek-V4-Flash` (input 0.5/output 0.5) — different prices for case-insensitive duplicates.
  - `nano-gpt/moonshotai/kimi-k2-instruct` pair — identical prices.
- `phoenix config models doctor` → **FAILS**:
  `error: invalid model config projection from node: invalid type: map, expected a sequence at line 1 column 394`
  Root cause: `ModelFact.capabilities` in `crates/hosts/phoenix-cli/src/commands/config/models.rs` is `Vec<BTreeMap<String, String>>`, but every authority entry uses a single `[models.capabilities]` table (8,874 tables, 0 `[[models.capabilities]]` blocks) and the projection passes the parsed TOML through unchanged. The struct comment's "Every `[[models.capabilities]]` block" premise is stale.

## Runtime log context (from the installed service)

- Repeated `a legacy eval/judge pointer does not resolve; repaired from configured model policy` (thousands of times per process) → the repair is not cached.
- `runtime model config is not applied; status="rejected"` dated 2026-12-01, with `E_LIMIT_INVALID`, `E_ENV_VALUE` and `E_CAP_INVALID` details; the current binary loads the catalogue (`models list` exits 0), so re-check after the doctor fix.

## Manifest counts

- `crates/contracts/phoenix-model-config`: `validate.rs` 57 KB, `schema.rs` 17 KB, `rules_generated.rs` 7.6 KB, `resolve.rs` 10 KB.
- `scripts/`: `check-model-config.mjs` 29 KB, `generate-model-config.mjs` 23 KB, `generate-model-rules.mjs` 6 KB, `model-config-projection.mjs` 9.5 KB.
