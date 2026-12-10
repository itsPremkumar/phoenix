# Phoenix — Complete LLM / Model-Provider Configuration Duplication Inventory

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> Date: 2026-11-28 · Status: **read-only analysis** — no config or source file was modified.
> Method: 4 parallel read-only analysis agents, full TOML/JSON parses using the repository's own
> generator (`scripts/generate-model-config.mjs`), SHA-256 hash verification, set comparisons,
> `git diff --no-index`, and line-level sampling. Complementary docs:
> `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`, `docs/LLM_MODEL_CONFIG_DUPLICATION_REPORT.md`,
> `docs/MODEL_CONFIG_CONSOLIDATION_PLAN.md`, `docs/MODEL_CONFIG_DUPLICATION_DELETION_PLAN.md`,
> `docs/PROFESSIONAL_MODEL_CONFIG_ARCHITECTURE.md`.
>
> **Purpose of this file:** a single, exhaustive list of *every place* where LLM / model-provider
> configuration is duplicated, with exact paths and evidence. Focus: **root folder** and
> **`config/` folder**, followed by the full repo-wide surface (scripts, crates, constants,
> schemas, docs, tests).

---

## 0. Verified totals (corrected, supersedes partial counts in earlier reports)

| Metric | Verified value |
|---|---|
| Model identities | **8,874** — identical in `config/models.toml`, `config/catalogs/canonical/canonical_models.json`, `config/generated/model-catalog.json`; priced again in `config/generated/model-pricing.json` |
| Byte-exact chain | `canonical_models.json` → (migration) → `models.toml` SHA `a6c9819899bcc055bfb36c9e4c9d31e115a5ecfd189bcb56893eb6fdc51da15d` → (generator) → `model-catalog.json` SHA `0feb0f38b5d84c033f9c52043d39f66410b4a57bae3355ce069262614bdc6d81` + `model-pricing.json` SHA `d0545a83b3b4311cdde2d7c4969e287ad6165ab596dd43741b7ee35538f26cfe` — all recorded in `config/generated/catalog-manifest.json`; zero value drift |
| JSON key defect | `config/generated/model-pricing.json`: **8,874 entries but 8,872 unique keys** — 2 case-collision pairs break strict JSON parsers |
| Provider identities | **205** in `config/providers.toml` and `config/catalogs/canonical/provider_metadata.json` — 205/205 ID overlap, 199/205 identical on id+display_name+base_url+env |
| Provider coverage gap | Models reference **232 provider prefixes**, but only **205 provider records** exist → 27 prefixes have no provider entry |
| Legacy provider catalogs | **50** JSON files, 431 model entries / 347 distinct names; 24/50 IDs overlap `providers.toml`, 14 of those have drifted base URLs |
| Root template duplication | `phoenix.toml` ↔ `phoenix.toml.example`: 340 insertions / 299 deletions, 139 identical non-comment lines, 175/271 values verbatim |
| `default_model` | **6+ conflicting sites**; `nemotron` resolves to two upstream models with a **32× output-cap difference** |
| QA mirror duplication | `config/qa/mirror-manifest.json` == `config/qa/mirror-triage.json`, SHA `2E27F62889663EA40ED03FFF35935475E2801A9265A9B7F1D223FDFFA6BD93A0` (2.4 MB each) |
| Clean area | `config/versions.json` only — single-sourced, gate-enforced |

---

## 1. ROOT FOLDER — full file inventory

Every file in the repository root, with its duplication status. Files without LLM duplication are
marked `clean / unrelated` so the list is complete.

| # | File | Bytes | LLM/model/provider config role | Duplication status |
|---|---|---:|---|---|
| 1 | `.cargo-env.sh` | 383 | build env | clean / unrelated |
| 2 | `.endpoints.env` | 182 | host/port env template | **duplicate** of `config/endpoints.json` (9 values) — R11 |
| 3 | `.env` | 1,036 | live secrets (gitignored) | **duplicate** key names in ≥10 files — R10 |
| 4 | `.env.example` | 2,530 | secret-name template | **duplicate** of `config/secrets.example.env`; false OpenRouter pointer — R09/R10 |
| 5 | `.gitattributes` | 197 | git config | clean |
| 6 | `.gitignore` | 1,632 | ignores live config | governance gap: ignores 5 live config files — R14 |
| 7 | `.phoenix-agent-run.toml` | 555 | second root host config | **duplicate** provider/model block of `phoenix.toml` — R03 |
| 8 | `Cargo.lock` | 376,881 | dependency lock | clean |
| 9 | `Cargo.toml` | 30,347 | workspace manifest | clean (toolchain pin cross-checked) |
| 10 | `deny.toml` | 481 | cargo-deny config | clean |
| 11 | `dev-backend.ps1` | 8,946 | dev script | port literals duplicated (see A5) |
| 12 | `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` | 31,010 | master plan | **duplicate** narrative with 6 docs — SC/E1 |
| 13 | `install-surrealdb.ps1` | 7,131 | installer | clean / ports only |
| 14 | `install.ps1` | 6,095 | installer | clean / ports only |
| 15 | `install.sh` | 2,994 | installer | clean / ports only |
| 16 | `llm.example.yaml` | 7,679 | complete YAML template | **near-duplicate** of `llm.yaml` (182 ins/39 del) — R04 |
| 17 | `llm.schema.json` | 11,784 | draft‑07 schema | **duplicate** field vocabulary of 3 authority schemas — R12 |
| 18 | `llm.yaml` | 3,396 | live LLM YAML (gitignored, disabled) | **duplicate** providers/models/defaults — R02/R04 |
| 19 | `package-windows.ps1` | 4,903 | packaging | clean |
| 20 | `phoenix.toml` | 52,939 | live host config (gitignored) | **whole-file near-duplicate** of example + inline registries — R01/R02 |
| 21 | `phoenix.toml.example` | 55,888 | tracked template | near-copy of live config + deprecated inline tables — R01/R13 |
| 22 | `rust-toolchain.toml` | 1,031 | toolchain pin | clean (agrees with `config/versions.json`) |
| 23 | `setup.cmd` | 103 | setup shim | clean |
| 24 | `setup.ps1` | 30,476 | setup script | env-name literals (`OPENROUTER_API_KEY`) — K2 |
| 25 | `setup.sh` | 3,096 | setup script | ports only |
| 26 | `start.ps1` | 3,655 | dev script | ports only |

Root dirs (for completeness): `.cargo`, `.git`, `.github`, `.npm-cache`, `.phoenix`, `.pnpm-store`,
`.tmp`, `agent-workspace`, `apps`, `assets`, `config`, `crates`, `deploy`, `docs`, `examples`,
`frontend`, `phoenix.surrealdb`, `scripts`, `seed`, `tests`.

### R01 — `phoenix.toml` ↔ `phoenix.toml.example` (HIGH)
- `git diff --no-index --stat`: 340 insertions / 299 deletions; 139 identical non-comment lines.
- Identical blocks: `[llm]` (`phoenix.toml:5–9` ↔ example `:16–21`); entire `[memory]` defaults
  (`phoenix.toml:211–258` ↔ example `:93–137`); `[auxiliary]`/credentials (`:411–428` ↔ `:356–373`);
  `[orchestrator]` (`:430–434` ↔ `:375–379`); `[delegation]` (`:474–481` ↔ `:464–473`);
  `namespace/database = "phoenix"` (`:184–185` ↔ `:69–70`).
- Hazardous divergence: `[agent] max_steps` `phoenix.toml:822 = 60` vs example `:835 = 6`;
  `[evolution] eval_model` `:982 = "nemotron"` vs example `:1034 = "default-chat"`;
  `[orchestrator] enable_subagents` `:431 true` vs example `:376 false`;
  `[security] workspace_roots` `:519 ["agent-workspace"]` vs example `:536 ["."]`.

### R02 — Active inline `[[providers]]`/`[[models]]` in `phoenix.toml` (HIGH)
- `llm.yaml:7–8` says providers/models live in the separate file; `phoenix.toml:11–13` admits the
  loader workaround. `phoenix.toml:15–48` defines 3 providers; `:50–116` defines 6 models.
- `phoenix.toml:36–40` openrouter / `https://openrouter.ai/api` / `env:OPENROUTER_API_KEY` ↔
  `llm.yaml:50–52` `preset: openrouter` / `api_key_env: OPENROUTER_API_KEY`.
- `phoenix.toml:16–19` local ollama `http://localhost:11434` ↔ `llm.example.yaml:80–83`
  `http://127.0.0.1:11434`.
- `phoenix.toml:25–33` id `ovh` ↔ `config/providers.toml:1500–1505` id `ovhcloud`, **same URL**,
  one keyless, one with `OVHCLOUD_API_KEY`.
- `phoenix.toml:83–94` `nemotron` → `nvidia/nemotron-3.5-lightning:free` vs
  `config/models.toml:200202` `nemotron = "aihubmix/nemotron-3.5-lightning-free"`.
- `phoenix.toml:97–105` `nemotron-ultra` ↔ `config/models.toml:200203`.

### R03 — `.phoenix-agent-run.toml` second host config (MEDIUM-HIGH)
- `:1` `default_model = "nemotron"` == `phoenix.toml:3`.
- `:22–28` openrouter provider copy of `phoenix.toml:35–40`.
- `:30–34` `nemotron` → `nvidia/nemotron-3-ultra-550b-a55b:free`, `max_output_tokens = 128`
  vs `phoenix.toml:84–92` out 4,096 — **32× cap difference for one id**.

### R04 — `llm.yaml` ↔ `llm.example.yaml` (HIGH)
- 182 insertions / 39 deletions; same key tree.
- Identical: `version/profile` (`:13–14` ↔ `:17–18`); `default_provider: openrouter`
  (`:21` ↔ `:25`); retry values (`:25–29` ↔ `:29–33`); openrouter headers (`:50–55` ↔ `:61–66`);
  `chat` model + pricing 0.15/0.60 (`:58–72` ↔ `:100–116`); `fast` (`:87–95` ↔ `:118–123`);
  `vision` (`:101–109` ↔ `:125–130,207–216`).
- Divergent: `max_output_tokens` 1024 vs 4096 (`:34` ↔ `:40`); budgets 200k/$1/40/80/600 vs
  400k/$2/60/120/900 (`:42–47` ↔ `:48–53`); example adds `cached_input_per_million` (`:110`).

### R05 — `config/models.toml` model facts/aliases duplicate the YAML (HIGH)
- `config/models.toml:1–7` claims sole authority; `llm.example.yaml:11–14` calls itself deprecated.
- `models.toml:200200` `chat = "openai/gpt-4o-mini"` ↔ `llm.yaml:58–60`.
- `models.toml:200207` `vision = "google/gemini-2.5-pro"` vs `llm.yaml:101–106` vision=`gpt-4o-mini` — **alias conflict**.
- `models.toml:200201` `chat-fast = anthropic/claude-haiku-4.5` vs `llm.example.yaml:118–123` fast=`gpt-4o-mini` — **alias conflict**.
- `models.toml:200208` `qwen/qwen3.8-27b = groq/qwen/qwen3.8-27b` overlaps `phoenix.toml:50–55`
  and `config/operator/models.example.toml:43–46`.

### R06 — `config/operator/models.example.toml` duplicates defaults (MEDIUM)
- `:16–21` = `llm.yaml:21,25–28` verbatim values; `:23–28` = `llm.yaml:42–47` verbatim;
  `:35–38` = `llm.yaml:87–95`; `:30–33` default/eval/judge=`chat` vs `phoenix.toml:982` eval=`nemotron`.

### R07 — Budget/retry values duplicated 4–6 ways (MEDIUM)
- `llm.example.yaml:48–53` = commented `phoenix.toml.example:905–909` = partially active
  `phoenix.toml:892–895` + `[evolution]` `:1015–1016`.
- `config/defaults/service.toml:97–100,115,121–127` partially matches `llm.example.yaml:29–35`.

### R08 — Provider definitions duplicated across 6+ config files (HIGH)
- `config/providers.toml:1500–1505` ovhcloud URL = `phoenix.toml:26–30` ovh URL.
- `config/catalogs/profiles.toml:12–19` openai URL/env = `phoenix.toml.example:485–493`.
- `config/catalogs/providers/groq.json:6–7` `/v1/chat/completions` vs `profiles.toml:105–112` `/v1`.
- `profiles.toml:57–64` ollama `127.0.0.1:11434` vs `providers.toml:1434–1441` ollama-cloud alias.
- `profiles.toml:69–76` lmstudio `/v1` vs `llm.example.yaml:85–88` no suffix.
- 22 of 186 `api_key_env` names in `providers.toml` and 47 in provider JSONs are identical;
  `providers.toml:2283–2294` `[shared_env]` restates names written in each provider block.

### R09 — Claimed canonical provider absent from the authority (HIGH)
- `.env.example:9`, `config/secrets.example.env:7–9` say OpenRouter is canonical in
  `config/providers.toml`; a full scan of its 205 ids finds **no `openrouter`, `openai`, `groq`, `ovh`**.
- The only definition is `config/catalogs/profiles.toml:94–100`.

### R10 — Env-variable names duplicated across 5+ files (MEDIUM-HIGH)
- `OPENROUTER_API_KEY`: `.env:3`, `.env.example:10`, `config/secrets.example.env:9`,
  `llm.yaml:52`, `llm.example.yaml:63,68,144`, `phoenix.toml:40`, `profiles.toml:100`.
- `OPENAI_API_KEY`: `.env:8`, `.env.example:14`, `secrets.example.env:13`, `llm.example.yaml:72`,
  `phoenix.toml.example:493,755,759`, `profiles.toml:19`, `_BACKUP` at `llm.example.yaml:68`,
  `phoenix.toml:428`, `phoenix.toml.example:373`.
- `ANTHROPIC_API_KEY`: `.env:9`, `.env.example:15`, `secrets.example.env:14`,
  `llm.example.yaml:77`, `phoenix.toml:489`, `phoenix.toml.example:508`, `profiles.toml:34`.
- `ZHIPU_API_KEY`: `.env.example:17`, `secrets.example.env:16`, `providers.toml:2211,2214,2266,2277,2294`,
  `profiles.toml:204`.
- `GROQ_API_KEY`/`DEEPSEEK_API_KEY`: `.env:11–12`, `.env.example:19–20`, `secrets.example.env:18–19`,
  `profiles.toml:88,112`, `providers.toml:535`.
- `PHOENIX_SURREAL_PASSWORD`: `.env:23`, `.env.example:55`, `secrets.example.env:24`,
  `phoenix.toml:201,208`, `phoenix.toml.example:79`.
- `PHOENIX_LINK_KEY`: `.env:24`, `phoenix.toml:1150`.
- `PHOENIX_PEER_NETWORK_GITHUB_TOKEN`: `.env.example:36`, `secrets.example.env:30`,
  `phoenix.toml.example:1179`.

### R11 — Endpoints duplicated 3 ways (LOW-MEDIUM)
- `.endpoints.env:1–8` ↔ `config/endpoints.json:2–10` (9 values, 1:1).
- `phoenix.toml:119–120` bind/port; example `:6–7` commented.
- `phoenix.toml:196,204` `ws://127.0.0.1:8000`; `profiles.toml:61,73,310` local ports.

### R12 — Schema vocabulary duplicated across `llm.schema.json` + 3 authority schemas (MEDIUM)
- Ownership doctrine restated in each file's `description` (line 5 of each).
- Capability states: `llm.schema.json:245` includes `"unknown"`; `config/schema/models.schema.json:24`
  does not.
- Pricing: `llm.schema.json:269–277` `*_per_million` vs `models.schema.json:85–94` `input/output/cache_*`.
- Budgets: `llm.schema.json:278–295` and `config/schema/operator.schema.json:33–43` — same 5 keys.
- Provider: `llm.schema.json:99–171` (17-entry `preset` enum `:106–123`, `base_url :141–144`,
  `api_key_env :145–151`) vs `config/schema/providers.schema.json:28–67`.
- `llm.schema.json` allows inline `api_key` (`:152–155`) and `api_key_env` arrays; authority schema forbids both.

### R13 — Tracked vs live legacy model sets differ (MEDIUM)
- `phoenix.toml.example:475–482,918–923` deprecation banners; `:484–493` openai-compatible;
  `:925–934` `default-chat`/`gpt-4o-mini` out 16,384.
- `phoenix.toml:1–2` claims data lives elsewhere while `:15–116` defines nemotron/ovh free models.

### R14 — Governance blindness (MEDIUM)
- `.gitignore:24,26,31,41,64–67` ignore `phoenix.toml`, `llm.yaml`, `.phoenix-agent-run.toml`,
  `.endpoints.env`, `.env`; `check-model-config.mjs` gates only the new TOML authority.

---

## 2. CONFIG FOLDER — full file inventory

### 2.1 `config/` root files

| File | Bytes | Duplication status |
|---|---:|---|
| `config/models.toml` | 4,346,926 | **AUTHORITY**; 8,874 models; internal repetition (3,719 unique upstream names, one tags line ×2,906); see CAT-1/4 |
| `config/providers.toml` | 53,568 | **AUTHORITY**; 205 ids; 97.1% duplicate of `provider_metadata.json`; 27 prefixes missing; CAT-6 |
| `config/endpoints.json` | 176 | source of truth for ports; duplicated in `.endpoints.env` — R11 |
| `config/owner.json` | 136 | clean (identity) |
| `config/protocol.json` | 324 | clean (wire contracts) |
| `config/repo.json` | 93 | clean |
| `config/secrets.example.env` | 1,119 | **duplicate** of `.env.example` (same 5 key names) — K2 |
| `config/security-redaction.json` | 6,435 | clean |
| `config/versions.json` | 89 | **clean** — single source of toolchain pins |

### 2.2 `config/catalogs/`

| File | Bytes | Duplication status |
|---|---:|---|
| `catalogs/models.yaml` | 13,664 | 18 providers/38 models, 0/38 canonical ids; 10/18 provider ids overlap; CAT-9 |
| `catalogs/model_pricing.json` | 1,890 | **conflicting second pricing engine**; 10 substring rules, 3 byte-identical; CAT-8 |
| `catalogs/profiles.toml` | 9,310 | 26 provider profiles; 0/6 canonical model refs; CAT-10 |
| `catalogs/quota-claims.json` | 2,623 | 12 providers, 9/12 prefixes match; mojibake byte in `"paid"`; CAT-10 |
| `catalogs/voice_models.json` | 553 | 10 engine keys; 1 prefix collision; CAT-10 |
| `catalogs/themes/dark.json` | 2,229 | clean (UI theme) |
| `catalogs/themes/light.json` | 2,238 | clean (UI theme) |
| `catalogs/themes/phoenix.json` | 2,382 | clean (UI theme) |

### 2.3 `config/catalogs/canonical/`

| File | Bytes | Duplication status |
|---|---:|---|
| `canonical_models.json` | 5,769,075 | **8,874 models** = `models.toml` byte-exact migration; CAT-1 |
| `canonical_models.json.zst` | 152,765 | zstd-compressed mirror (magic `28 b5 2f fd`); CAT-5 |
| `provider_metadata.json` | 56,189 | **205 providers** = `providers.toml`; `model_count` stale 46/205; CAT-6 |
| `canonical_mapping_report.json` | 140,532 | stale alias map; 124/218 valid canonical ids → **94 dangling**; CAT-7 |

### 2.4 `config/catalogs/providers/` — all 50 provider JSON files

All share the same 8-key skeleton (`name`, `engine`, `display_name`, `description`, `api_key_env`,
`base_url`, `models`, `supports_streaming`), enforced at `config/qa/config-schema.json:5–47`.
`engine="openai"` in 48/50, `supports_streaming:true` in 50/50, `base_url` suffix
`/chat/completions` in 16 files, `${...}` templates in 11, `/v1` in 18, root in 5.

1. `aigateway.json` (2,634) — base_url ends `/chat/completions`
2. `aimlapi.json` (1,446) — headers superset
3. `alibaba.json` (1,488)
4. `atomic_chat.json` (1,033) — local `${ATOMIC_CHAT_HOST}` template
5. `celeris.json` (889)
6. `cerebras.json` (1,051) — `/chat/completions`; `setup` block duplicated with 3 others
7. `deepseek.json` (1,115) — `setup` duplicate; `headers: null`
8. `empiriolabs.json` (1,323) — URL drift vs `providers.toml:607–614`
9. `eurouter.json` (6,514) — 10 shared model names with opencode files
10. `fireworks.json` (1,471)
11. `friendli.json` (996) — `FRIENDLI_API_KEY` conflicts with canonical `FRIENDLI_TOKEN`
12. `futurmix.json` (858)
13. `groq.json` (1,594) — `/chat/completions`; `GROQ_API_KEY`; 5 shared `gpt-oss-120b` entries
14. `iflytek.json` (1,309)
15. `iflytek_astron.json` (1,969)
16. `inception.json` (377) — minimal template example
17. `ionet.json` (1,271)
18. `llama_swap.json` (706) — local port 8080 template
19. `lmstudio.json` (934) — `${LMSTUDIO_HOST}/v1/chat/completions` vs `providers.toml:1059`
20. `lynkr.json` (762) — local port 8081
21. `meta.json` (1,756)
22. `minimax.json` (715) — one of 2 `engine="anthropic"`; URL vs `providers.toml:1158`
23. `mistral.json` (1,300) — `/chat/completions`; absent from `providers.toml`
24. `moonshot.json` (1,290)
25. `nearai.json` (1,206)
26. `novita.json` (1,031) — URL vs `profiles.toml:165`
27. `nvidia.json` (855) — `setup` duplicate
28. `ollama_cloud.json` (381) — `headers: null`
29. `omlx.json` (590) — local port 8000
30. `opencode_go.json` (2,515) — 11 shared names with `opencode_zen.json`; URL drift
31. `opencode_zen.json` (1,172) — URL drift vs `providers.toml:1445`
32. `opper.json` (1,547)
33. `orcarouter.json` (1,245) — byte-identical `headers` block (3 files)
34. `ovhcloud.json` (3,801) — `/chat/completions` + key vs `models.yaml:6` keyless
35. `perplexity.json` (757)
36. `pleumrouter.json` (1,104) — byte-identical `headers` block (3 files)
37. `routstr.json` (1,486) — 10 shared names with eurouter
38. `sakana.json` (821) — `headers: null`
39. `saladcloud.json` (1,435)
40. `saygm.json` (860)
41. `scaleway.json` (3,012) — `SCW_SECRET_KEY` vs canonical `SCALEWAY_API_KEY`
42. `tanzu.json` (824)
43. `tensorix.json` (1,423) — `headers: null`
44. `together.json` (1,284) — absent from `providers.toml`
45. `trustedrouter.json` (1,334)
46. `venice.json` (603)
47. `vercel_ai_gateway.json` (4,440) — byte-identical `headers` block (3 files)
48. `zai.json` (1,527) — alias `zhipu` collision; Anthropic URL vs `providers.toml:2206`
49. `zai_coding_plan.json` (848) — env conflict vs canonical `ZHIPU_API_KEY`
50. `zhipu.json` (1,135) — `ZHIPU_API_KEY` shared with `zai.json`

**27 provider prefixes with no record in `config/providers.toml`:**
`aihubmix`, `amazon-bedrock`, `anthropic`, `azure-cognitive-services`, `azure`, `cerebras`,
`cloudflare-ai-gateway`, `cohere`, `deepinfra`, `gitlab`, `google-vertex-anthropic`,
`google-vertex`, `google`, `groq`, `merge-gateway`, `mistralai`, `openai`, `openrouter`,
`perplexity`, `qvac`, `salad-cloud`, `sap-ai-core`, `togetherai`, `venice`, `vercel`, `watsonx`, `x-ai`.

### 2.5 `config/defaults/` (5 files)

| File | Bytes | Duplication status |
|---|---:|---|
| `defaults/agent.toml` | 1,063 | `code_mode_timeout_ms = 120000` (R07) |
| `defaults/autonomy.toml` | 2,750 | timeouts 3600/600 repeated |
| `defaults/harness.toml` | 942 | `harness_max_steps = 24` (third steps value) |
| `defaults/memory.toml` | 1,970 | minor overlap |
| `defaults/service.toml` | 2,919 | `:97–100,115,121–127` partially = `llm.example.yaml:29–35` |

### 2.6 `config/generated/` (3 files)

| File | Bytes | Duplication status |
|---|---:|---|
| `generated/model-catalog.json` | 6,466,525 | 8,874 models + 9 aliases + 205 providers; byte-exact generated mirror; CAT-2 |
| `generated/model-pricing.json` | 1,104,079 | 8,874 price entries / **8,872 unique keys** (case collisions at `:28388`/`:28436`, `:30872`/`:30884`); CAT-3 |
| `generated/catalog-manifest.json` | 826 | provenance + hashes; the mechanism that makes CAT-2/3 safe |

### 2.7 `config/operator/` (1 file)

| File | Bytes | Duplication status |
|---|---:|---|
| `operator/models.example.toml` | 1,444 | defaults = `llm.yaml` verbatim (R06); pointers overlap `models.toml` aliases (R05) |

### 2.8 `config/schema/` + `config/schemas/` (4 files)

| File | Bytes | Duplication status |
|---|---:|---|
| `schema/models.schema.json` | 3,654 | 2020‑12 duplicate of fields in root `llm.schema.json` — R12 / SC-2 |
| `schema/providers.schema.json` | 2,813 | same — R12 / SC-2 |
| `schema/operator.schema.json` | 3,028 | same 5 budget keys — R12 |
| `schemas/user-theme.schema.json` | 1,800 | clean (UI theme) |
| — | — | `config/schema/endpoints.schema.json` **referenced but missing** — SC-4 |

### 2.9 `config/qa/` (13 files + delete-gate dir)

| File | Bytes | Duplication status |
|---|---:|---|
| `qa/baseline-get.json` | 121,972 | QA baseline (overlapping scope) |
| `qa/config-schema.json` | 6,465 | generated third copy of provider fields — SC-3 |
| `qa/delete-gate-check-all.json` | 241 | clean |
| `qa/endpoint-manifest.json` | 273,185 | endpoint drift surface |
| `qa/final-gate-report.json` | 5,231 | overlapping verification record |
| `qa/final-verification.json` | 9,166 | overlapping verification record |
| `qa/mirror-manifest.json` | 2,400,149 | **byte-identical** to `mirror-triage.json` — S4 |
| `qa/mirror-triage.json` | 2,400,149 | **byte-identical** to `mirror-manifest.json` — S4 |
| `qa/plugin-format-ledger.json` | 50,696 | governance ledger (keep) |
| `qa/plugin-reachability.json` | 200,479 | governance ledger (keep) |
| `qa/registration-waivers.json` | 12,074 | governance ledger (keep) |
| `qa/status.json` | 4,599 | generated status (keep) |
| `qa/delete-gate/phoenix.session.format.json` | 3,781 | delete-gate packet |
| `qa/delete-gate/README.md` | 3,404 | delete-gate protocol |

### 2.10 `config/migrations/` (29 files — clean of LLM duplication)

`0001_base.surql`, `0002_cognition.surql`, `0003_substrate.surql`, `0004_core.surql`,
`0005_mod.surql`, `0006_company_os.surql`, `0007_skill.surql`, `0008_evolution.surql`,
`0009_capability.surql`, `0010_workflow.surql`, `0011_assistant.surql`, `0012_learning.surql`,
`0013_group_graph.surql`, `0014_graph.surql`, `0015_project_domain.surql`, `0016_artifact.surql`,
`0017_event.surql`, `0018_proactive.surql`, `0019_execution.surql`,
`0020_surrealdb4_agentic.surql`, `0021_unification.surql`, `0022_delegation.surql`,
`0023_facade_operations.surql`, `0024_durability.surql`, `0026_project_unification.surql`,
`0027_audit_unification.surql`, `0028_proactive_cursor_unification.surql`,
`0029_canonical_dto_fields.surql`, `0099_server_permissions.surql`.
(No `0025`. Duplicate *project/audit* families are covered in the master plan, not this LLM inventory.)

### 2.11 Catalog duplication findings (CAT-1 … CAT-11)

- **CAT-1** `canonical_models.json` ↔ `models.toml`: 8,874/8,874 ids identical; 5,835 cache-rate
  objects and 665 tier blocks identical; migration regenerates `models.toml` byte-for-byte
  (SHA `a6c98198…`). Samples: `canonical_models.json:3` ↔ `models.toml:2237` (`302ai/MiniMax-M1`,
  0.132/1.254, ctx 1,000,000); `:172` ↔ `models.toml:25` (`302ai/claude-fable-5`, 10/50).
- **CAT-2** `models.toml` ↔ `generated/model-catalog.json`: 8,874/8,874 full records deep-equal;
  9 aliases deep-equal; byte-exact regeneration SHA `0feb0f38…`.
- **CAT-3** `models.toml` ↔ `generated/model-pricing.json`: 8,874/8,874 price objects identical;
  byte-exact SHA `d0545a83…`; **generator defect**: 2 case-collision key pairs (lines above).
- **CAT-4** All 4 large files pairwise overlap 8,874/8,874 with 0 unique to either side (~17.6 MB total).
- **CAT-5** `canonical_models.json.zst` = compressed copy; `build.rs:7–27` uses mtime heuristic only.
- **CAT-6** `provider_metadata.json` ↔ `providers.toml` ↔ `model-catalog.json` providers:
  205/205 id, display_name and base_url agreement; `model_count` stale in 46/205
  (`302ai` 125 vs 123, `aimlapi` 177 vs 170, `kilo` 397 vs 386, `abacus` 108 vs 107);
  27 prefixes have no provider record.
- **CAT-7** `canonical_mapping_report.json`: timestamp `2026-03-10T00:39:48Z`; 386 unmapped,
  347 mapped, 218 canonical ids used, only **124/218** still exist; `google` 45 vs 16 actual;
  5 empty maps (`aws_bedrock`, `azure_openai`, `databricks`, `gcp_vertex_ai`, `venice`).
- **CAT-8** `model_pricing.json`: zero exact-id keys; substring match counts against 8,874 ids —
  `gpt-5` 799, `gemini` 589, `claude-opus` 368, `claude-sonnet` 229, `claude-haiku` 103,
  `o3` 68, `gpt-4o` 68, `o1` 35, `o4` 34, `gpt-3.5` 23; `o1/o3/o4` identical rules.
- **CAT-9** `models.yaml`: 18 providers/38 models, 0/38 canonical ids; provider-level overlap only.
- **CAT-10** `profiles.toml` (0/6 canonical refs, `claude-sonnet-4-5` unmatched), `quota-claims.json`
  (9/12 prefixes), `voice_models.json` (1 collision) — naming convention drift, not record duplication.
- **CAT-11** 50 provider JSONs: 431 entries/347 names; 50 names in ≥2 files, 35 exact entries
  duplicated, 4 in ≥5 files (`deepseek-v4-pro` ×7, `glm-5.1` ×6, `openai/gpt-oss-120b` ×5,
  `glm-5.3` ×5); highest pairwise overlap opencode_go↔opencode_zen = 11; 24/50 ids overlap
  `providers.toml`, 14/24 URLs drifted; byte-identical headers in orcarouter/pleumrouter/vercel;
  6 byte-identical `setup` blocks; 22 duplicated env names.

---

## 3. REPO-WIDE — every other place with LLM/model-provider duplication

### 3.1 Scripts (`scripts/`)

| ID | Files / lines | Finding | Severity |
|---|---|---|---|
| A1 | `scripts/check-model-config.mjs:16–26,209–212,411–420,423–459` ↔ `crates/contracts/phoenix-model-config/src/validate.rs:376–629` | Two complete I1–I10 gate implementations with identical error codes (`E_ENV_KEY_SHAPE`, `E_ALIAS_COLLISION`, `E_DEFAULT_UNRESOLVED`, `E_CAP_OVER_CAP`) | HIGH |
| A2 | `check-model-config.mjs:39` ↔ `validate.rs:43–44` ↔ `config/schema/providers.schema.json` | Three env-name validators; Rust rejects `302AI_API_KEY` which JS accepts | HIGH |
| A3 | `check-model-config.mjs:280–282` ↔ `validate.rs:69–102` | Secret-leak heuristic duplicated (two prefix lists) | HIGH |
| A4 | `check-model-config.mjs:463` ↔ `validate.rs:116–129` | Pricing-rule detector duplicated | MEDIUM |
| A5 | `check-model-config.mjs:28–43`, `production-inventory.mjs:11,99–106`, `generate-model-config.mjs:241` | Three directory-walk/exclusion implementations with different excluded dirs | MEDIUM |
| A6 | `generate-model-config.mjs:430`, `production-inventory.mjs:131,271`, `phoenix-config/model_config/loader.rs:52` | SHA‑256 fingerprinting ×3 | LOW |
| A7 | `scripted-provider.mjs:59–85`, `isolated-runtime.mjs:34–91` | Two OpenAI wire-format mock fixtures | LOW |
| — | `generate-model-config.mjs:26–40`, `migrate-canonical-model-config.mjs:32`, `tests/qa-gates/model-config.test.mjs:9–14` | **Clean reuse**: one shared `PATHS`/count module | — |

Other root/deploy scripts holding env literals: `setup.ps1:463–467` (`OPENROUTER_API_KEY`).

### 3.2 Rust crates

| ID | Files / lines | Finding | Severity |
|---|---|---|---|
| B1 | `crates/kernel/phoenix-config/src/lib.rs:3250–3337`; `crates/hosts/phoenix-cli/src/ops/onboard.rs:8–74`; `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs:4–40`; `llm.schema.json:124–140` | 3 provider preset tables + 1 schema enum with identical URLs (OpenRouter `:3261`/onboard `:36`, OpenAI `:3266`/`:22`, Anthropic `:3271`/`:29`, Groq `:3291`/`:64`, DeepSeek `:3296`/`:50`, Mistral `:3301`/`:71`) | HIGH |
| B2 | `crates/kernel/phoenix-config/src/model_config/{loader,locator,watch}.rs` vs `crates/kernel/phoenix-config/src/lib.rs` | Two model-config loaders for the same authority files; legacy `PROVIDER_KEYS` + env validation duplicated | HIGH |
| B3 | `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs` (4,528 lines; declared at `ai-types/src/lib.rs:8`) read at `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:238–240` | 184 KB compiled model registry duplicates JSON catalogs despite `:20` claiming disk-only; 110 repeated inference URLs | HIGH |
| B4 | `crates/contracts/phoenix-model-config/src/schema.rs:60–239`; `phoenix-config/src/lib.rs:3339–3354,3480–3534`; `phoenix-cli/src/commands/config/models.rs:245,281,677–759` | Same field sets declared in 3 places | HIGH |
| B5 | `ai-types/src/models.rs:16–44`; `provider-contracts/src/cost.rs:80–115,129–192`; `provider-contracts/src/canonical/model.rs:78–107`; `phoenix-core/src/cost.rs:63–102`; `config/catalogs/model_pricing.json` | 5 cost engines; Anthropic cache math signatures already drifted | MEDIUM |
| B6 | `onboard.rs:533,543,551,572`; `env_api_keys.rs:6–35` | Provider→env constants disagree (`env_api_keys.rs:7` 2 Anthropic names vs `lib.rs:3272` 1); `gpt-4o-mini` at `onboard.rs:23,545,573,635` | MEDIUM |
| B7 | `frontend/src/lib/model-providers.ts:33` only | **Clean**: no provider URL/env duplication in frontend | — |

### 3.3 Constants — complete file lists per literal

**K1 — `OPENAI_API_KEY` (≥10 files):**
`.env.example:14`, `llm.example.yaml:72`, `phoenix.toml.example:493`,
`crates/hosts/phoenix-cli/src/ops/onboard.rs:20`, `crates/kernel/phoenix-config/src/lib.rs:3267`,
`crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs:10`,
`crates/platform/security/phoenix-security/src/secrets/plan.rs:500`,
`crates/platform/security/phoenix-security/src/secrets/apply.rs:445`,
`scripts/isolated-runtime.test.mjs:57`,
`docs/PROFESSIONAL_MODEL_CONFIG_ARCHITECTURE.md:33`, `docs/MODEL_CONFIG_CONSOLIDATION_PLAN.md:891`.

**K2 — `ANTHROPIC_API_KEY`:** `.env.example:15`, `llm.example.yaml:77`, `phoenix.toml.example:508`,
`onboard.rs:27`, `lib.rs:3272`, `env_api_keys.rs:7`, `lib.rs:8285` (test),
`MODEL_CONFIG_CONSOLIDATION_PLAN.md:891`.

**K3 — `OPENROUTER_API_KEY`:** `.env.example:10`, `llm.example.yaml:63`, `onboard.rs:34`,
`lib.rs:3262`, `env_api_keys.rs:19`, `setup.ps1:463–467`, `docs/REPO_HYGIENE.md:9`,
`docs/LLM_MODEL_CONFIG_DUPLICATION_REPORT.md:46`, `tests/qa-gates/model-config.test.mjs:154`,
`.env:3`, `llm.yaml:52`, `phoenix.toml:40`, `config/secrets.example.env:9`, `profiles.toml:100`.

**K4 — default-model ids:** `onboard.rs:23` (`gpt-4o-mini`), `:30` (`claude-sonnet-4-5`),
`:44` (`gemini-2.0-flash`), `:51` (`deepseek-chat`); `llm.example.yaml:102,120,127,138,139,176,212`;
`config/operator/models.example.toml:36`; `deploy/phoenix.production.toml:12` (`default-chat`);
`phoenix.toml:3`; `.phoenix-agent-run.toml:1`; `docs/PROFESSIONAL_MODEL_CONFIG_ARCHITECTURE.md:101,127,197`;
`docs/LLM_MODEL_CONFIG_DUPLICATION_REPORT.md:35` (`lib.rs:8013,8037,8059,8148,8177`,
`onboard.rs:394+`, `evolution/config.rs:174–184` where `default-chat` is a rejected sentinel).

**K5 — env-name catalog disagreements:** `env_api_keys.rs:21` `"zai" => "ZAI_API_KEY"` vs
`MODEL_CONFIG_CONSOLIDATION_PLAN.md:77` / `provider_metadata.json:2204` `ZHIPU_API_KEY`;
`friendli.json:6` vs metadata `:660`; `scaleway.json:6` vs metadata `:1697`.

### 3.4 Schemas

| ID | Files / lines | Finding | Severity |
|---|---|---|---|
| SC-1 | `llm.schema.json:5,99–171` | draft‑07 schema restates provider vocabulary + 17 preset enum = second provider catalog | HIGH |
| SC-2 | `llm.schema.json:245,269–277,278–295,141–155` ↔ `config/schema/{models,providers,operator}.schema.json` | Contradictions: `unknown` capability, `*_per_million` vs `cache_*`, array/inline `api_key` allowed only in root | HIGH |
| SC-3 | `crates/kernel/phoenix-config/src/config_schema.rs:153–163,178–179,242` → `config/qa/config-schema.json:9–38` → `scripts/config-schema-check.mjs:160` + hand-written `providers.schema.json` | Provider shape defined in 4 artifacts; validates only 6/21 fields | HIGH |
| SC-4 | `config/schema/models.schema.json` ↔ `crates/contracts/phoenix-model-config/src/schema.rs:71,102,124` | `vision` field and duplicate `tiers` location drift | HIGH |
| SC-5 | `config/schema/endpoints.schema.json` | Referenced by validators but does not exist | MEDIUM |

### 3.5 Docs — every file restating the same authority/invariant narrative

| File | Evidence |
|---|---|
| `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` | family #3 (2 LLM provider stacks), #6 (config resolvers), §3.3, §8 appendices |
| `docs/PROFESSIONAL_MODEL_CONFIG_ARCHITECTURE.md` | `:12,15,62,101,127,197,285,301,365` |
| `docs/MODEL_CONFIG_CONSOLIDATION_PLAN.md` | `:41–52,79–84,123,252,745,891,949` |
| `docs/LLM_MODEL_CONFIG_DUPLICATION_REPORT.md` | `:20–21,27–29,35,39,43–44,60–71` |
| `docs/MODEL_CONFIG_DUPLICATION_DELETION_PLAN.md` | §1 verified inventory, §2 stages, §3 never-delete |
| `docs/CONTINUED_SPLIT_PLAN.md` | same model-config split narrative |
| `docs/PLUGIN_MIGRATIONS.md` | `:51` same authority statement |
| `docs/CONFIGURATION.md` | `:20–31` conflicting authority (`catalogs/models.yaml` + `profiles.toml`) |
| `docs/REPO_HYGIENE.md` | `:9` OpenRouter key rotation instruction |
| `docs/FULL_SYSTEM_VERIFICATION_AND_HARDENING_PLAN.md` | `:227` same rotation instruction |
| `docs/SESSION_LEDGER_2026-11-17.md` | `:58` zstd byte-identity record |
| `docs/BUILD_TIME_ANALYSIS.md` | `:166` level-19 zstd record |

All repeat the same canonical-file names, I1–I10 ids, "env-only secrets" rule and the
`gpt-4o-mini` 16.7× pricing example. Several are **stale**: the duplication report/deletion plan
say `config/models.toml` has 9 models, but it now has 8,874; three docs name three different authorities.

### 3.6 Tests / fixtures

| ID | File / lines | Finding | Severity |
|---|---|---|---|
| T1 | `tests/integration/phoenix-models/fixtures/catalog.v1.json` (608,722 B), included at `tests/integration/phoenix-models/parity.rs:6`; `refresh_compat.rs:32,151` | Third full provider/model/baseUrl/cost registry | HIGH |
| T2 | `scripts/isolated-runtime.mjs:34–91` | Inline TOML fixture duplicating provider/model shape with inline `api_key` ref | MEDIUM |
| T3 | `deploy/phoenix.production.toml:55`, `scripts/production-build.test.mjs:65`, `tests/integration/phoenix-config/production_profile.rs:6–7` | `env:PHOENIX_API_KEY` asserted in 3 places | MEDIUM |
| T4 | `tests/qa-gates/model-config.test.mjs:104–154` | Negative-control literals duplicate live config strings (intentional, brittle) — but harness correctly imports shared `PATHS` | LOW |
| T5 | `tests/crates/phoenix-api/evolution.rs:120,138`; `surreal_queue.rs:20`; `browser.rs:105`; `tests/crates/phoenix-orchestrator/surreal_agent_executor.rs:85`; `tests/crates/phoenix-supervisor/lifecycle.rs:95,196` | Ad-hoc `default_model`/`base_url` test values; no shared builder | LOW |

---

## 4. Master finding index (all IDs used across this inventory)

| ID | Finding | Severity |
|---|---|---|
| R01–R14 | Root-folder duplication (templates, inline registries, YAML pair, aliases, defaults, env names, ports, schemas, governance) | HIGH–MEDIUM |
| CAT-1–CAT-11 | Catalog/pricing duplication (8,874 models ×4, 205 providers ×2, 50 JSONs, stale report/pricing rules) | CRITICAL–LOW |
| A1–A7 | Script duplication (dual gate, validator drift, heuristics, directory walks, SHA, fixtures) | HIGH–LOW |
| B1–B7 | Rust crate duplication (presets, loaders, compiled registry, structs, cost engines, constants) | HIGH–LOW |
| K1–K5 | Cross-file literal duplication (API keys, default-model ids, env-name disagreements) | CRITICAL–MEDIUM |
| SC-1–SC-5 | Schema duplication and drift | HIGH–MEDIUM |
| E1 | 12 docs restating the same authority/invariants | HIGH |
| T1–T5 | Test/fixture duplication | HIGH–LOW |

---

## 5. Top 15 conflicts — duplication already causing wrong behavior

1. `default_model` — 6+ values; `nemotron` = lightning-free (out 4,096) at `phoenix.toml:84–92` vs ultra (out **128**) at `.phoenix-agent-run.toml:30–34`.
2. `vision` alias — `config/models.toml:200207` `google/gemini-2.5-pro` vs `llm.yaml:101–106` `openai/gpt-4o-mini`.
3. `chat-fast` alias — `config/models.toml:200201` `anthropic/claude-haiku-4.5` vs `llm.example.yaml:118–123` `openai/gpt-4o-mini`.
4. OpenRouter — claimed canonical in `.env.example:9` / `secrets.example.env:7–9`, absent from `providers.toml`; 27 prefixes missing overall.
5. Gate drift — Rust `validate.rs:44` rejects `302AI_API_KEY`, accepted by JS `check-model-config.mjs:39` and schema.
6. `model-pricing.json` — case-collision duplicate keys break strict JSON parsing.
7. `canonical_mapping_report.json` — 94 dangling canonical ids; `google` 45 vs 16 mappings.
8. `provider_metadata.json:model_count` — stale in 46/205 providers.
9. `model_pricing.json` substring rules — `gpt-4o-mini` billed 16.7× canonical; `gpt-5` rule hits 799 ids.
10. Env-name conflicts — `FRIENDLI_API_KEY`/`FRIENDLI_TOKEN`, `SCW_SECRET_KEY`/`SCALEWAY_API_KEY`, OVH keyless vs keyed.
11. OVH — same URL under two ids (`phoenix.toml:29` `ovh`, `providers.toml:1500` `ovhcloud`).
12. Alias collision — `zai.json:42` `zhipu` vs real `zhipu` provider / shared `ZHIPU_API_KEY`.
13. Schema contradiction — root `llm.schema.json` permits configs authority schemas reject.
14. `eval_model` dangling — `phoenix.toml.example:1034` references model not defined there.
15. Two loaders + two gates parse/validate the same files independently.

---

## 6. Canonical map and safe consolidation order

| Fact | Single authority | Generated / cache | Retire after DELETE GATE |
|---|---|---|---|
| Model identity / cost / caps / aliases | `config/models.toml` | `config/generated/model-catalog.json`, `config/generated/model-pricing.json`, `catalog-manifest.json` | `canonical_models.json(.zst)`, `models_generated.rs`, `catalogs/model_pricing.json` |
| Provider id / URL / env / wire | `config/providers.toml` | generated caches, `provider_metadata.json` as cache | 50 `catalogs/providers/*.json` → thin FK overlays; `profiles.toml`; inline `[[providers]]` in 4 TOMLs |
| Operator selection / defaults | `config/operator/models.example.toml` template → `<home>/operator.toml` | — | `llm*.yaml` model facts; duplicated budget blocks |
| Secret names | one merged `.env.example` + `config/secrets.example.env` | — | env names in 10+ Rust/script/doc sites |
| Validation | one shared invariant implementation (JS ↔ Rust unified) | generated schemas | duplicate gate and duplicate schemas |
| Ports | `config/endpoints.json` | `.endpoints.env` | port literals in scripts / TOML / tauri config |
| Toolchains | `config/versions.json` (already clean) | — | nothing |

**Order (never delete first, per `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` §0):**
1. Add a cross-surface CI gate covering the 5 gitignored live config files.
2. Fix the 15 conflicts in §5 (aliases, caps, gate drift, duplicate JSON keys, missing providers).
3. Unify the two gates/validators and the env-name regex.
4. Extend `config/providers.toml` to the 27 missing prefixes.
5. Demote legacy canonical JSON files to generated caches; regenerate `model_count`.
6. Convert the 50 provider JSONs to thin overlays keyed by canonical id.
7. Only then run staged S1–S5 deletions with capability matrices and equivalence tests.

**Verification commands:**
```
node scripts/check-model-config.mjs
node scripts/generate-model-config.mjs --check
git grep -nE 'include_(str|bytes|dir)!.*(model|provider|catalog|pricing)' -- crates/
git grep -n 'BUILTIN_MODEL_CATALOG|BUILTIN_PROFILES|RAW_MODELS|curated_table'
phoenix config models doctor
cargo check -p phoenix-cli -j 1 --keep-going
pnpm -C frontend exec tsc --noEmit
powershell -File tests/qa-gates/gate_self_test.ps1
```
