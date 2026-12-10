# Complete Dreaming Feature Implementation Plan

> **Point-in-time document (2026-11-29).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** close the agent dreaming loop and make all dream controls functional.

**Architecture:** proposal application lives in `DreamStore` (Letta layer) so API, CLI and agent share one apply path; the LLM dream orchestration lives in `AgentRunner` so the API can reuse it through `run_manual_dream`; a second-pass reviewer grounds proposals in transcript evidence before they are stored.

**Tech Stack:** Rust, SurrealDB via existing `LettaStore` engine, tokio, axum.

**Spec:** `docs/superpowers/specs/2026-11-29-dreaming-completion-design.md`

## Global Constraints

- Do not modify `Cargo.lock`, `crates/kernel/phoenix-config/src/lib.rs`, or `phoenix.toml.example` (pre-existing user changes).
- New proposal fields must be `#[serde(default)]` so stored rows stay readable.
- Apply writes use `Actor::Operator` and `BlockStore::edit` (revision + limit + read-only checks).
- Commit only files created/modified by this plan.

## Review Focus

- Applying to a missing block must error, not create a new block silently.
- Applying the same lesson twice must not duplicate text.
- A block at its character limit must reject the write with a clear error.
- A proposal without transcript evidence must be dropped when review is enabled.
- A rejected proposal must never touch memory.

---

### Task 1: DreamStore apply, evidence, persisted counter

**Files:** Modify `crates/plugins/memory/phoenix-memory-letta/src/letta/schema.rs`, `crates/plugins/memory/phoenix-memory-letta/src/letta/dreaming.rs`, `crates/plugins/memory/phoenix-memory-letta/src/letta/mod.rs`

**Interfaces:**
- Produces: `DreamProposal.evidence`, `DreamSettings.dream_model`, `DreamStore::propose_with_evidence`, `DreamStore::apply_proposal`, `DreamStore::revise`, `DreamStore::record_step`, `DreamStore::counter`, `DreamStore::reset_counter`, `DreamCounter::from_steps`.

- [ ] **Step 1:** Add `DREAM_STATE_TABLE` constant to `schema.rs`.
- [ ] **Step 2:** Add `dream_model` and `evidence`/`reviewed` fields with defaults; add `DreamCounter::from_steps` and `steps()`.
- [ ] **Step 3:** Implement `propose_with_evidence` (keep `propose` as wrapper), `apply_proposal`, `revise`, `decide` (apply on `Applied`), and persisted counter methods.
- [ ] **Step 4:** Unit-test pure helpers (merge value, counter conversion).
- [ ] **Step 5:** `cargo check -p phoenix-memory-letta`; commit.

### Task 2: Grounded dream prompts and review parsing

**Files:** Modify `crates/plugins/agents/phoenix-agent/src/letta.rs`

**Interfaces:**
- Produces: `build_dream_prompt` (now includes block values), `DREAM_REVIEW_SYSTEM_PROMPT`, `build_review_prompt`, `parse_review`, `ReviewVerdict`.

- [ ] **Step 1:** Change `build_dream_prompt` to include truncated current block values.
- [ ] **Step 2:** Add review prompt + parser that yields `(label, accept, evidence)`; test both.
- [ ] **Step 3:** `cargo test -p phoenix-agent letta::tests`; commit.

### Task 3: Wire agent loop (steps, compaction, review, model)

**Files:** Modify `crates/plugins/agents/phoenix-agent/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 and 2 interfaces.
- Produces: `AgentRunner::run_manual_dream` (public), `perform_dream`, `maybe_dream(history, trigger)`.

- [ ] **Step 1:** Make `maybe_dream` async, use persisted counter, accept trigger, spawn `perform_dream`.
- [ ] **Step 2:** Extract `perform_dream` with second-pass review and dedicated model; pass evidence to `propose_with_evidence`.
- [ ] **Step 3:** Add `run_manual_dream` for API use.
- [ ] **Step 4:** Call compaction dream at the compaction site; update step-trigger call site to await.
- [ ] **Step 5:** `cargo check -p phoenix-agent`; commit.

### Task 4: API and CLI execute/apply

**Files:** Modify `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`, `crates/hosts/phoenix-cli/src/cognitive/letta.rs`

- [ ] **Step 1:** `start_dream` spawns `run_manual_dream`; add optional `transcript` to `DreamRequest`.
- [ ] **Step 2:** `decide_proposal` accepts `revised_value`, calls `revise` when `Revised`.
- [ ] **Step 3:** Update CLI decide to pass revised value; commit.

### Task 5: Verify and document

- [ ] **Step 1:** `cargo check` on all touched crates; run relevant unit tests.
- [ ] **Step 2:** Update `docs/AI_AGENT_DREAMING_RESEARCH.md` status table.
- [ ] **Step 3:** Commit only plan-owned files.
