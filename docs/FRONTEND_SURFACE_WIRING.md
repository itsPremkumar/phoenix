# Frontend surface wiring for the session's backend families

Every backend family written in this session now has a frontend surface. This
document records, per family, where the UI lives, which routes it calls, and
what remains outside the browser.

## Already wired before this pass (no change needed)

| Family | Frontend surface | Routes called |
|---|---|---|
| Group coordination | `sections/GroupCoordinationPanel.tsx` + `lib/group-coordination.ts` | `GET /groups/{room}/coordination`, claim take/release/reclaim, `POST /groups/{room}/reconcile` |
| Realtime voice + wake-word | `components/VoiceControls.tsx` + the voice socket client | WS `/multimodal/voice` with `arm`/`disarm`/audio frames; the capability report drives the wake-available gate |
| Command handlers | `lib/commands.ts` + `Composer.tsx` | `GET /commands`, `POST /commands/execute` — Alpha's system commands (`/skill:create`, `/goal:decompose`, `/doctor`, …) are executable from the composer because the backend now dispatches them |
| OCR | `lib/multimodal.ts` + `VoiceControls`/`SettingsSection` | `POST /multimodal/ocr` — the response now carries the T1→T2→T3 attempt walk, engine and tier |
| Swarm create + run | `lib/swarm-send.ts` + `SwarmModeControl.tsx` | `POST /swarms`, `POST /swarms/{id}/run-async` |

## Wired in this pass

### Swarm supervisor operations — `lib/swarm-ops.ts` + `components/swarm-ops/SwarmOpsStrip.tsx`

Rendered inside `SwarmRunBoard`'s expanded swarm row. Three controls, each
calling one route and rendering exactly its verdict:

- **Step** — `POST /swarms/{id}/step`. The result line reports the tick status,
  recovered leases, blocked tasks and live tasks. A `consensus_pending` hold is
  rendered as the hold it is, with the reason.
- **Consensus** — `POST /swarms/{id}/consensus`. One vote per submission (the
  backend neutralizes duplicate voters), with the evaluated status and the
  `gates_dispatch` disclosure surfaced.
- **Restart recovery** — `GET /swarms/restart-recovery` (scan), then
  `POST /swarms/{id}/restart-recovery/resume` and `.../abandon` when this swarm
  is stalled. The scan result states whether *this* swarm is stalled and how
  many launch receipts were fenced.

The partial-create inventory (`GET /swarms/recovery`,
`POST /swarms/recovery/{goal_id}`) is wired in `lib/swarm-ops.ts`
(`fetchRecoveryOrphans`, `recoverSwarmGoal`) for the Team Ops surface.

### Free router — `lib/free-router.ts` + `FreeCatalogMenu.tsx`

The header's free-model menu gained a **"Sync daily now"** button
(`POST /models/free/sync` — forced discovery + the durable sync stamp) and a
router block read live when the panel opens (`GET /models/free/router`): the
count of ranked `eligible_candidates`, the daily-sync-due flag, the
unavailability reason when nothing is attemptable, and the first five
`free:provider:model` candidates. The routed chat itself
(`POST /models/free/chat`) is wired in `lib/free-router.ts` (`freeChat`) for
surfaces that want a one-shot free-model answer.

### Channels — `lib/channels.ts` + `sections/ChannelsSection.tsx`

Each configured provider card gains an **"Activate now"** button
(`POST /channels/{provider}/activate`): builds and registers the live adapter
from the stored credentials without a restart, and the result's `health` is
rendered (`unavailable` reads as "check the credentials", not as success). The
binding-code redemption seam (`POST /channels/{provider}/redeem`) is wired as
`redeemBinding` for adapter flows; the browser surface continues to use the
connect code, which the bot redeems.

### APEX executive — `lib/apex.ts` + `sections/ApexSection.tsx`

The control row gains **"Sweep all sessions"** (`POST /apex/executive/sweep`):
one bounded executive pass over every active session, with the notice reporting
how many sessions were processed and how many changed state. The per-session
"Run one cycle" button already drove the executive cycle.

## Still outside the browser (by design)

- **The daily free-catalog sync and the executive sweep as *scheduled* work**:
  the buttons trigger one pass; making either continuous requires a durable
  scheduled job calling the same endpoint, which is what both responses state.
- **WeChat and Buzz delivery**: the adapters refuse with the named missing
  transport; the channels panel surfaces their degraded health honestly.
- **The wake-word scorer itself**: the browser streams frames; the scorer runs
  behind `tools.realtime_voice.wake_word_endpoint` as operator infrastructure.

All wiring is source-only: nothing in this pass was compiled, built, or run
against a live backend.
