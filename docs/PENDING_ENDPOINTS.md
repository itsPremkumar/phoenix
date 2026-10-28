# Pending Alpha backend endpoints

Generated from `alpha/backend/routes.json` against `phoenix/crates/phoenix-api/src`.

| Metric | Count |
|---|---|
| Alpha (method, path) pairs | 958 |
| Covered | 927 (96.8%) |
| **Pending** | **31** |
| — method gap on a path Phoenix already serves | 0 |
| — path not served at all | 31 |
| — of those, `/api/gateway/*` double-mount aliases | 31 |

Legend: `[method]` = path exists, this HTTP method does not (the methods Phoenix
already serves are listed in parentheses). `[path]` = no route for the path.
`[alias]` = Alpha double-mount of a handler that also exists under `/api/*`.

## Pending by area

| Area | Pending | method gaps | unserved paths |
|---|---|---|---|
| `/api/gateway` | 31 | 0 | 31 |

## Full list

### `/api/gateway` — 31 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/gateway/api/commands` | [alias] | mirror of `/api/commands` |
| 2 | `POST /api/gateway/api/commands/auto-trigger` | [alias] | mirror of `/api/commands/auto-trigger` |
| 3 | `GET /api/gateway/api/commands/categories` | [alias] | mirror of `/api/commands/categories` |
| 4 | `POST /api/gateway/api/commands/execute` | [alias] | mirror of `/api/commands/execute` |
| 5 | `GET /api/gateway/api/commands/lifecycle-rules` | [alias] | mirror of `/api/commands/lifecycle-rules` |
| 6 | `POST /api/gateway/api/commands/phase-transition` | [alias] | mirror of `/api/commands/phase-transition` |
| 7 | `GET /api/gateway/api/commands/search` | [alias] | mirror of `/api/commands/search` |
| 8 | `GET /api/gateway/enterprise/council/releases` | [alias] | mirror of `/enterprise/council/releases` |
| 9 | `POST /api/gateway/enterprise/council/releases/{}/benchmark` | [alias] | mirror of `/enterprise/council/releases/{}/benchmark` |
| 10 | `POST /api/gateway/enterprise/council/releases/{}/promote` | [alias] | mirror of `/enterprise/council/releases/{}/promote` |
| 11 | `POST /api/gateway/enterprise/council/releases/{}/sign` | [alias] | mirror of `/enterprise/council/releases/{}/sign` |
| 12 | `POST /api/gateway/enterprise/council/stage` | [alias] | mirror of `/enterprise/council/stage` |
| 13 | `GET /api/gateway/enterprise/csuite` | [alias] | mirror of `/enterprise/csuite` |
| 14 | `POST /api/gateway/enterprise/departments` | [alias] | mirror of `/enterprise/departments` |
| 15 | `GET /api/gateway/enterprise/discovery` | [alias] | mirror of `/enterprise/discovery` |
| 16 | `POST /api/gateway/enterprise/heartbeat` | [alias] | mirror of `/enterprise/heartbeat` |
| 17 | `GET /api/gateway/enterprise/hierarchy` | [alias] | mirror of `/enterprise/hierarchy` |
| 18 | `POST /api/gateway/enterprise/missions/decompose` | [alias] | mirror of `/enterprise/missions/decompose` |
| 19 | `GET /api/gateway/enterprise/missions/pipeline` | [alias] | mirror of `/enterprise/missions/pipeline` |
| 20 | `GET /api/gateway/enterprise/rfcs` | [alias] | mirror of `/enterprise/rfcs` |
| 21 | `POST /api/gateway/enterprise/rfcs` | [alias] | mirror of `/enterprise/rfcs` |
| 22 | `GET /api/gateway/enterprise/rfcs/{}` | [alias] | mirror of `/enterprise/rfcs/{}` |
| 23 | `POST /api/gateway/enterprise/rfcs/{}/debate` | [alias] | mirror of `/enterprise/rfcs/{}/debate` |
| 24 | `POST /api/gateway/enterprise/rfcs/{}/gate` | [alias] | mirror of `/enterprise/rfcs/{}/gate` |
| 25 | `POST /api/gateway/enterprise/rfcs/{}/review` | [alias] | mirror of `/enterprise/rfcs/{}/review` |
| 26 | `POST /api/gateway/enterprise/sprints/{}/step` | [alias] | mirror of `/enterprise/sprints/{}/step` |
| 27 | `POST /api/gateway/enterprise/sprints/compile` | [alias] | mirror of `/enterprise/sprints/compile` |
| 28 | `GET /api/gateway/enterprise/telemetry` | [alias] | mirror of `/enterprise/telemetry` |
| 29 | `GET /api/gateway/enterprise/treasury` | [alias] | mirror of `/enterprise/treasury` |
| 30 | `POST /api/gateway/enterprise/treasury/allocate` | [alias] | mirror of `/enterprise/treasury/allocate` |
| 31 | `POST /api/gateway/enterprise/treasury/reset-breaker` | [alias] | mirror of `/enterprise/treasury/reset-breaker` |

---

## Resolution of the 31 `/api/gateway` aliases

These are Alpha's double mounts, not extra capability. Both families are answered without
duplicating a handler:

| Alias family | Count | Mechanism |
|---|---|---|
| `/api/gateway/api/commands/*` | 7 | `lib.rs` nests the **real** command router at `/api/gateway` - identical handlers |
| `/api/gateway/enterprise/*` | 24 | one wildcard route in `parity/gateway_aliases.rs` issues a **307 redirect** to `/api/enterprise/*` (method and body preserved) |

The diff tool cannot see nested or wildcard routes, so it still reports them as missing.
They are answered at runtime; the table above is the manual reconciliation.