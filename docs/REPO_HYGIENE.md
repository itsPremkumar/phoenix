# Repository hygiene — what must never be shared

Phoenix keeps all operator secrets and live workspace data **outside** version control. The files below are ignored on purpose; verify they stay that way before sharing the repository or a release bundle.

## Never commit or attach

| Path | Why |
|---|---|
| `.env` | Contains the live `OPENROUTER_API_KEY`. Rotate it at the provider if exposed. |
| `store.pass` (in `%APPDATA%\phoenix`) | SurrealDB root password. |
| `phoenix-link.key` (in `%APPDATA%\phoenix`) | Phoenix Link private key. |
| `phoenix.surrealdb/` | The real local datastore (~80 MB). Contains seeded and runtime records. |
| `backups/` | Timestamped `.surql` exports of that datastore — equally sensitive. |
| `*.db`, `*.sqlite*`, `*.pem`, `*.key`, `*.p12`, `*.pfx` | Local databases and key material. |

Configuration references these with `file:` / `env:` indirection. `${VAR}` placeholders inside `file:` paths are expanded at runtime, so paths stay portable across machines.

## Back up the datastore

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File .\powershell\runtime\backup-db.ps1
```

This resolves the SurrealDB CLI and password file the same way `seed/import.ps1` does, then writes `backups/phoenix-<timestamp>.surql`. Override with `-Cli`, `-PassFile`, `-Endpoint`, `-Namespace`, `-Database`, or `-OutputDir` if needed. The output directory is gitignored.

## Before sharing the repository

```powershell
# 1. Nothing sensitive is tracked
git ls-files | Select-String -Pattern '\.env$|store\.pass|\.key$|phoenix\.surrealdb|backups/'

# 2. Sensitive paths are still ignored
git check-ignore -v .env phoenix.surrealdb/ backups/

# 3. Working tree contains no unexpected files
git status --short --untracked-files=all
```

All three checks should come back empty / ignored as expected. If any secret or database dump was ever committed, treat it as compromised: rotate the credential and purge it from history, not just from the latest commit.
