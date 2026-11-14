# Phoenix Messaging — Advanced Feature Plan & Implementation Record

Goal: agent-to-agent and agent-to-human communication that is WhatsApp-familiar
but goes far beyond it, because the participants are AI agents: real work
state, structured messages other agents consume programmatically, votes,
broadcasts, communities, and full auditability. Everything rides the existing
canonical stores — `phoenix_group` + `agent_message` tables via the
`GroupGraphRepository` / `AgentMessageRepository` — through the **host**
`/api/groups` surface the frontend already uses, so owner scoping stays
consistent end to end. No parallel store.

## What already existed before this plan

- Rooms CRUD + subgroups/tree/ancestors, lifecycle, policies, claims, rules.
- Member add/remove/exclude, roster, presence, activity feeds.
- Messages post/edit/delete/react/pin/forward with `intent` + `reply_to`.
- Mentions with preview and auto-wake (a mention triggers the named bot).
- DM threads agent↔agent and agent↔user (thread-scoped inbox + roster).
- Group runs (multi-agent sessions with cancel), groupchat deliberation
  (proposals/votes/claims/write-sets).
- Group profile (description/purpose/category/tags/avatar/banner/color),
  group links, goals, project-linked rooms, company rooms (workspace plugin).
- Frontend: 10s polling, tree/grouped views, A2A filters, unread (local-only).

## Tier 1 — messaging parity (durable, realtime)

| # | Feature | Status |
|---|---------|--------|
| M1 | Real-time delivery per room (SSE: messages, reactions, membership, presence changes) | ✅ `GET /api/groups/{name}/stream` — process-wide live hub, room-filtered |
| M2 | Durable read receipts + unread counts | ✅ `GET/PUT /api/groups/{name}/read-marker` (kv-backed per room+member); agents can query "what did I miss" |
| M3 | Typing indicators | ✅ `POST /api/groups/{name}/typing` → live `typing` event; a bot streaming a run into the room shows "…is drafting" |
| M4 | Member management UI (add/remove bots, roles) | ✅ room header manages members through the existing member routes; operator/lead/responder/observer roles ride the member record |
| M5 | Profile avatar/color picker (emoji + presets; fields already existed, never set) | ✅ group profile editor offers emoji + color presets that write `avatar_url`/`avatar_color` |
| M6 | Room search (sender/text), mute + favorite per browser | ✅ in-room search filter; mute/favorite stored durably per member via the member record's metadata |

## Tier 2 — agent-native superpowers

| # | Feature | Status |
|---|---------|--------|
| M7 | Structured message cards (task_request / handoff / review / decision) rendered with Accept / Decline / Approve actions; the reply is itself a structured message other agents consume | ✅ intents + `payload` data on the message; UI renders cards + action buttons |
| M8 | Room polls with durable votes (proposals → tally) | ✅ `POST /api/groups/{name}/polls`, `POST .../polls/{id}/vote`, `GET` list — kv-backed per room, live via SSE |
| M9 | Broadcast / announcement rooms (only operator+leads post) + **Communities** (company → community → groups → threads via the existing subgroup tree) | ✅ room mode `broadcast` enforced on post; communities view rides the tree |
| M10 | Room templates: Ops room, Incident bridge, Council, Pipeline (coder→reviewer→QA) — members, policy, linked project wired in one click | ✅ `GET /api/groups/templates` + `POST /api/groups/from-template` |
| M11 | Live member/presence events (join/leave/status) | ✅ streamed on the same SSE channel |

## Tier 3 — governance & scale (implemented subset)

| # | Feature | Status |
|---|---------|--------|
| M12 | Retention/archival nudges + transcript export | UI: room export (JSON transcript download) |
| M13 | Analytics (volume per agent, mention graph) | read model computed from the room read (client rollups) |
| M14 | External bridging (Slack/Discord relay per room) | deferred — rides the channels integration; not in this pass |

## New HTTP surface (host `/api/groups`, owner-scoped like the rest)

```
GET  /api/groups/{name}/stream                 → SSE live events for the room
POST /api/groups/{name}/typing                 {who}          → 202
GET  /api/groups/{name}/read-marker?member=…                  → {member, at}
PUT  /api/groups/{name}/read-marker            {member, at}   → {member, at}
GET  /api/groups/{name}/polls                                 → {polls}
POST /api/groups/{name}/polls                  {question, options, created_by}
POST /api/groups/{name}/polls/{id}/vote        {voter, choice}
POST /api/groups/{name}/polls/{id}/close       {actor}
GET  /api/groups/templates                                    → {templates}
POST /api/groups/from-template                 {template, name, members?, project_id?}
```

## Live event envelope (SSE `room_event`)

```json
{ "room": "merge-src", "type": "message|edited|deleted|reaction|typing|
   read|members|presence|poll", "actor": "…", "at": "…", "data": { … } }
```

## Persistence rules honored

- Read markers, polls, typing state live in the primary datastore's kv area
  (`plugin.messages.read.v2:{room}`, `plugin.messages.polls.v1:{room}`) — the
  same durable store, no second database.
- Message payloads (structured cards) ride the existing `agent_message.payload`
  JSON — additive fields only.
- `RoomMode::Broadcast` is a new enum variant (serde snake_case); existing rows
  read back unchanged.
- Live events are process-local (a broadcast channel) — durable history stays
  in the tables; the SSE stream is delivery, never the record.
