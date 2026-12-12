# Free model providers in the shipped catalog — design

**Date:** 2026-12-12 · **Status:** approved by operator (scope + disputed-entry handling)

## Intent

Add every verified free LLM lane found in the 2026-12-12 live research to
Phoenix's existing model configuration, in the correct production-grade place:
`config/providers.toml` (provider identity) + `config/models.toml` (model
facts), with generated caches regenerated — never hand-edited — and the
operator template / env templates updated to match.

## Findings that shape the design

- The catalog already ships 232 providers / 8,875 models. Most Tier-2 free
  models exist (OpenRouter `:free` Nemotron/Gemma, Groq, Gemini, NVIDIA free
  endpoints, Cloudflare, Kilo, Z.AI Flash, OpenCode free).
- Truly keyless providers Pollinations, BlockRun and AI Horde do not exist yet.
- OVHcloud and Kilo exist only as key-required providers; their anonymous
  lanes (same gateways, no key) cannot be selected without inventing a variant.
- Cohere and AIHubMix are disabled placeholders with empty `base_url`, so their
  existing models (Cohere 17, AIHubMix free aliases) are uncallable.
- Existing semantics: `tags` containing `"free"` + `cost_per_million` 0/0 means
  a zero-priced endpoint. Models on a free *allowance* at list price (Groq,
  Gemini) keep list prices and no `free` tag. This change follows that
  semantics and does not reprice existing entries.

## Approved approach

1. **New providers** (alphabetical insertion, one `base_url` each, env NAME
   only): `ai-horde`, `blockrun`, `kilo-anonymous`, `ovhcloud-anonymous`,
   `pollinations`, `pollinations-classic` (enabled); `llm7`, `vlm-run`
   (enabled=false — keyless lane disputed/broken in Dec 2026 probes).
2. **Provider fixes:** `cohere` → `https://api.cohere.ai/compatibility/v1`,
   `COHERE_API_KEY`, enabled; `aihubmix` → `https://aihubmix.com/v1`,
   `AIHUBMIX_API_KEY`, enabled.
3. **New models:** 60 under new providers + 27 missing free models under
   existing providers (OpenRouter, OpenCode, Kilo, Google, NVIDIA), each
   `canonical_id = <provider>/<upstream>`, context/output from the Dec 2026
   provider catalogs, capabilities `unknown` where unverified.
   OpenCode `jev-1.13-free` is a System-One decision model, not chat:
   added disabled. OpenCode app-only free chat models are added enabled like
   their existing siblings, with the limitation documented in the operator
   template (Phoenix API calls to the free tier are refused by OpenCode).
4. **Operator template:** add a `free` profile (OVH anonymous default slot)
   plus tier documentation. **Env templates:** add the four new key names as
   commented optional lines in both `.env.example` and
   `config/secrets.example.env` (I5 parity).
5. **Counts:** update `config/spec/model-config-invariants.json`
   (232→240 providers, 8875→8962 models), regenerate
   `config/generated/*` with the generator, verify with `--check`, the
   I1–I10 checker, and `phoenix-model-config` Rust tests.

## Non-goals

- No Rust code changes; no repricing of existing entries; no SambaNova free
  additions (402 in live tests — disputed); no image/audio-only models on
  chat providers; no secrets or literal keys in tracked config (AI Horde's
  public anonymous key is sent by omitting Authorization, per its docs).

## Addendum (round 2, same day)

Operator then asked for the Alpha-only providers and any other missing free
providers from live research. Live probes: `vireonix.ai/v1/models` and
`ai-api.cehpoint.co.in/v1/models` answer keyless (Alpha's alternate hosts
`api.vireonix.ru` / `ai.cehpoint.co.in/api/v1` are dead/404) — added enabled
at the live hosts. Internet research (free-llm.com directory, provider docs,
live `/models` probes) added 18 more providers: nous-portal, merkium,
tokenharbor, infron, runcrate, gonka-broker, aion-labs, opentyphoon,
sea-lion, aethercomputee, inpherio, inferbase, zro, plugsky, synap
(enabled) and kado, uncensoredlabs, hyperbolic (catalogued disabled:
safety-identifier requirement / one-time trial credits only). Dated-id
variants added for cohere (6), mistralai (2) and openrouter
`unbiased/pareto` (1). Checked and deliberately not added: Atlas Cloud
($25 minimum prepaid top-up, no free tier in official docs), Nscale
(paid-only now), KIE AI / EURI / APIBridge / nabh / PLaMo / Ant Ling /
FreeInference / Experiential Labs / Arli — no verified base URL + model
ids in sources fetched this session. Totals: 260 providers, 9,049 models.

## Risks

- Free rosters rotate weekly; entries are a 2026-12-12 snapshot. Mitigation:
  section comments date the additions; live `/models` endpoints remain the
  runtime truth for dynamic providers (AI Horde, Kilo, OVH).
