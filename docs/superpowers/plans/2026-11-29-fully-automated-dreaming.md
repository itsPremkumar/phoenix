# Fully Automated Dreaming Implementation Plan

> **Point-in-time document (2026-11-29).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** make the dream loop hands-off: trigger → LLM dream → grounded review → apply to memory, with no human decision required.

**Architecture:** `DreamSettings.auto_apply` controls whether `perform_dream` calls the existing `DreamStore::decide(Applied)` path immediately after storing each accepted proposal. Applying still goes through `BlockStore::edit` as `Actor::Operator`, so the previous block value is saved as a revision and remains reversible.

**Tech Stack:** Rust, existing Letta dream store and agent loop.

**Spec:** `docs/superpowers/specs/2026-11-29-dreaming-completion-design.md` (this plan extends it; the earlier approval-gate decision is overridden by the user's explicit request for full automation).

## Global Constraints

- Do not modify `Cargo.lock`, `crates/kernel/phoenix-config/src/lib.rs`, `phoenix.toml.example`, or other pre-existing user-modified files.
- Manual `decide` (API/CLI) must keep working for rejected/revised proposals.
- `review_before_apply` still filters what is applied; auto-apply does not bypass grounding.
- Restore the two temporary verification patches before committing.

## Review Focus

- A rejected proposal must never be applied.
- An apply failure must not leave the run falsely marked as fully applied.
- Duplicate lessons must not be written twice (existing `merge_lesson` guard).
- Read-only blocks and character limits must still be enforced by `BlockStore::edit`.
- Turning `auto_apply` off must restore the approval-gate behavior.

---

### Task 1: `auto_apply` setting

**Files:** `crates/plugins/memory/phoenix-memory-letta/src/letta/dreaming.rs`, `crates/plugins/memory/phoenix-memory-letta/src/letta/mod.rs`

- [ ] **Step 1:** Add `pub auto_apply: bool` to `DreamSettings` with `#[serde(default = "default_true")]`; default from env `PHOENIX_DREAM_AUTO_APPLY` (`0|false|no|off` disables).
- [ ] **Step 2:** Set it in `settings_from_config`; add unit tests for the env parsing helper.
- [ ] **Step 3:** `cargo check -p phoenix-memory-letta`; commit.

### Task 2: Apply accepted proposals in the agent

**Files:** `crates/plugins/agents/phoenix-agent/src/lib.rs`

- [ ] **Step 1:** In `perform_dream`, capture the stored proposals; when `settings.auto_apply`, call `decide(..., ProposalState::Applied)` for each and count successes.
- [ ] **Step 2:** Set the run state to `Applied` with summary `N proposals applied` when all succeeded; use `Failed` with a clear reason if any apply failed; keep `Proposed` when `auto_apply` is off.
- [ ] **Step 3:** `cargo check -p phoenix-agent`; commit.

### Task 3: Docs and final verification

- [ ] **Step 1:** Update `docs/AI_AGENT_DREAMING_RESEARCH.md` and the design doc to state the loop is now fully automated by default.
- [ ] **Step 2:** Run `cargo check` on affected crates and the relevant unit tests.
- [ ] **Step 3:** Restore backed-up user files byte-for-byte, verify hashes, and commit only plan-owned files.
