# The Alpha gateway's route declarations — a reference copy

This directory is **not a service**. Nothing here is started, imported or
served by this workspace. The runtime that serves the UI is the Rust
`phoenix` server in `crates/`, and the UI talks to it through the relay in
`apps/frontend/src/app/api/[...path]/route.ts`.

## Why these files are here

The UI in `apps/frontend` was written against a FastAPI gateway, and a
handful of its test suites are *contract pins*: they read the gateway's own
route declarations and assert that the route the client calls is the route
the server declares, with the same method and the same path shape. A pin
that only checked a fixture would drift from the server it is meant to
describe, so the pins read the real source.

Those pins are worth keeping. They are how a route rename in the client is
caught before it reaches a user. What is not worth doing is shipping a
second, runnable backend next to the runtime that is actually in use: two
backends in one tree invite the mistake of debugging against the one that
is not serving anything.

So the tree holds the thirteen files the pins read, at the paths the pins
expect, and nothing else. The files are unmodified copies of the Alpha
gateway's sources.

## What the pins now mean here

A pin that passes says the client's call and the Alpha gateway's
declaration still agree. It does **not** say the Phoenix runtime serves
that route. The runtime's own route table lives in
`crates/phoenix-api/src/`, and the relay answers a route the runtime does
not have with `501` and a reason rather than with an empty success — so a
surface that the runtime does not implement is visibly unavailable instead
of silently empty.

## The mapping between the two

The relay in `apps/frontend/src/lib/phoenix/rules.ts` is the whole story:
it names the routes that are connected, the ones whose path differs, and
the ones whose payload shape differs. A route that is not named there is
forwarded unchanged, and the runtime decides whether it exists.

The files here are:

| File | Pins |
| --- | --- |
| `app/gateway/app.py` | `src/lib/swarm-messages-wiring.test.mjs` |
| `app/gateway/routers/bots.py` | `src/lib/bot-fields.test.mjs` |
| `app/gateway/routers/models.py` | `src/lib/moa.test.mjs` |
| `app/gateway/routers/swarms.py` | `src/lib/swarm-events.test.mjs` |
| `app/gateway/routers/autonomy.py` | `src/lib/supervisor.test.mjs` |
| `app/gateway/routers/peer_network.py` | `src/lib/external-alpha.test.mjs`, `src/lib/peer-network.test.mjs` |
| `app/gateway/routers/a2a.py` | `src/lib/protocols.test.mjs` |
| `app/gateway/routers/agent_messages.py` | `src/lib/protocols.test.mjs` |
| `app/gateway/routers/deliveries.py` | `src/lib/protocols.test.mjs` |
| `app/gateway/routers/input_polish.py` | `src/lib/protocols.test.mjs` |
| `packages/harness/alpha/peer_network/storage.py` | `src/lib/external-alpha.test.mjs` |
| `packages/harness/alpha/peer_network/transcript.py` | `src/lib/external-alpha.test.mjs` |
| `packages/harness/alpha/peer_network/service.py` | `src/lib/external-alpha.test.mjs`, `src/lib/peer-network.test.mjs` |
| `packages/harness/alpha/commands/catalog.py` | `src/lib/slash-command-palette.test.mjs` |
