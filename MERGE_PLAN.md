# Merge Plan: Worktree and Branch Code into Main

## Current State

- **Main branch** is at commit `0ab94832` ("Merge verification crates fixes into main")
- **Uncommitted worktree modifications** exist in `codex/f03-trigger-pagination` (at `C:\phx-f03-pages`)
- **Other worktrees/branches** identified in the repository

## Branches/Worktrees with Unmerged Work

### 1. `codex/merge-worktree-code` (at `ad3acc08`)
- Contains 1 commit: "docs: record integrated worktree verification status"
- Adds: `PHOENIX_AGENT_HANDOFF.md` and `PHOENIX_DEVELOPMENT_PROGRESS.md`
- Type: Documentation only

### 2. `codex/strict-prepush-verification` (5 commits ahead of main)
- Verification crate fixes, integrity baseline updates
- May have compiler warning fixes and baseline updates

### 3. `codex/f03-trigger-pagination` (same commit as main, but with uncommitted modifications)
- Working tree has modifications to 9 files across:
  - `crates/hosts/phoenix-api-execution/src/execution/workflow_approvals.rs`
  - `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
  - `crates/hosts/phoenix-api/tests/workflow_approval_integration.rs`
  - `crates/platform/storage/phoenix-storage-contracts/src/contracts/mod.rs`
  - `crates/platform/storage/phoenix-storage-contracts/src/contracts/workflow_repository.rs`
  - `crates/platform/storage/phoenix-storage-facade/src/compat/store/automation.rs`
  - `crates/platform/storage/phoenix-storage-work-repos/src/repositories/workflow_repository.rs`
  - `crates/plugins/proactive/phoenix-proactive/src/board_signals/dependencies.rs`
  - `crates/plugins/proactive/phoenix-proactive/src/board_signals/risk.rs`
  - `crates/plugins/proactive/phoenix-proactive/src/brief_project.rs`

### 4. Various feature/merge branches
- `merge/agent-memory*`, `merge/alpha-frontend*`, `merge/harness2*`, `merge/hermes*`, `merge/ironclaw*`, etc.
- `feature/*` branches for agent-memory, surrealdb, proactive, etc.

## Approaches

### Approach A: Merge `codex/merge-worktree-code` only
- Safe: only documentation changes
- Minimal risk
- Immediate merge possible

### Approach B: Merge `codex/strict-prepush-verification` 
- Contains verification crate fixes
- May improve compilation warnings
- Medium risk: changes baseline and dependencies

### Approach C: Merge all branches systematically
- Comprehensive but risky
- Would need conflict resolution
- Could break main branch

### Approach D: Ask user which specific branches/worktrees to merge
- Safest approach
- User knows their intent

### Approach E: Merge only the documentation from `codex/merge-worktree-code`
- Minimal change
- No code risk

## Recommendation

Given the Guardrails policy (no unverified changes, no breaking main), **Approach D** is recommended. Please specify:

1. Which worktrees/branches to merge into main
2. Any merge order preferences
3. Whether to handle the uncommitted worktree modifications in `codex/f03-trigger-pagination`

Or if you'd like me to proceed with a specific approach (A, B, C), please let me know.
