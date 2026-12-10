# Phase 1 Audit — Provider, OAuth, API, Voice, Frontend and Packaging Surfaces

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Scope: `crates/plugins/agents/phoenix-ai-providers/**`, `crates/plugins/agents/phoenix-ai-oauth/**`,
`crates/hosts/phoenix-api/src/routes/**`, `crates/hosts/phoenix-host-composition/**`,
`crates/plugins/tools/phoenix-voice/**`, `frontend/src/**`, `scripts/package-production.mjs`,
`install.ps1`, `install.sh`, `setup.ps1`, `setup.sh`.

Method: Trail of Bits differential-review (risk-first: auth, secrets, external calls, value
transfer), audit-context-building (unenforced assumptions), supply-chain-risk-auditor. Read-only
source review; no cargo, no build, no commit, no source modification. **No secret values are
reproduced in this report; only names, paths and locations.**

Baseline for differential review: `bd874fa2..HEAD` (HEAD `cf9dcb5b`).

---

## 1. External-call map

### 1.1 Central HTTP transport (context, outside strict scope)

All provider SSE/JSON calls funnel through `phoenix_ai_utils::utils_inner::http`:

- `crates/plugins/agents/phoenix-ai-utils/src/utils_inner/http.rs:161-170` — `RequestOptions`
  (`method`, `url`, `headers`, `body`, cancellation, timeout, transport).
- `:187` `send()`; `:196-214` client selection, header application and default `content-type`.
- The client is built once/shared; provider URLs originate from `Model.base_url` (runtime model
  authority), so **base_url is data, not a compile-time constant**.

### 1.2 Provider HTTP call sites (in scope)

| Provider | Call site | Auth header construction | Credential source |
|---|---|---|---|
| OpenAI completions | `providers/openai_completions/stream.rs:598` | `providers/openai_completions/params.rs:304-333` (`Authorization: Bearer …`) | `openai_completions/mod.rs:314-316` → options, then `get_env_api_key` |
| OpenAI responses | `providers/openai_responses.rs:304` | `:155-180` (`Authorization`, session headers) | `:282-286` → options then env |
| Azure OpenAI responses | `providers/azure_openai_responses.rs:338` | `:311-336` (`api-key`) | `:311-315` → options then env |
| Anthropic Messages | `providers/anthropic/stream.rs:225` | `providers/anthropic/mod.rs:303-408` (OAuth bearer vs `x-api-key`, beta headers) | `mod.rs:415-417`, `stream.rs:187-190` |
| Google Generative AI | `providers/google.rs:268` | `:205-266` (`x-goog-api-key`) | `:205-209` |
| Google Vertex | `providers/google_vertex.rs:322` | `:306-319` (`x-goog-api-key` or `Authorization: Bearer` via ADC) | `:52-60`, `:314-319` |
| Mistral | `providers/mistral/stream.rs:266` | `mistral/mod.rs:97-116`, `stream.rs:263-266` (`authorization`, `x-affinity`) | `mod.rs:149-152`, `stream.rs:223-228` |
| Bedrock | `providers/bedrock/mod.rs:546,562`; H2 `:579`; `bedrock/h2.rs:143` | `bedrock/auth.rs:179-237` SigV4, `:220` `x-amz-security-token`; `bedrock/mod.rs:494` bearer path | `bedrock/mod.rs:403` (env presence check) |
| OpenAI Codex (SSE) | `providers/openai_codex_responses/mod.rs:298` | `request.rs:71-85` (`Authorization`, `chatgpt-account-id`, `originator`) | `mod.rs:165-170`, `:184` account-id from token |
| OpenAI Codex (WebSocket) | `mod.rs:368-375` → `websocket.rs` | `request.rs:104-114` | same token |
| Voice (OpenAI-compatible STT) | `phoenix-voice/src/lib.rs:431-443` | `:438-441` `bearer_auth(key)` from `SttConfig.api_key` | config/API supplied |
| Voice (Voicebox STT) | `lib.rs:495-505`, polling `:527-537` | none (loopback service) | `voicebox_base_url()` `:140-190` |
| Voice (OpenAI-compatible TTS) | `lib.rs:617-629` | `:624-627` `bearer_auth` | config/API supplied |
| Voice (local whisper) | `lib.rs:672-682` (subprocess, not HTTP) | n/a | `-m` argument from catalog |
| Model discovery | no HTTP in `phoenix-ai-providers/src/registry.rs`; `:47-52` is in-memory dispatch by `model.api` | n/a | n/a |

Provider routing is selected by `get_api_provider(api)` (`registry.rs:47-52`) from the builtin set
(`:74-86`); `Model.api`, `Model.provider` and `Model.base_url` come from runtime model/provider
authorities (`config/models.toml`, `config/providers.toml`, generated catalogs).

### 1.3 OAuth external calls and headers

- `oauth/provider_http.rs:56-95` — generic GET/POST, timeout, header application.
  `:69-75` installs a **custom redirect policy**.
- `oauth/anthropic.rs:233-295` — JSON token exchange; `:274-295` sets `Content-Type`/`Accept`,
  `follow_redirects: false` (`:289-291`); errors redact response bodies (`:246-256`).
- `oauth/github_copilot.rs:138-139,193` — `Authorization: Bearer …`; all token calls set
  `follow_redirects: false` (`:152,205,244,345`).
- `oauth/xai.rs:198`, `oauth/mod.rs:86-89` — token POST with form content type.
- Callback server: `oauth/callback.rs:6,49-57` binds `PI_OAUTH_CALLBACK_HOST` (default
  `127.0.0.1`) on port 1455; state validation `:143-150`; `oauth/http_util.rs` request-head reader.
- Voice ticket endpoints: `phoenix-api/src/routes/integrations/voice_session.rs:27-106` (origin
  validation, permission check `:33-37`), `phoenix-voice/src/routes.rs:60-116` (single-use ticket,
  origin binding, SHA-256 storage).

### 1.4 Env-var resolution (credential path)

`phoenix-ai-providers/src/lib.rs:3-5` re-exports `phoenix_ai_types::env_api_keys`:

- `env_api_keys.rs:16-42` — canonical (runtime) env names win; legacy names appended once with a
  stderr warning (`:44-63`).
- `:106-135` — `find_providers_toml()`: `PHOENIX_PROVIDERS_CONFIG_FILE` is authoritative even when
  missing; otherwise cwd/exe/`CARGO_MANIFEST_DIR` ancestors are searched for `config/providers.toml`.
- `:140-213` — dependency-free line reader for `[[providers]] api_key_env`, `extra_env`, `aliases`
  and `[shared_env]`.
- `:243-280` — legacy literal provider→env-name table (names only, no values).
- `:282-294` `find_env_keys()`; `:296-333` `get_env_api_key()` — returns the first non-empty
  value, or the sentinel `<authenticated>` for Vertex ADC / Bedrock env credentials.
- Voice-specific: `VOICE_MODELS_FILE` (`phoenix-voice/src/lib.rs:22,34-38`), `PHOENIX_HOME`
  (`:51-56`), `PHOENIX_VOICEBOX_URL` (`:143-148`), `PHOENIX_ENDPOINTS_FILE` (`:153-157`).

### 1.5 Runtime config consultation

- `config/providers.toml` → credential env names (`env_api_keys.rs:106-135`).
- `config/endpoints.json` → Voicebox base URL (`phoenix-voice/src/lib.rs:150-188`); malformed or
  missing config yields empty base URL and `NotConfigured` (`:187-188`).
- `config/catalogs/voice_models.json` → STT/TTS defaults (`lib.rs:19-128,314-365`).
- Model catalog / `models.toml` → `model.api`, `provider`, `base_url`, pricing (used throughout
  `providers/**`); reload surface at `phoenix-host-composition/src/model_config_plugin.rs:173-215`.
- `scripts/package-production.mjs:156-165` copies all of the above runtime authorities into the
  release package.

---

## 2. Differential review `bd874fa2..HEAD` (risk-first)

In-scope changed files: `phoenix-voice/src/lib.rs` (+Cargo.toml),
`package-production.mjs`, `install.{sh,ps1}`, `setup.{sh,ps1}`,
`phoenix-ai-providers/.../openai_completions/convert.rs`,
`phoenix-host-composition/src/model_config_plugin.rs`.

| Rank | Change | Security relevance | Assessment |
|---|---|---|---|
| 1 (HIGH) | Voice catalog embedded → runtime loader (`lib.rs:9-128,314-365`) | Removes a compile-time guarantee; introduces env override, multiple search roots, caching of failure, and empty-model behavior | Fail-closed at construction only; not enforced at engine boundary (F-01). Installer contract incomplete (F-02). |
| 2 (HIGH) | `package-production.mjs:14-17,80-91,153-165` | Changes which profile file ships and adds runtime authorities to the package | Copied authorities are not included in any fingerprint (F-03). |
| 3 (MEDIUM) | Env template consolidation (`.env.example`, `config/secrets.example.env`) | Canonical secret-name inventory; must stay blank and in sync | Blank-value gate exists; generation/parity does not (F-04). |
| 4 (MEDIUM) | Cost math deduplicated into canonical engine (`convert.rs:459-492`) | Value/billing computation (reported-cost scaling) changed implementation | Semantics appear preserved by inspection; **not compiled or tested** here (coverage limit). |
| 5 (LOW) | Installer/setup remove `llm.example.yaml` bootstrap | Consistent with deprecation of inline model config; no new secret surface | No additional risk observed. |
| 6 (LOW) | `model_config_plugin.rs` trailing stray lines removed | Test-only syntax hygiene | No behavior change. |

No in-scope OAuth or API-route files changed in this range; those are reviewed as baseline in §1.

---

## 3. Findings

### F-01 — Voice catalog "fail closed" is not enforced at the engine boundary

**Files:** `crates/plugins/tools/phoenix-voice/src/lib.rs:314-365`, `:424-426`, `:609-613`,
`:672-676`, `:120-128`.

`SttConfig::new` and `TtsConfig::new` log a catalog-load error and substitute empty strings
(`:316-324`, `:346-356`). Downstream engines then **omit or send those empty values** rather than
failing: OpenAI STT omits the `model` form field when empty (`:424-426`); OpenAI TTS sends
`"model": ""` and `"voice": ""` (`:609-613`); local whisper omits `-m` (`:674-676`). The
`OnceLock<Result<…>>` caches the failure for the process lifetime (`:120-128`), so every later
request repeats the degraded behavior.

**Attack scenario:** a source install or a service started outside the packaged launcher cannot
locate `config/catalogs/voice_models.json`. Voice appears "configured" (base URLs are still the
engine defaults, e.g. `https://api.openai.com/v1`), and audio/text is sent to the default upstream
with no model/voice selection. A compatible endpoint may apply its own default model, changing
which processor handles user audio and bypassing the operator's intended local/voicebox engine.
No secret value is added to the request; the defect is a fail-open processing path, not a key leak.

**Severity:** Medium.

**Minimal fix:** make the catalog error a hard failure — return `Result<Self, VoiceCatalogError>`
from the config constructors, or check `model`/`voice` for emptiness at the top of each
`transcribe`/`synthesize` and return `VoiceError::NotConfigured` before any network or subprocess
call. Surface the cached error to callers rather than only logging it.

### F-02 — Installer contract for the voice catalog is absent

**Files:** `install.sh:42-65`, `install.ps1:83-106`, `setup.sh:41-47`, `setup.ps1:434-443`,
`scripts/package-production.mjs:164-165`, `phoenix-voice/src/lib.rs:40-66`.

The runtime loader documents an installer obligation ("ship `config/catalogs/voice_models.json`
next to the binary or under `<install>/share/phoenix/`", `lib.rs:43-45`). Production packaging does
so (`package-production.mjs:164-165`), and its launcher sets `PHOENIX_HOME`/cwd to the package root
(`:102-127`). The one-line binary installers do **not**: `install.sh` extracts to `$INSTALL_DIR`
and downloads only `phoenix.toml` and `.env` into `$CONFIG_DIR` (`:55-65`); `install.ps1` does the
same (`:88-106`). `setup.{sh,ps1}` now bootstrap only `.env` and `phoenix.toml`.

**Attack scenario:** a binary-installed node runs the service with no catalog in any discovery
root (cwd ancestors, `$PHOENIX_HOME`, exe ancestors, `share/phoenix`, `share`). Combined with F-01,
voice silently degrades to default upstreams; the operator receives no actionable failure at the
API boundary.

**Severity:** Medium.

**Minimal fix:** have both installers fetch/ship `config/catalogs/voice_models.json` into a
discovery root and export `VOICE_MODELS_FILE` explicitly (or set `PHOENIX_HOME` to a tree that
contains it); add a post-install smoke check that fails when the catalog is unreadable; document
the contract in `docs/implementation/PRODUCTION_PACKAGING.md`.

### F-03 — Runtime authorities copied into packages are not bound by build fingerprints

**Files:** `scripts/package-production.mjs:14-17`, `:80-91`, `:137-139`, `:156-165`, `:173-177`;
`scripts/production-inventory.mjs:295-302`.

`packagingFingerprint` covers only `PRODUCTION_PROFILE_CANDIDATES` plus a fixed docs/Docker/workflow
list (`:83-85`). `verification_input_fingerprint` is built from crate/tool/frontend/script files
(`production-inventory.mjs:295-302`); `config/**` is absent. Yet `:156-165` newly copies
`config/models.toml`, `config/providers.toml`, generated catalogs and the voice catalog into every
package. Neither the "source inputs changed" gate (`:139`) nor the post-copy gate (`:174-177`)
detects a change to those files.

**Attack scenario:** an actor with write access to the build workspace modifies
`config/providers.toml` after the frontend verification artifact is produced (changing
`api_key_env` names or a provider `base_url`) and packages it. The manifest still reports
`source_fingerprint` unchanged and `production_ready: false`, so operators treat the package as a
verified build; the shipped runtime authority now routes credentials to a different endpoint.

**Severity:** Medium (integrity/supply chain).

**Minimal fix:** add every copied `config/**` path to `packagingFingerprint` and include their
per-file digests in the manifest; recompute before and after copying and fail on any delta.

### F-04 — Env template "merge" is not generated and parity is unenforced

**Files:** `config/secrets.example.env:1-3`, `.env.example:1-8`,
`scripts/generate-model-config.mjs:581-585`, `scripts/check-model-config.mjs:347-358`.

`config/secrets.example.env` declares itself `GENERATED pointer — DO NOT HAND-EDIT` with
`.env.example` as canonical, but `generateModelConfig` emits only catalog/pricing/manifest
(`:581-585`). Gate I5 checks that both templates contain names with empty values (`:347-358`) but
never compares their active key sets.

**Attack scenario:** a new provider env name is added to the canonical `.env.example` only.
Tooling or operators that read the legacy template report the provider as unconfigured, or omit the
name when bootstrapping `.env`; the two secret-name inventories silently diverge.

**Severity:** Low–Medium.

**Minimal fix:** either generate `config/secrets.example.env` from `.env.example` in
`generateModelConfig` and add it to the I6 byte-identical set, or remove the `GENERATED` header and
add an I5 parity assertion over active (uncommented) key names.

### F-05 — Redirect policy would forward sensitive headers if enabled (latent)

**Files:** `crates/plugins/agents/phoenix-ai-oauth/src/oauth/provider_http.rs:69-75`.

The custom policy calls `attempt.follow()` without `attempt.remove_sensitive_headers()`. All
current callers set `follow_redirects: false` (`anthropic.rs:291`, `github_copilot.rs:152,205,244,345`,
`xai.rs:198`), so no live exposure exists; the risk is a future caller flipping the flag.

**Severity:** Low.

**Minimal fix:** call `attempt.remove_sensitive_headers()` before `follow()`, and/or restrict
follows to same-origin redirects.

### F-06 — Secret-literal scan result (no live credentials found)

Tracked files were scanned with the repository's own `secret_prefixes` vocabulary
(`config/spec/model-config-invariants.json:23-27`; same regex as
`scripts/check-model-config.mjs:62-68`). **No live secret value was found.** Matches were classified
as:

| Location | Classification |
|---|---|
| `phoenix-ai-providers/src/providers/anthropic/mod.rs:589`; `anthropic/stream_tests.rs:63,221` | test fixture values for `api_key` |
| `phoenix-ai-providers/src/providers/mistral/mod.rs:284`; `openai_completions/params.rs:397,403,422`; `openai_responses.rs:535` | header-prefix assertions in unit tests |
| `frontend/src/components/TaskList.tsx:163,263` | false positives: `data-testid`/class identifiers containing the `sk-` substring |

No secret-looking literal appears in `.env.example`, `config/secrets.example.env`,
`config/providers.toml`, `config/models.toml`, or generated catalogs. Values were never printed
during the scan; only file:line, key name and matched prefix were retained.

**Severity:** Informational.

---

## 4. Supply-chain observations (frontend and package scripts)

- `frontend/package.json:6-10` pins `packageManager: pnpm@11.25.0` and constrains Node to
  `>=24 <25`; the pnpm lockfile is tracked (`frontend/pnpm-lock.yaml`). Installs use
  `--frozen-lockfile` (`frontend/Dockerfile:8`, `.github/workflows/production-verification.yml:69`,
  `scripts/build-production.ps1:53`). No `preinstall`/`install`/`postinstall` lifecycle script is
  declared by the project itself.
- No `--ignore-scripts` is used in those install commands, so transitive dependency install
  scripts still execute. Assess whether `pnpm install --ignore-scripts --frozen-lockfile` is
  viable for this build; if not, document the accepted script-execution surface.
- `install.sh:46-63` and `install.ps1:70-105` download the release asset over HTTPS with **no
  checksum or signature verification**, then fetch configuration from the mutable `main` branch
  rather than the pinned release tag, and (on Windows) silently execute a downloaded installer
  (`Start-Process … /S`, `:72-73`). `install.sh:3` advertises `curl … | sh`. A compromised release
  asset or branch yields code/config execution with no integrity check.
  **Action:** publish signed or SHA-256-pinned assets, pin config URLs to `$TAG`, and document an
  out-of-band verification step.
- `scripts/package-production.mjs:221-233` records `cargo`/`rustc`/node versions and a source
  commit in the manifest (`:186-195`), but `production_ready` is deliberately `false` (`:192-197`);
  do not read the artifact as a release-security assertion.
- No dependency advisory sweep was run: the supply-chain skill's collector requires network/GitHub
  metadata and was outside this read-only, no-build phase. Dependency versions are therefore
  **unassessed**, not clean.

---

## 5. Confidence and coverage limits

- **Confidence: moderate** on findings F-01–F-04 (direct code evidence with exact lines); **low** on
  F-05 (latent, no live caller); informational on F-06.
- No cargo, build, test, network, or runtime verification was performed (per instructions).
  Cost-math equivalence in `convert.rs:459-492` was judged by inspection only; it needs a compiled
  regression test before being treated as verified.
- Supporting files outside the stated scope were read for context only and were **not fully
  audited**: `phoenix-ai-types/src/env_api_keys.rs`, `phoenix-ai-utils/.../http.rs`,
  `scripts/production-inventory.mjs`, `scripts/check-model-config.mjs`,
  `scripts/generate-model-config.mjs`, `phoenix-cli/src/server/serve.rs`, `phoenix-api/src/lib.rs`.
  In particular, whether `/api/config/models/reload` is auth-gated depends on host-level mounting
  (`serve.rs:1495-1515`, `phoenix-api/src/lib.rs:558,798`) and was not traceable to a single
  in-scope enforcement point — treated as an open question, not a finding.
- `frontend/src/**` is large; review focused on security-relevant surfaces (`lib/api.ts`,
  `lib/model-providers.ts`, provider-credential call sites in `SettingsSection.tsx`/`Composer.tsx`,
  voice API helpers) rather than every UI component. Client-supplied `api_key`/`base_url` in
  `configureProviderCredentials` (`frontend/src/lib/api.ts:717-735`) reaches a server route outside
  this scope; server-side validation of `base_url` remains unverified.
- The secret scan is prefix-heuristic and cannot detect low-entropy or unprefixed credentials; a
  negative result bounds only the declared prefix vocabulary.
- No files were modified except this report; no commit was created.
