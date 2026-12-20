# Skills and MCP Capability Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the four smallest real gaps in Phoenix's runtime capability layer: activation tags are scored, skill bodies respect their context budget, MCP grants guard dispatch (not just listing), and a nested `auto_activate` is honored.

**Architecture:** All four gaps live in the existing plugin crates (`phoenix-skills`, `phoenix-mcp`, `phoenix-tools`). Each task extends the established owner instead of adding a new mechanism: `score_skill` gains its documented tag rule, the skill tool enforces the already-parsed `max_context_tokens`, `McpGrants::call_granted` is consulted at dispatch, and the frontmatter parser stops discarding the nested `auto_activate` note. No new registry, no new interpreter, no host feature branch.

**Tech Stack:** Rust 2021 (MSRV 1.87), `phoenix-skills`, `phoenix-mcp`, `phoenix-tools`, `serde_json`, existing inline test modules.

**Spec:** `.superpowers/sdd/dynamic-coding-runtime/workstream-c-findings.md` (repo survey, 2026-12-20).

## Global Constraints

- Phoenix uses one external SurrealDB server; never add embedded storage features.
- No `#[allow]`/`#![allow]`/`#[expect]`/lint overrides, no `unsafe`, no `unwrap`/`expect`/`panic!` in production code; tests follow each crate's existing conventions.
- Never weaken or delete tests.
- One source of truth: the skill frontmatter and the MCP grant policy stay authoritative; no hardcoded duplicate in Rust.
- Cargo gates: `$env:CARGO_TARGET_DIR='C:\phx-t'` and `-j 1`.
- New Cargo gate matrix (AGENTS.md, 2026-12-20): `$env:CARGO_BUILD_WARNINGS='deny'` for `cargo check --workspace --all-targets --locked`; Clippy `-D warnings`; the PowerShell rustdoc gate with `--locked`; `cargo check -p phoenix-cli --no-default-features --locked`.
- The workspace gates are red on pre-existing `phoenix-storage-*` compile errors at HEAD; report exit codes, never hide them. `rustdoc.exe` is missing on this host: record the doc gate as unverified.
- Stage and commit only each task's files.

## Review Focus

1. A skill body still exceeding `max_context_tokens` after the change, or being truncated mid-multibyte-character - Task 2.
2. An MCP tool call that is listed as denied but still dispatches (or the reverse) - Task 3.
3. A tag that matches inside another word and scores spuriously - Task 1.
4. `auto_activate` parsed from the wrong nesting level and silently toggling behavior - Task 4.
5. A change that alters behavior when the new setting is absent or default - all tasks.

---

### Task 1: Score activation tags

**Files:**
- Modify: `crates/plugins/tools/phoenix-skills/src/scoring.rs` (`score_skill`, lines 94-217)
- Test: `#[cfg(test)] mod tests` in `scoring.rs`

**Interfaces:**
- Consumes: `ActivationCriteria.tags: Vec<String>` (`crates/plugins/tools/phoenix-skills/src/activation.rs:26-38`).
- Produces: no new public item. Rule: each tag that appears as a whole word in the query adds the same weight as a keyword (10), after the veto and before the fallback; tags never trigger the veto.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_tag_scores_like_a_keyword() {
    let criteria = ActivationCriteria {
        tags: vec!["deploy".into()],
        ..ActivationCriteria::default()
    };
    let skill = skill_with(criteria);
    let scored = score_skill(&skill, "how do I deploy this", ActivationStrategy::NameAndDescription);
    let without_tag = score_skill(&skill, "how do I ship this", ActivationStrategy::NameAndDescription);
    assert!(scored.score > without_tag.score);
}

#[test]
fn a_tag_inside_another_word_does_not_score() {
    let criteria = ActivationCriteria {
        tags: vec!["deploy".into()],
        ..ActivationCriteria::default()
    };
    let skill = skill_with(criteria);
    let scored = score_skill(&skill, "redeployment notes", ActivationStrategy::NameAndDescription);
    assert_eq!(scored.score, 0);
}
```

Adapt `skill_with` to the module's existing test helper (or build the `Skill` literal the way the current tests do).

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-skills a_tag -j 1`
Expected: FAIL - tags are never read.

- [ ] **Step 3: Implement**

In `score_skill`, after the keyword loop, iterate `criteria.tags` and reuse the same whole-word matcher used for keywords (do not write a second matcher); add the keyword weight per match.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-skills -j 1`
Expected: PASS (47 existing + 2 new).

- [ ] **Step 5: Commit (only if this run is authorized to commit)**

```bash
git add crates/plugins/tools/phoenix-skills/src/scoring.rs
git commit -m "feat(skills): score activation tags"
```

---

### Task 2: Enforce the skill context budget

**Files:**
- Modify: `crates/plugins/tools/phoenix-tools/src/lib.rs` (the `skill` tool body injection, lines 3349-3366)
- Test: `#[cfg(test)] mod tests` in `phoenix-tools/src/lib.rs` (around the existing skill tests at 9054, 9248)

**Interfaces:**
- Consumes: `Skill.max_context_tokens` (validated in `crates/plugins/tools/phoenix-skills/src/activation.rs:184-203`) and `Skill::exposed_body()`.
- Produces: `fn bounded_skill_body(body: &str, max_tokens: Option<usize>) -> std::borrow::Cow<'_, str>` (private): when a budget is set, cut at a char boundary at or below `max_tokens * 4` bytes and append `"\n..."`; otherwise return the body unchanged.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_skill_body_is_cut_at_its_context_budget() {
    let body = "x".repeat(100);
    let bounded = bounded_skill_body(&body, Some(10));
    assert!(bounded.len() <= 10 * 4 + 4);
    assert!(bounded.ends_with("..."));
}

#[test]
fn a_skill_body_without_a_budget_is_unchanged() {
    let body = "short body";
    assert_eq!(bounded_skill_body(body, None), body);
}

#[test]
fn the_cut_respects_multibyte_characters() {
    let body = "é".repeat(100);
    let bounded = bounded_skill_body(&body, Some(3));
    assert!(std::str::from_utf8(bounded.as_bytes()).is_ok());
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-tools --features code-mode a_skill_body -j 1`
Expected: FAIL to compile - `bounded_skill_body` does not exist.

- [ ] **Step 3: Implement**

Write `bounded_skill_body` using `char_indices` to find the last boundary at or below the byte cap (never slice mid-character), and call it where the `skill` tool returns `skill.exposed_body()`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-tools --features code-mode skill -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/tools/phoenix-tools/src/lib.rs
git commit -m "feat(tools): bound skill bodies by their context budget"
```

---

### Task 3: MCP grants guard dispatch

**Files:**
- Modify: `crates/plugins/tools/phoenix-tools/src/lib.rs` (MCP dispatch, lines 2847-2850 and the grant read at 1999-2033)
- Modify: `crates/plugins/tools/phoenix-mcp/src/grants.rs` (only if a lookup helper is missing)
- Test: `#[cfg(test)] mod tests` in `phoenix-tools/src/lib.rs`

**Interfaces:**
- Consumes: `McpGrants::call_granted(server, tool) -> Result<(), McpError>` (`crates/plugins/tools/phoenix-mcp/src/grants.rs:16-138`).
- Produces: dispatch refuses a `mcp.<server>.<tool>` call that the configured grants deny, with the same error text the grants module produces. When no grants are configured, behavior is unchanged.

- [ ] **Step 1: Write the failing test**

Build a `ToolRegistry` with an MCP grants policy that denies server `blocked` (reuse the module's existing MCP test fixture around lines 8122-8138), then invoke `mcp.blocked.<tool>` and assert the output is an error containing the grants refusal; invoke an allowed server's tool and assert it is not refused.

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-tools --features code-mode mcp_grants -j 1`
Expected: FAIL - the denied call dispatches.

- [ ] **Step 3: Implement**

At the MCP dispatch arm, parse the server from the tool name and consult the configured grants before invoking. Do not duplicate the grant policy: call the existing `call_granted`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-tools --features code-mode mcp -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/tools/phoenix-tools/src/lib.rs crates/plugins/tools/phoenix-mcp/src/grants.rs
git commit -m "feat(mcp): enforce grants at dispatch"
```

---

### Task 4: Honor a nested `auto_activate`

**Files:**
- Modify: `crates/plugins/tools/phoenix-skills/src/lib.rs` (manifest parse, lines 283-376)
- Modify: `crates/plugins/tools/phoenix-skills/src/activation.rs` (`parse_activation_block`, lines 230-317)
- Test: `#[cfg(test)] mod tests` in `lib.rs`

**Interfaces:**
- Consumes: the existing `ActivationCriteria` parser and its note for the nested key (`activation.rs:304-308`).
- Produces: `activation.auto_activate: Option<bool>` (or the equivalent field the parser already returns) applied to `Skill.auto_activate` when the top-level key is absent; a top-level `auto_activate` still wins.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn a_nested_auto_activate_is_honored() {
    let skill = parse_skill(
        "---\nname: nested\ndescription: d\nactivation:\n  auto_activate: false\n---\nbody\n",
    );
    assert!(!skill.auto_activate);
}

#[test]
fn a_top_level_auto_activate_wins() {
    let skill = parse_skill(
        "---\nname: both\ndescription: d\nauto_activate: true\nactivation:\n  auto_activate: false\n---\nbody\n",
    );
    assert!(skill.auto_activate);
}
```

Adapt `parse_skill` to the module's existing parsing helper.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-skills auto_activate -j 1`
Expected: FAIL - the nested key is discarded.

- [ ] **Step 3: Implement**

Keep the nested note instead of discarding it, apply it only when the top-level key is absent, and update the parser docs.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-skills -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/tools/phoenix-skills/src/lib.rs crates/plugins/tools/phoenix-skills/src/activation.rs
git commit -m "fix(skills): honor nested auto_activate"
```

---

## Follow-on (not this plan)

The larger C findings - activation driving the prompt index (`render_activated_index` has no production caller), MCP tool specs frozen at startup, ACP session MCP servers discarded - are design changes needing their own plan.

## Final Verification

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
cargo test -p phoenix-skills -j 1
cargo test -p phoenix-mcp -j 1
cargo test -p phoenix-tools --features code-mode -j 1
$env:CARGO_BUILD_WARNINGS='deny'
cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS='-D warnings'
cargo doc --workspace --no-deps --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
```

Workspace gates are currently red on pre-existing `phoenix-storage-*` errors: record exact exit codes. The doc gate is unverified while `rustdoc.exe` is missing.
