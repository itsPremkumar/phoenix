# LLM configuration

Phoenix keeps **host** settings in `phoenix.toml` and **model** settings in a separate
`llm.yaml` (JSON and TOML are also accepted). Credentials are the one thing that never belongs
in either file: they live in `.env`, and the LLM file names the environment variable.

This split follows the same principle as Hermes (`~/.hermes/config.yaml` for behaviour,
`.env` for secrets only), OpenCode (`opencode.json` for providers/models) and the Alpha
requirements: a provider-independent model catalogue, explicit capabilities, and an explicit
fallback policy.

```
phoenix.toml          host: server, database, tools, security, scheduler
llm.yaml              LLM: providers, models, routing, budgets, auxiliary slots
.env                  secrets only (gitignored)
llm.schema.json       editor validation and completion
llm.example.yaml      a complete, commented reference
.env.example          the credential template
```

## Quick start

1. Copy the credential template and add at least one key:

   ```powershell
   Copy-Item .env.example .env
   # edit .env: OPENROUTER_API_KEY=sk-or-...
   ```

2. Copy the example LLM file, or start from the short `llm.yaml` shipped in this repository.

3. Enable the file in `phoenix.toml`:

   ```toml
   [llm]
   enabled = true
   file = "llm.yaml"
   profile = "default"
   require_env_keys = true
   ```

4. Validate and start:

   ```powershell
   .\target\debug\phoenix.exe doctor
   .\target\debug\phoenix.exe serve
   ```

`doctor` reports the resolved default model, every provider and whether the storage/API are
ready. A missing key or an unknown profile is a startup error, not a mid-conversation failure.

## Precedence

The loader applies layers in this order, each one overriding the previous:

```
defaults  ->  profiles.<selected>  ->  [profiles.<name>] in phoenix.toml  ->  -c key=value
```

The LLM file is merged into the TOML document **before** `[profiles.*]` and `-c`, so a Phoenix
profile or a command-line override still has the last word. Within the LLM document, a profile
is deep-merged over `defaults`; maps merge key-wise and scalars/lists replace.

The selected profile comes from, in order:

1. `PHOENIX_LLM_PROFILE`
2. `[llm].profile` in `phoenix.toml`
3. `profile:` in the LLM document
4. `default`

```powershell
$env:PHOENIX_LLM_PROFILE = "local"
phoenix serve
```

## Credentials and `.env`

Phoenix loads `.env` once at CLI startup, before configuration:

1. `PHOENIX_ENV_FILE`, when set (only this file)
2. `./.env`
3. `%APPDATA%\phoenix\.env`, `$XDG_CONFIG_HOME/phoenix/.env` or `~/.config/phoenix/.env`

An existing process variable is **never** overwritten, so a shell export always wins over a
stale file. Missing files are not an error. Values support `export`, single/double quotes,
`\n`, `\r`, `\t`, `\\`, `\"`, and trailing `# comments` on unquoted values.

Providers name a variable; they never store the value:

```yaml
providers:
  openrouter:
    preset: openrouter
    api_key_env: OPENROUTER_API_KEY
```

`api_key_env` also accepts a list. The first key is primary and the rest form a credential
pool that is tried when a key is rate-limited:

```yaml
    api_key_env: [OPENROUTER_API_KEY, OPENROUTER_API_KEY_BACKUP]
```

Inline `api_key:` is refused while `[llm].require_env_keys = true` (the default). If you
deliberately need a literal, set `require_env_keys = false`; the recommended path is always
`.env`.

## Providers

`providers` is a map keyed by the Phoenix provider id. A string value is a preset name:

```yaml
providers:
  openrouter: openrouter
  local:
    preset: ollama
```

A preset fills `kind`, `base_url` and the conventional `api_key_env`. Any field can be
overridden, and a provider can be disabled without deleting it:

| Preset | Kind | Base URL | Key variable |
| --- | --- | --- | --- |
| `openrouter` | `open_ai_compatible` | `https://openrouter.ai/api` | `OPENROUTER_API_KEY` |
| `openai` | `open_ai_compatible` | `https://api.openai.com` | `OPENAI_API_KEY` |
| `anthropic` | `anthropic` | `https://api.anthropic.com` | `ANTHROPIC_API_KEY` |
| `gemini` / `google` | `gemini` | `https://generativelanguage.googleapis.com` | `GEMINI_API_KEY` |
| `ollama` | `ollama` | `http://127.0.0.1:11434` | — |
| `lmstudio` | `open_ai_compatible` | `http://127.0.0.1:1234` | — |
| `groq` | `open_ai_compatible` | `https://api.groq.com/openai` | `GROQ_API_KEY` |
| `deepseek` | `open_ai_compatible` | `https://api.deepseek.com` | `DEEPSEEK_API_KEY` |
| `mistral` | `open_ai_compatible` | `https://api.mistral.ai` | `MISTRAL_API_KEY` |
| `together` | `open_ai_compatible` | `https://api.together.xyz` | `TOGETHER_API_KEY` |
| `fireworks` | `open_ai_compatible` | `https://api.fireworks.ai/inference` | `FIREWORKS_API_KEY` |
| `xai` | `open_ai_compatible` | `https://api.x.ai` | `XAI_API_KEY` |
| `cerebras` | `open_ai_compatible` | `https://api.cerebras.ai` | `CEREBRAS_API_KEY` |
| `perplexity` | `open_ai_compatible` | `https://api.perplexity.ai` | `PERPLEXITY_API_KEY` |
| `openai_compatible` / `custom` | `open_ai_compatible` | — | — |

**Base URLs do not include `/v1`.** Phoenix appends the wire path (`/v1/chat/completions`,
`/v1/messages`, `/api/chat`, …). `https://openrouter.ai/api` is correct;
`https://openrouter.ai/api/v1` produces a 404.

Other provider fields: `wire_api` (`chat_completions` or `responses`), `timeout_ms`,
`max_retries`, `retry_base_delay_ms`, `retry_max_delay_ms`, `retry_jitter`, `headers`,
`cache_enabled`, `cache_ttl_secs`, `context_window`, `vision_model`, `generation_model`, and
`profile` (a named provider profile supplying defaults).

## Models

`models` is a map keyed by the **Phoenix model id**. The id is what `-m/--model`,
`default_model`, `vision.model` and delegation use; `model:` is the name sent upstream.

```yaml
models:
  chat:
    provider: openrouter
    model: openai/gpt-4o-mini
    display_name: "GPT-4o mini"
    aliases: [default, main]
    context_window: 128000
    max_output_tokens: 1024
    pricing:
      input_per_million: 0.15
      output_per_million: 0.60
      cached_input_per_million: 0.075
    capabilities:
      image_input: supported
      tool_calling: supported
      structured_output: supported
    tags: [chat, vision, cheap]
```

A string entry is shorthand for the upstream model name; it uses `default_provider`, or the
only provider defined:

```yaml
default_provider: openrouter
models:
  mini: openai/gpt-4o-mini
```

If `model:` is omitted it defaults to the id. `provider` may be omitted when
`default_provider` is set or exactly one provider exists. When `default_model` is omitted,
the first model tagged `chat` (or the first model) becomes the default.

### Capabilities

Capabilities are explicit, never inferred from a model name. A partial map is filled from
Phoenix's defaults (`text_input`, `text_output` and `streaming` supported; the rest
`not_verified`). Values are `supported`, `unsupported`, `unknown` or `not_verified`, or a
boolean (`true` → supported, `false` → unsupported).

The friendly shorthands map to the corresponding capability:

| Shorthand | Capability |
| --- | --- |
| `vision` | `image_input` |
| `tools` | `tool_calling` |
| `reasoning` | `reasoning` |
| `json` | `structured_output` |
| `embeddings` | `embeddings` |
| `streaming` | `streaming` |
| `audio` | `audio_input` |
| `video` | `video_input` |
| `files` | `file_input` |

### Fallbacks

Phoenix never switches models on its own. Fallbacks are opt-in and reported when used:

```yaml
models:
  chat:
    fallbacks: [fast]
    fallback_mode: configured
```

Both models must exist in the selected profile.

## Budgets

Budgets merge into `[agent.budget]` and are enforced before every model and tool call:

```yaml
budgets:
  max_total_tokens: 200000
  max_cost_usd: 1.00        # converted to max_cost_micros
  max_steps: 40
  max_tool_calls: 80
  max_wall_clock_secs: 600
```

`max_cost_usd` and `max_cost_micros` are mutually exclusive. A tight budget is the reliable
way to run against a small provider balance: OpenRouter rejects a request whose
`max_output_tokens` exceeds what the remaining credit can buy, so keep the model's
`max_output_tokens` within the balance as well.

## Auxiliary slots

Compaction, title generation, the approval reviewer and the goal judge are side tasks. They
use their own route so a cheap model can answer them and a failure there cannot fail the
conversation:

```yaml
auxiliary:
  routes:
    - provider: openrouter
      model: openai/gpt-4o-mini
  fallback_model: openai/gpt-4o-mini
  free_only: false
  credentials:
    cooldown_seconds: 60
    extra_keys:
      openrouter: ["env:OPENROUTER_API_KEY_BACKUP"]
```

`routes[].model` is the upstream model name, not a Phoenix model id. The main model remains
the last resort.

## Embeddings

```yaml
embeddings:
  local: true        # built-in embedder: no key, no network
  dimensions: 384
```

For a remote embedder use `provider`, `model`, `base_url` and `timeout_ms` instead. The
convenience block is written into `[memory]` (`embedding_provider`, `embedding_model`,
`embedding_base_url`, `vector_dim`, …), which can also be set directly:

```yaml
memory:
  retrieval_enabled: true
  retrieval_limit: 6
  hybrid_search: true
```

The selected profile decides the embedding backend: `local: true` (or `enabled: false`)
clears a remote provider inherited from `defaults` or from `[memory]` in `phoenix.toml`,
while naming `provider`/`model`/`base_url` selects the remote backend and wins over a local
default. When the profile says nothing, `defaults` applies, then the host configuration.

## Vision and image generation

```yaml
vision:
  enabled: true
  model: chat        # a Phoenix model id with image_input: supported
```

The block sets `tools.vision` and `tools.vision_model`. `image_generation` has the same shape
(`tools.image_generation`, `tools.image_model`) and is off by default because it spends money.

## Everything else

`agent`, `tools`, `memory`, `delegation`, `orchestrator`, `provider_profiles` and `auxiliary`
are passed through to their normal Phoenix sections. This means an LLM document can own the
model-related half of those sections without duplicating every host setting. Keys that are
not LLM sections are rejected with a list of the accepted sections, so a typo cannot silently
disable a setting.

## Validation and editor support

- `phoenix doctor` loads and validates the merged configuration.
- `llm.schema.json` describes the whole document. The `yaml-language-server` comment at the
  top of `llm.yaml` gives VS Code, Cursor and Neovim completion and inline errors.
- Unknown provider keys, model keys, capability names, budget names and top-level sections
  are rejected with the path that is wrong.
- JSON and TOML documents are accepted by extension (`.json`, `.toml`); the shape is the same.

## Migrating from `[[providers]]` / `[[models]]`

1. Add `[llm] enabled = true` to `phoenix.toml`.
2. Move each `[[providers]]` block to `providers.<id>`; replace `api_key = "env:NAME"` with
   `api_key_env: NAME`, or keep the preset.
3. Move each `[[models]]` block to `models.<id>`; `id` becomes the map key and may be removed
   from the body.
4. Keep `default_model` in the LLM file (or let Phoenix choose the first chat model).
5. Remove the old tables once `phoenix doctor` is clean.

The loader deep-merges the LLM file over the TOML document, so the old tables do not need to
be deleted on day one — but the file wins for every section it defines.

## Security notes

- `.env` is gitignored. Never commit it; commit `.env.example` instead.
- `api_key` values are redacted when configuration is serialized.
- `env:NAME` is resolved at load time and a missing variable is a startup error. A disabled
  provider may omit its key.
- A credential pool entry is tried in order; a failed key is stepped over rather than failing
  the provider.
- Keep `require_env_keys = true` unless a deployment has an external secret injector that
  cannot set environment variables.

## Troubleshooting

| Symptom | Cause | Fix |
| --- | --- | --- |
| `environment variable X is not set` | Key absent from `.env` and the shell | Add `X=...` to `.env`, or export it |
| Provider returns 404 | `base_url` includes `/v1` | Use the base URL without `/v1` |
| Provider returns 402 | Output budget exceeds the remaining credit | Lower `max_output_tokens` or the budget |
| `profile X does not exist` | Profile selection typo | Check `profiles:` or `PHOENIX_LLM_PROFILE` |
| `unrecognized ... key` | Typo in the LLM file | The error lists the accepted keys |
| Changes have no effect | `[llm].enabled` is false, or another `.env`/profile won | Run `phoenix doctor`, check precedence |
