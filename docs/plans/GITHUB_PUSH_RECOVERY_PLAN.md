# GitHub Push Recovery and Safe Delivery Plan

## Purpose

This document records a safe, evidence-driven process for getting the committed Phoenix changes onto GitHub. It covers the current pre-push failure, how to diagnose later failures, and how to verify the remote result. The plan keeps the repository's required verification intact.

## Current evidence

The latest local branch inspection found `main` at `bde77463399f087ebe49f9bbaf73d73f27648e49`. At the last fetch, local `main` was 294 commits ahead of `origin/main`. Fetch the remote again immediately before delivery because that relationship can change.

Two corrective commits are already present on local `main`.

| Commit | Change | Evidence |
| --- | --- | --- |
| `ae967f83` | Moved a provider helper import into its test module | Focused provider workspace check passed with warnings denied. Rust formatting and `git diff --check` passed. |
| `bde77463` | Loaded the PowerShell Utility module from the active PowerShell host | PowerShell contracts passed 21 of 21 tests. PowerShell static analysis reported zero new findings across 101 files. |

The latest full push-hook attempt completed its frontend, PowerShell, SurrealQL, documentation, security, integrity, formatting, and other listed checks. Its only failing step was `changed-scope-rust`, which ran `cargo check --workspace --all-targets --locked -j 1` and reached the gate's 60-minute timeout. The log did not report a Rust compiler diagnostic. That run therefore failed verification and did not push.

At the time this plan was first drafted, the same workspace check was being run manually against the gate's worktree and target directory. It later exited with code 101 while compiling the `phoenix-cli` test target. The compiler reported that `tests/support/runtime_config_fixtures.rs` could not be found. Both `phoenix-cli` and `phoenix-config` test modules include that shared fixture, while the fixture existed only as an untracked local file. The file contains synthetic TOML inputs and an `example.invalid` URL. It is not ignored by Git and contains no live configuration. The next corrective change is to track this required fixture and verify the exact workspace command again.

The manual run is diagnostic and cache-warming work. It does not replace the hook run. After the missing fixture is committed, rerun the same check on the new revision and record its final exit code before the push retry.

## Delivery decision

Use the normal `git push origin main` path only after the exact Rust check finishes successfully and the full pre-push hook passes. If the repository reports that `main` is protected, push the verified commits to the authorized working branch and keep its pull request targeting `main` synchronized.

Do not force-push, skip hooks, disable Lefthook, weaken a check, change compiler lint policy, use nightly-only flags, or treat a timeout as a pass. Do not stage unrelated scratch files or local reports.

## Phase 1 — Freeze and inspect the delivery state

Run these checks from the repository root immediately before changing or publishing anything.

```powershell
git status --short
git branch --show-current
git rev-parse HEAD
git fetch origin main
git rev-list --left-right --count origin/main...HEAD
git log --oneline --decorate -10
```

Confirm the active branch, the local and remote relationship, and the exact commits in scope. Preserve every pre-existing local file. Keep all untracked scratch reports and generated scan output out of the index. If `origin/main` has commits missing locally, or the histories have diverged, stop before pushing and integrate the remote history through a reviewed merge or the repository's approved pull-request process. Never resolve divergence with a force push.

The baseline worktree contains unrelated untracked scratch reports and generated scan output. Leave those files in place and stage only explicit reviewed paths.

Before a retry, confirm no previous Cargo process is still active. Phoenix serializes Cargo work and uses `-j 1` with a short, space-free target directory.

## Phase 2 — Finish the blocking Rust verification

After tracking the shared fixture, rerun the manual workspace check to its real exit status. Use the same revision, target directory, warning policy, and command as the failed pre-push step.

```powershell
if (-not $env:PHOENIX_TARGET_DIR) {
    throw 'Set PHOENIX_TARGET_DIR to the configured short, space-free target directory.'
}
$env:CARGO_TARGET_DIR = $env:PHOENIX_TARGET_DIR
$env:CARGO_BUILD_JOBS = '1'
$env:CARGO_BUILD_WARNINGS = 'deny'
cargo check --workspace --all-targets --locked -j 1
$cargoCheckExitCode = $LASTEXITCODE
if ($cargoCheckExitCode -ne 0) {
    throw "Workspace check failed with exit code $cargoCheckExitCode."
}
```

Set `PHOENIX_TARGET_DIR` to the same short, space-free path the pre-push gate selects. Do not switch wrappers, profiles, feature sets, target triples, or incremental settings during this recovery run. Cargo stores reusable build outputs under its target directory, so the identical gate command can use artifacts completed by this pass. See the [Cargo build cache documentation](https://doc.rust-lang.org/cargo/reference/build-cache.html).

If the command reports a compiler or Clippy diagnostic, capture the complete diagnostic, trace it to the source cause, fix it, and rerun the affected required gate. Do not suppress the diagnostic or edit assertions to obtain a green result.

If another run times out without diagnostics, do not increase the timeout as a substitute for diagnosis. Use the gate log to identify the exact command and elapsed time. Run the same full all-target check with Cargo timing output as a separate diagnostic pass when needed. Cargo's `--timings` report identifies compilation-unit duration and dependency bottlenecks. It is diagnostic evidence and does not replace the normal gate. See [Cargo build timing reports](https://doc.rust-lang.org/cargo/reference/timings.html).

## Phase 3 — Rerun the complete push gate

After the manual check exits successfully, verify there are no active Cargo processes, then run the ordinary push command.

```powershell
git status --short
git diff --check
git push origin main
```

Do not add `--no-verify`, set `LEFTHOOK=0`, skip a hook, or substitute a partial gate. The full hook must pass on the exact committed revision. Record every command's exit code and the test counts shown by its output.

If any hook step fails, use its log to isolate the failing check. Fix the cause at its source, rerun that check and the applicable full gate, commit the verified fix, then retry the normal push. Keep Cargo commands serialized and quiescent before a push attempt.

## Phase 4 — Commit only reviewed changes

For any source or documentation fix needed during recovery, inspect the complete diff and stage explicit paths only.

```powershell
git status --short
git diff --check
git diff -- <reviewed-paths>
git add -- <reviewed-paths>
git diff --cached --check
git diff --cached --stat
git diff --cached
git commit -m "<specific verified change>"
```

Never stage the whole working tree while unrelated untracked reports or scratch files exist. Do not include credentials, secrets, operator configuration, machine-specific paths, generated output, or private data. A commit is ready for delivery only after its applicable checks pass.

## Phase 5 — Verify GitHub received the full commit

After `git push` returns exit code zero, compare the remote branch SHA with local `HEAD`.

```powershell
git rev-parse HEAD
git ls-remote origin refs/heads/main
git status -sb
```

The SHA returned by `git ls-remote` for `refs/heads/main` must equal local `HEAD` when direct delivery to `main` is permitted. If branch protection requires a pull request, verify the pushed working branch SHA and the PR target instead. Report the exact pushed SHA, destination branch or PR, verification commands and exit codes, test counts, and any outstanding external prerequisite.

## Parallel verification assessment

Phoenix's current local pre-commit hook runs Biome and Oxlint only for staged frontend TypeScript files. The pre-push hook runs the broader frontend, PowerShell, SurrealQL, documentation, integrity, dependency, and Rust checks. Moving the entire pre-push suite to pre-commit would still leave the all-target Rust command at the same duration and timeout boundary, while making every commit wait for the slowest check. Keep lightweight, staged-file checks at pre-commit and the complete publication gate at pre-push.

Cargo's stable `-j N` controls how many compiler processes Cargo runs in parallel. Phoenix's required Rust commands use `-j 1`, and its integration rules serialize Cargo commands. Changing the job count is outside this recovery plan. The [Cargo configuration reference](https://doc.rust-lang.org/cargo/reference/config.html) documents the job limit.

Rust's experimental parallel compiler frontend uses nightly-only `-Zthreads=N`. Phoenix pins a stable toolchain and prohibits `-Z` flags, so enabling that feature is not an eligible production fix. The [Cargo build-performance guide](https://doc.rust-lang.org/cargo/guide/build-performance.html#enable-the-experimental-parallel-frontend) documents the experiment and its toolchain requirement.

Separate GitHub Actions jobs can run concurrently when runners are available. This can reduce aggregate CI wall time for independent Rust and frontend jobs, but it does not shorten the local Rust command that currently times out. Keep the full local pre-push requirement until the repository owners approve and verify a different delivery architecture. See [GitHub Actions job variations and parallelism](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/run-job-variations).

## Stop conditions

Stop before pushing if any of these conditions apply.

- The current branch or commit scope is uncertain.
- The remote branch advanced or diverged and has not been integrated safely.
- The staged diff contains unrelated, generated, secret, operator, or scratch content.
- A required gate has a nonzero exit code or timed out.
- Credentials or branch protection reject delivery.

For a remote, credential, or protection blocker, report the exact error and the remaining action. Do not bypass the protection or claim delivery before remote verification.

## Completion record

Update the [Phoenix agent handoff](./PHOENIX_AGENT_HANDOFF.md) after delivery with the actual pushed SHA, destination, commands and exit codes, test counts, and unresolved checks. The handoff must describe observed results. A command that was not run is not a pass.
