> **CURRENT AUTHORITY (2026-11-28):** `config/models.toml` + `config/providers.toml` (generated `config/generated/`); `llm.yaml` is import-only. See `docs/STATUS.md` for current status.

# LLM / Model Configuration Duplication Report

**Date:** 2026-11-28 · **Method:** 4 parallel read-only agents (root/YAML, JSON catalogs, Rust config, repo-wide consistency). All findings verified against live file contents; no files were edited by the analysis.

## Verdict

Model configuration has **no single source of truth**. Duplication is proven in five layers: live host config (gitignored), YAML profiles (gitignored and disabled), JSON catalogs (50 provider files + canonical), generated Rust (`models_generated.rs`), and curated Rust tables. CI cannot see the two most important conflicts: one file is ignored, the other allowlisted. Tool-version pins are the only clean area.

---

## 1. CRITICAL — active configuration forks

| # | Duplication | Evidence | Risk |
|---|---|---|---|
| C1 | `default_model` has 4+ values | `phoenix.toml:3`=`nemotron`; `.phoenix-agent-run.toml:1`=`nemotron`; `llm.yaml:84`=`chat`; `llm.example.yaml:188`=`chat`; `phoenix.toml.example:1`=`default-chat`; `deploy/phoenix.production.toml:4`=`default-chat` | Which model runs depends on which file loads; tracked template disagrees with live config |
| C2 | Two complete model registries | `phoenix.toml:15-48` (3 providers) + `:50-116` (6 models) vs `llm.yaml:49-55` + `:57-109` (3 models). `[llm] enabled=false` at `phoenix.toml:6`; loader gate `phoenix-config/lib.rs:2878-2890`. Comment at `phoenix.toml:11-13` admits the YAML loader is broken | Toggling one flag silently swaps every provider/model/budget/retry |
| C3 | `nemotron` resolves to two upstream models | `phoenix.toml:84-92` → `nvidia/nemotron-3.5-lightning:free`, ctx 1,000,000, max_out 4096; `.phoenix-agent-run.toml:31-34` → `nvidia/nemotron-3-ultra-550b-a55b:free`, max_out **128**; `phoenix.toml:98-103` defines `nemotron-ultra` with the same ultra model | Same Phoenix id = two different models with 32× different output caps |
| C4 | `eval_model` references undefined model | `phoenix.toml:982`=`nemotron`, `phoenix.toml.example:1008`=`nemotron` but example's only `[[models]]` is `default-chat` at `:903` | Copy-and-run yields invalid evolution config |
| C5 | CI blindness | `.gitignore:24,26,41,64` ignore `phoenix.toml`, `llm.yaml`, `.endpoints.env`, `.env`; gates use `git grep` (`check-endpoint-drift.ps1:192-194`); `.phoenix-agent-run.toml` is force-tracked but allowlisted at `:88` | No gate sees live model ids, endpoints, key refs or timeouts |
| C6 | Pricing conflict — `gpt-4o-mini` 16.7× | `llm.yaml:65-66`, `llm.example.yaml:101-104`, `canonical_models.json:201594-201623` = 0.15/0.60/0.075; `model_pricing.json:26-27` family `gpt-4o` = 2.5/10.0/1.25; substring matcher `phoenix-core/cost.rs:55-67` | Default chat model billed 16.7× too high |
| C7 | Pricing conflicts — other families | `o3`: `model_pricing.json:34-35` 15/60 vs canonical 2/8; `o4`: 15/60 vs 1.1/4.4; `gemini`: 1.25/5 vs canonical flash 0.3/2.5; `claude-opus`: 15/75 vs canonical 5/25; `gpt-5`: 1.25/10 vs canonical gpt-5-pro 15/120 | Systematic mis-billing; no cross-file check exists |

## 2. HIGH — catalog-level duplication

| # | Duplication | Evidence | Risk |
|---|---|---|---|
| H1 | 50 model ids defined in ≥2 of 50 provider catalogs; 34 conflict | `deepseek-v4-pro` ×7 with ctx 128k→1,048,576; `glm-5.1` ×6; `openai/gpt-oss-120b` ×5 (free vs $1.62/$6.48 at `scaleway.json:101`); `glm-5.3` ×5 (reasoning flag flips); `anthropic/claude-haiku-4.5` ×3 with prices 0.8/4 vs 1/5 | Router choice changes truncation, capability parsing and billing |
| H2 | 26 base URLs repeated; 18 genuine conflicts | OpenRouter `/api` (`phoenix.toml:39`) vs `/api/v1` (`profiles.toml:97`, `models.yaml:157`); OpenAI root vs `/v1`; Anthropic root vs `/v1`; Ollama `localhost` vs `127.0.0.1`; `zai.json:7` Anthropic wire vs `provider_metadata.json:2187` `/paas/v4`; Groq/Mistral/Cerebras full `/chat/completions` vs `/v1` | Wrong endpoint, double path suffix, wrong wire protocol |
| H3 | 35 env keys repeated; 5 auth conflicts | `zai_coding_plan.json:6` vs `provider_metadata.json:2198/2253`; `friendli.json:6` FRIENDLI_API_KEY vs `FRIENDLI_TOKEN`; `scaleway.json:6` SCW_SECRET_KEY vs SCALEWAY_API_KEY; `ovhcloud.json:6` key vs `models.yaml:6` keyless; `zai.json:42` alias `zhipu` collides with real provider | Wrong credential → 401 |
| H4 | Five overlapping model registries | `models_generated.rs:40-4545` (153 entries); `canonical_models.json` (8,874 ids); `phoenix-models/metadata.rs:22-152` (15 curated); `registry.rs:18-118` (7 curated); `models.yaml` (38 ids) + 50 provider JSONs + remote fetch chain (`model_catalog/chain.rs:59-156`) | No single authority for "what a model is"; precedence differs per path |
| H5 | 5 cost math implementations | `phoenix-ai-types/models.rs:16-44`; `provider-contracts/cost.rs:80-115`; `canonical/model.rs:78-107`; `phoenix-core/model.rs:63-102`; `model_pricing.json` | Cache-write fallback differs; UI cost disagrees with persisted cost |
| H6 | Anthropic cache logic duplicated verbatim | `phoenix-ai-types/cache_pricing.rs:5-69` vs `provider-contracts/cost.rs:11-13,129-192` (signatures already drifted) | Future multiplier changes must be made twice |
| H7 | 110 generated endpoint literals | `models_generated.rs` repeats `https://api.pinference.ai/api/v1` 110× while `phoenix_inference.rs:17-49` has the resolver | Changing the resolver silently drops bundled models |
| H8 | `default_model` declared in 8 Rust structs + 9 config sites | `phoenix-config/lib.rs:94`, `profile.rs:100`, `provider-contracts/base.rs:33`, `phoenix-models/selection.rs:25`, `router.rs:64`, `catalog_plugin.rs:20,101,110`; `lib.rs:2094-2100` validation rejects aliases that `lib.rs:4531-4540` resolver accepts | Alias-valued defaults fail validation but work at resolution |
| H9 | ~30 hardcoded model ids in Rust | `gpt-4o-mini` at `lib.rs:8013,8037,8059,8148,8177`, `onboard.rs:23,545,573,635`; `default-chat` at `lib.rs:6980,6987`, `onboard.rs:394+`, `evolution/config.rs:174-184` (rejected as sentinel!) | Contradictory semantics: id in one place, invalid sentinel in another |

## 3. MEDIUM — derived-data and schema drift

- `config/catalogs/model_pricing.json:29-39` — 3 exact duplicate rules (`o1`/`o3`/`o4`, all 15/60/7.5) and a false comment claiming they mirror catalog pricing.
- `canonical_models.json` (5.77 MB) + checked-in `.json.zst` (152 KB) — same 8,874 models; mtime heuristic is the only freshness guard.
- `provider_metadata.json:model_count` mismatches canonical in **46 of 205** entries (e.g. `aimlapi` 177 vs 170; `kilo` 397 vs 386).
- `config/qa/mirror-manifest.json` and `config/qa/mirror-triage.json` are **byte-identical** (2.4 MB each, SHA-256 `2E27F628…D93A0`) — 4.8 MB duplicated, two drift surfaces.
- `config/qa/config-schema.json` validates generic keys but **not** `api_key_env`, `catalog_provider_id`, `context_limit`, `cost`, `reasoning` — the fields that actually diverge.
- `config/schema/endpoints.schema.json` and `llm.schema.json` are referenced by validators but **do not exist**.
- 13 providers have divergent display names across `models.yaml`, `quota-claims.json`, `profiles.toml`, provider JSONs; `models.yaml:153` category `free_gateway` vs `quota-claims.json:49` tier `recurring_free`.
- `zai.json:42` alias `zhipu` collides with standalone provider `zhipu.json:2`; `ZHIPU_API_KEY` appears in 4 provider identities.
- `profiles.toml:40` default `claude-sonnet-4-5` doesn't exist in `models.yaml:317-325` (uses hyphens/dots differently).
- `canonical_mapping_report.json:2` timestamp 2026-03-10 (~263 days stale); 5 empty provider maps; `google` count 45 vs 16 actual mappings.
- `llm.yaml:64-66` lacks cached price that `llm.example.yaml:101-104` and canonical have.
- `max_output_tokens` has 5 values (128/512/1024/4096/16384-65536); `context_window` varies 30× across configs.

## 4. CLEAN AREA (no action)

Tool-version pins are single-sourced: `config/versions.json:2-5` (node 24.21.0, rust 1.99.1, pnpm 11.25.0, surrealdb 4.0.1) agrees with `rust-toolchain.toml:20`, `Cargo.toml:398`, `frontend/package.json:6,9`, enforcement at `check-endpoint-drift.ps1:120-127` and Rust test `versions.rs:208-252`.

---

## Consolidation plan

**Single sources of truth:**
1. `config/catalogs/canonical/canonical_models.json` — model identity, cost, context, capabilities.
2. `config/catalogs/canonical/provider_metadata.json` — endpoint, env, display name, aliases.
3. One `config/models.yaml` — operator-facing profile/pointer layer, no pricing.
4. `config/versions.json` — toolchains (already clean).
5. `.env.example` — secret variable names only.

**Generate, never hand-maintain:** `model_pricing.json`, `canonical_models.json.zst`, `models_generated.rs`, curated Rust tables, `config-schema.json`, QA mirrors.

**Consumers needing adapters:** `phoenix-config/lib.rs:78-79,2867-2909,3044-3060,4448-4598`; `catalog_loader.rs:20-108`; `profile.rs:6-10,133-137`; `phoenix-core/cost.rs:26-32,55-67`; `phoenix-models/{metadata,registry,adapters,router,auxiliary}.rs`; model-providers fallback constants; `onboard.rs:14-72`; `config-schema-check.mjs`.

**Order:** (1) canonical catalog as authority → (2) collapse `default_model` to one resolver → (3) one cost engine → (4) replace 110 generated URLs with the resolver → (5) one env-var catalog + one schema covering `phoenix.toml`/`llm.yaml` → (6) CI consistency job comparing ignored live config to tracked templates.

## Totals

- 4 active/example registries, 50 provider catalog files, 431 catalog model entries, 8,874 canonical ids, 153 generated Rust models.
- 50 duplicated ids (34 conflicting), 26 duplicated base URLs (18 conflicting), 35 duplicated env keys (5 auth conflicts).
- 5 cost engines, 3 exact duplicate pricing rules, 7 families contradicting canonical, 46/205 stale model counts.
- 4 gitignored config files invisible to CI; 0 model-config consistency jobs despite a gate comment claiming one.
