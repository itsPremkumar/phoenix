# Dreaming Completion — Design

> **Point-in-time document (2026-11-29).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Goal:** finish the agent dreaming loop so a dream's proposals can actually change the agent's memory, and make every advertised control real.

**Approach chosen:** approval gate (operator decides when a proposal is applied). Applied writes go through `BlockStore::edit` with `Actor::Operator`, which already snapshots the previous value as a revision — giving rollback for free.

**Amendment (same day, user request):** the loop is now fully automated by default. `DreamSettings.auto_apply` makes accepted proposals apply immediately, while still going through `BlockStore::edit` (revision snapshot, limits and read-only checks). `PHOENIX_DREAM_AUTO_APPLY=0` restores the approval gate. The grounded review pass still filters proposals before they are applied.

**Scope:** all gaps found in the prior audit.

- `decide` writes proposal value into the target memory block (merge, never blind overwrite); records reason and revision.
- `POST /api/letta/dreams/start` spawns a real background dream; accepts optional transcript lines.
- Compaction trigger wired to the agent's compaction point; step counter persisted in SurrealDB.
- `review_before_apply` implemented as a second LLM pass that grounds each proposal in the transcript and stores a citation (`evidence`) with it.
- Dream prompt includes current block values so duplicates/contradictions are visible.
- Dedicated dream model via `DreamSettings.dream_model` (env `PHOENIX_DREAM_MODEL`), falling back to the live model.
- `Revised` decisions accept a replacement value.

**Non-goals:** weight-space dreaming, new vector stores, new model providers, changes to user-modified files (`phoenix-config/src/lib.rs`, `phoenix.toml.example`, `Cargo.lock`).

**Constraints:** preserve existing proposal/run JSON compatibility with `#[serde(default)]` on new fields; never write read-only blocks as agent; respect block character limits.
