# Getting started

## 1. Install

Windows:

```powershell
git clone https://github.com/itsPremkumar/phoenix
cd phoenix
./powershell/entrypoints/setup.ps1
```

Linux/macOS (or Git Bash): `bash setup.sh`.

Full details and prerequisites: [`user/INSTALLATION.md`](user/INSTALLATION.md).

## 2. Configure

```powershell
# .env  (never commit it)
OPENROUTER_API_KEY=your-key

# %APPDATA%\phoenix\operator.toml
default_model = "chat"
```

Provider names and model ids: [`user/MODEL_PROVIDERS.md`](user/MODEL_PROVIDERS.md).

## 3. Verify

```powershell
phoenix doctor
phoenix capabilities --deep
```

Mutating probes (store round-trips, a live agent turn) are skipped unless you
pass `--allow-mutating-probes`; use it only against disposable staging.

## 4. Open the interfaces

Endpoint/port defaults are defined in `config/endpoints.json` (source of truth).

- Web UI: the `phoenix` port from `config/endpoints.json`
- CLI: `phoenix --help`
- TUI: `phoenix tui`

## 5. Run your first agent

```powershell
phoenix exec "List the top-level directories of this repository and explain what each contains"
```

Useful flags: `-m <model>`, `--json`, `--permission-mode`,
`-s/--sandbox`, `-C <dir>`.

## 6. Explore

- Memory: `phoenix memory overview`, `phoenix memory recall "..."`.
- Service: `phoenix service status`, `phoenix service logs`.
- Plugins: `phoenix plugins --help`.
- Models: `phoenix config models list`, `phoenix config models explain chat`.

## 7. Read next

- [`ARCHITECTURE_OVERVIEW.md`](ARCHITECTURE_OVERVIEW.md) — how the system fits together.
- [`FEATURES.md`](FEATURES.md) and [`FEATURE_MATRIX.md`](FEATURE_MATRIX.md) — what works, what is experimental.
- [`FAQ.md`](FAQ.md) — common questions.
- [`../CONTRIBUTING.md`](plans/CONTRIBUTING.md) and [`development/DEVELOPER_GUIDE.md`](development/DEVELOPER_GUIDE.md) — contributing.

## Troubleshooting

See [`user/TROUBLESHOOTING.md`](user/TROUBLESHOOTING.md), or the FAQ's
"Something is broken" entries.
