# Model providers

## Overview

Phoenix ships a large model catalog but you choose what runs. Model facts live
in `config/models.toml`; providers and their env-var key names live in
`config/providers.toml`; your selection and caps live in
`$PHOENIX_HOME/operator.toml`. Nothing requires recompiling to switch models.

Current catalog (verified): 9,049 model entries (9,023 enabled), 9,047 unique
after case folding, from 260 providers. README and `llms*.txt` carry the same
counts; the catalog files are the authority.

## Configure a provider

1. Find the provider and its key name in `config/providers.toml`
   under its `api_key_env` field. `phoenix config models doctor` reports
   provider credential variable names and whether they are present.
2. Add that exact variable name and your secret value to the ignored `.env`
   file. Provider credential names are deliberately not copied into
   `.env.example`. The legacy `phoenix-inference` adapter retains the separate
   `PHOENIX_API_KEY` compatibility name.

3. Never put the value in `phoenix.toml`; use `env:NAME` / `file:PATH`
   references if you mention it at all.

## Choose a model

Edit `operator.toml`:

```toml
default_model = "chat"        # alias
# or a canonical id:
# default_model = "openrouter/nvidia/nemotron-3.5-lightning:free"
```

Inspect resolution:

```powershell
phoenix config models explain chat   # resolution trace + file:line provenance
phoenix config models status         # generation, hash, applied/rejected
phoenix config models validate
phoenix config models reload
```

Aliases are pointers, not pricing identities (e.g. `chat`, `chat-fast`,
`premium`, `reasoning`, `sonnet`, `vision`). Resolve an alias to a canonical id
before reasoning about price or limits.

## Local providers

Phoenix can target local inference servers (Ollama, LM Studio, vLLM) with
ports configured in `config/endpoints.json` and provider entries in
`config/providers.toml`. Use `--local-provider` with `phoenix exec` when
appropriate.

## Capabilities and fallback

- Capabilities (vision, tools, reasoning, streaming…) are model facts, checked
  before dispatch; `strict_capabilities` turns "not verified" into an error.
- Fallback chains are opt-in per model: the router only falls back when the
  model's `fallback_mode` is configured. There is no silent newest-model
  failover.

## Pricing and usage

Per-model pricing comes from the catalog; usage is tracked per run and across
parent/child budget trees. `phoenix` surfaces usage in the CLI and API.

## Caveats

- Older planning documents quote 8,875 / 232; regenerate counts from the
  catalog files, don't copy.
- Two model ids differ only by case, which strict JSON consumers collapse;
  this violates invariant I1 and must be fixed in `config/models.toml`.
- Gemini streaming is not implemented in one adapter path.
