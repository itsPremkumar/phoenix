# Persistence fix — 2026-11-20

## Root cause of recurring data loss
Every service restart wiped all seeded data. Cause: the external SurrealDB was
started with `surreal start --bind ... --user root --pass ...` with NO datastore
path. SurrealDB 4.x defaults to `PATH=memory`, so all data lived only in RAM and
vanished whenever the process was restarted (which happened repeatedly during
this session due to build/server restarts).

## Fix
Start SurrealDB with a persistent datastore path:

```
$env:SURREAL_PASS = (Get-Content store.pass -Raw).Trim()
$env:SURREAL_PATH = "rocksdb:C:\Users\PREM KUMAR\AppData\Roaming\phoenix\surreal-data"
$env:SURREAL_BIND = "127.0.0.1:8000"
$env:SURREAL_USER = "root"
surreal db start
```

(The `rocksdb:` scheme is deprecated in favor of `surrealkv://` but auto-migrates;
either works.)

## Verified
After restarting BOTH SurrealDB and Phoenix serve, direct DB query showed:
- phoenix_project 11, bot 11, goal 26 (survived restart)
API after service restart:
- projects 11, bots 11, groups 8, skills 26, goals 26, missions 1

## Current deployed state
- Installed binary: %APPDATA%\phoenix\bin\phoenix.exe, build 11/20 18:32, hash
  matches C:\phx-t\debug\phoenix.exe (all ~190 committed fixes through round 11,
  including subagent shape, schema fixes, URL dedup, UI honesty).
- SurrealDB: persistent rocksdb datastore on 127.0.0.1:8000.
- phoenix serve running; /api/health OK.
- UI verified via screenshots: full nav, chat workspace, 11 agents, 11 projects,
  goals, conversations, composer — all rendering live seeded data.

## Note for operators
If using the managed local sidecar instead of external SurrealDB, config
`database.surreal.path` (default phoenix.surrealdb) already persists. The
in-memory problem only affected the manually-started external instance.
