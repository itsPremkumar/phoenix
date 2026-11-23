# Original-File Cleanup Plan — Copy → Verify → Move

> **Status:** Proposed
> **Prepared:** 2026-11-23

---

## 1. Short answer to the question

**Right now:** files are *copied* into new crates; originals stay on disk but are **not compiled** (the parent's `pub mod X;` was replaced by `pub use new_crate::X;`).

So there is **no duplication in the compiled binary** — only duplicate **source files on disk**.

**Should we delete the originals?** Yes — but strictly *after* verification, and in a **separate commit**. That is the "move" model:

```
copy → re-export → verify → commit  ✅ (done so far)
then: delete originals → verify → commit  (this plan)
```

Doing the deletion in the same step as the copy would risk breaking the build with no easy rollback point.

---

## 2. Why two phases instead of one `git mv`

| Concern | Why two phases win |
|---|---|
| Safety | If a copied module has a hidden dependency, a one-step move breaks the build with no working commit to return to |
| Reviewability | "Add new crate" and "delete old file" are different concerns — separate commits are easier to audit and revert |
| Re-exports | The `pub use new_crate::X;` line is the *only* thing callers need; the old file is dead weight once verification passes |
| Git history | Git still records the file's history; deletion doesn't erase it |

---

## 3. Exact rule for when an original file may be deleted

An original file/folder can be removed **only if all of these are true**:

1. Its new crate copy is committed and `cargo check -p phoenix-cli --bin phoenix` passed.
2. The parent crate has `pub use <new_crate>::<module>;` (not `pub mod <module>;`) for that module.
3. A repo-wide grep finds **no** `#[path = "..."]`, `include!`, `include_str!`, or `mod <name>;` pointing at the original file path.
4. The original file is **byte-identical** to the copy, or differs only in intentional `crate::` rewrites (already applied in the copy).
5. No code outside the parent references the original file by path.

If any check fails → keep the file and report why.

---

## 4. Cleanup steps per extraction

For each of the ~22 extracted modules:

```
[ ] confirm SC-1..SC-5 above (script: scripts/check-original-cleanup.ps1)
[ ] run `cargo check -p <parent crate>` (fast, warm cache)
[ ] delete original file/folder with `git rm`
[ ] run full `cargo check -p phoenix-cli --bin phoenix`
[ ] commit as "chore: remove superseded originals for <module>"
```

---

## 5. Automation to prevent future confusion

1. **`scripts/check-original-cleanup.ps1`** — for every registered extraction, verify the 5 conditions and print a safe-to-delete list. Never deletes automatically; it only reports.
2. **CI guard** — a check that fails if a parent crate declares both `pub mod X;` and re-exports `X` from a new crate (that would mean the old file is still compiled → real duplication).
3. **README in each new crate** — one line: "Original module removed in commit <hash>; `crate::X` re-export preserved by parent."
4. **Deprecation comment** in each parent's `pub use` line: `// original <path> removed; this re-export is the only path`.

---

## 6. What NOT to delete

- **Originals of the 3 skipped/deleted extractions** (`swiftide-transformers`, `phoenix-selfheal`, memory crates) — those were never extracted, so their originals are live and must stay.
- **Files that are still declared** with `pub mod` in a parent (that means they are still compiled).
- **Test fixtures, seed files, docs, and config files** — out of scope.
- **Any file where the new copy differs semantically** from the original (e.g. the MCP trait bridge) — keep until a behavior-equivalence test exists.

---

## 7. Risk register

| Risk | Mitigation |
|---|---|
| Delete a still-referenced file | condition 3 grep + per-parent cargo check |
| Hidden `#[path]` include | grep covers it; CI guard catches reintroduction |
| Behavior difference between copy and original | condition 4 hash/intent check; keep MCP-style bridges |
| Accidental mass deletion | one module per commit; `git rm` (revertible) |

---

## 8. Success criteria

1. Zero duplicate `.rs` files on disk for extracted modules.
2. `cargo check -p phoenix-cli --bin phoenix` green after each deletion commit.
3. All historical import paths still work through re-exports.
4. `scripts/check-original-cleanup.ps1` reports "no superseded originals remain".
5. No feature, endpoint, type, or test removed.
