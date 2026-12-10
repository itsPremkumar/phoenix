# Proposed operator-config cutover patch (not applied by tooling)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Per `AGENTS.md`, `phoenix.toml`, `.env` and `operator.toml` are read-only to tooling.
This document proposes the exact change for the operator to apply after the model-config
consolidation phases land. It is not applied by this session.

## Why

After the S4/S5 cutover the model authority is:

- facts: `config/models.toml` + `config/providers.toml`
- selections: `%APPDATA%\phoenix\operator.toml`
- rules: `config/spec/model-config-invariants.json`

`phoenix.toml` still carries the legacy inline tables and pointers. They are mapped
and repaired on every load (the repeated warnings in the service log), and the
inline `[[models]]` entry is what makes `default-chat` ambiguous: the legacy
default is overridden by the operator profile on every startup.

## Proposed diff for `phoenix.toml`

```diff
-default_model = "default-chat"
+# default_model: provided by %APPDATA%\phoenix\operator.toml (profile "default")
@@
-[[providers]]
-id = "openrouter"
-enabled = true
-kind = "open_ai_compatible"
-base_url = "https://openrouter.ai/api/v1"
-api_key = "env:OPENROUTER_API_KEY"
+# provider wiring lives in config/providers.toml
@@
-[[models]]
-id = "default-chat"
-provider = "openrouter"
-model = "nvidia/nemotron-3.5-lightning:free"
-display_name = "Default chat model"
-context_window = 128000
-max_output_tokens = 16384
-tags = ["chat"]
+# model facts live in config/models.toml
@@
 [evolution]
-eval_model = "default-chat"
+eval_model = ""          # empty = resolved from the configured model policy
 optimizer_model = ""
 judge_model = ""
```

## Preconditions (all must be true before applying)

1. `phoenix config models doctor` exits 0 (R1.1).
2. The Rust half of the parity corpus is green (R1.3).
3. `rg "catalog_loader|PHOENIX_MODEL_CONFIG_V2" crates` finds nothing (R1.6).
4. `phoenix models list` shows the operator default resolving to
   `openrouter/nvidia/nemotron-3.5-lightning:free`.
5. The previous binary is kept as rollback.

## Rollback

Restore `phoenix.toml` from version control and the previous binary from
`bin\phoenix.previous.exe`. The authority files are unchanged by this patch, so a
rollback cannot lose model data.

## Verification after applying

```powershell
& phoenix.exe config models doctor
& phoenix.exe models list
& phoenix.exe exec "Reply with exactly: phoenix-ok"
```

Expected: exit 0, the canonical default listed, and `phoenix-ok`.
