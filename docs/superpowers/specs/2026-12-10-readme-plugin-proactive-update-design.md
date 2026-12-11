# README plugin-first / proactive update — short design

**Date:** 2026-12-10 · **Approved by:** user instruction "FULL UPDATE IT" (2026-12-10)

## Findings (README vs code)

README mentions "90 plugin crates" and "proactive workers" in passing but never
explains them. Missing, all verified in-tree today:

- Plugin-first architecture: `phoenix-plugins` (kernel host: catalog/composition/
  factory/host/manifest), `phoenix-plugin-sdk` (linked-plugin contracts),
  `phoenix-host-composition` (assembles host + tool policy/registry from operator
  config); 90 plugin crates by area (agents 9, memory, tools 18, proactive 4,
  scheduling, protocols, work, governance, learning, desktop…).
- Proactive system: `phoenix-proactive` ("signals, judgment, watch rules, briefs
  and approval-gated actions"), `phoenix-superagent` (autopilot, cost ledger,
  decision reuse, delegation, A2A), `phoenix-scheduler` (durable scheduled jobs,
  at-most-once dispatch, cron tool/plugin, automations engine),
  `phoenix-scheduler-cron` canonical CronSchedule.
- Named surfaces: work crates (bot/company/groupchat/kanban/messages/projects/
  ticket-worker), memory crates (brain/cognition/letta/retrieval/codegraph/
  graph-engine/journal), tool crates (browser/code-mode/unified-exec/…),
  protocols (MCP/A2A/ACP/channels), governance (decisions/hooks/evals),
  observability (OTLP 4318 already in ports line).

## Change

README only (+ llms.txt/llms-full.txt sync): expand Key features, add
"Plugin-first architecture" and "Proactive agents, scheduling and automations"
sections, extend What-is table, add 3 FAQ entries (plugin-first meaning,
unprompted proactive work, extending via MCP/plugins). Preserve all accurate
operator sections. No superlatives; group counts avoided where dir/Cargo
counting differs (memory nesting) — total 90 kept as previously verified.

## Verification

Existing link/path checker over README + llms files = 0 findings; every new
crate name exists (ls-verified today).
