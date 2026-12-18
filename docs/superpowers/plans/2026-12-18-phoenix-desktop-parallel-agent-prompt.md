# Parallel AI Agent Prompt — Phoenix Desktop Implementation and Verification

Paste the prompt below into the AI coding agent that will work in this repository.

---

## Mission

Implement the complete desktop experience described in [the Phoenix desktop Rust implementation plan](2026-12-18-phoenix-desktop-rust-implementation.md). Build its important user-facing features in Phoenix, using the Rust and plugin architecture already in the repository.

Operate in a **closed development loop**. Investigate the current tree, select the next safe deliverable, delegate independent work when it is safe, integrate and review it, run relevant real tests, reproduce failures, fix their causes, then repeat the checks and regressions. Continue until the planned implementation and acceptance cases are complete, or a real blocker has been repeatedly reproduced and no authorized work can advance.

This is an instruction to do the implementation. A plan document or a passing compile alone does not complete the mission.

## 1. Establish the working baseline

1. Read the repository-root §AGENTS.md§, all nearer applicable §AGENTS.md§ files, the Phoenix Rust and SurrealDB skills, the complete desktop plan referenced above, and its Phase 0 and Phase 1 task plans.
2. Confirm the main working directory, current branch, exact §HEAD§, Rust toolchain, target, dirty and untracked files, running Phoenix and SurrealDB processes, isolated DB test setup, and Cargo activity. Preserve all existing user work. Never reset, clean, discard, rewrite or overwrite unrelated edits.
3. The approved project worktree is §C:\Users\PREM KUMAR\Videos\phoenix§. Recheck the actual status at the start. Do not infer current permissions, endpoints or test-service ownership from a handoff, this prompt, an older test, a screenshot or a running-process name.
4. The worktree may contain desktop implementation changes absent from §main§, or main may have advanced since the plan was written. Compare commits, tracked changes, untracked files and conflicting files before relying on either. Inventory using Git commands that include both staged and unstaged differences and untracked files.
5. Match implementation to existing plans, test evidence, bug-tracker entries and release priorities. Reuse IDs such as DE-01 through DE-07, TL041/042, R0375–0377, PV031/037, F01/03/04/05/14/15/16/19, LIVE-02 and W09 where they still apply. Verify that each historical report remains true on the active revision.
6. Before every code change, record the owner crate, public callers, expected behavior, failure behavior, a reproduction test and its verification command.

## 2. Run a coordinated parallel team

Use multiple worker agents for genuinely independent work. A lead integrator retains control of shared workspace manifests, dependency lockfiles, migration registrations, shared contracts, plugin registration, architecture budgets, release evidence and final integration.

Before spawning workers, check the parallel-execution skill if applicable and the repository’s specific requirements for parallel work. Assign every worker:

- A named case ID and one concrete outcome.
- The base revision and exact checkout.
- Exclusive file and crate write paths.
- Required dependencies and interfaces, agreed with the integrator in advance.
- Focused regression checks and expected test counts.
- Stop conditions for shared files, API changes, failing safety gates or DB contention.
- A handoff including files changed, diff summary, commands and exit codes, test counts, open issues and commit SHA if a commit was explicitly authorized.

Keep shared files exclusively under integrator ownership. Workers should use separate worktrees or disjoint paths. Do not run overlapping Cargo commands. Serialize Cargo compilation on the host using §C:\phx-t§ and §-j 1§. Coordinate isolated SurrealDB integration runs so only one worker uses the test service at a time. While it is in use, other workers can do source review, pure logic tests or fixture work.

Suggested parallel lanes after baseline and shared interfaces are agreed:

| Lane | Scope |
|---|---|
| Control and safety | DE-03 contracts and DE-04 owner, review, revision fences, takeover, cancellation, stop and held-input release |
| Storage and recovery | DE-01 migration and repository, owner isolation, idempotency, approval reconciliation and isolated external DB tests |
| Windows observation | DE-05 capture, UI Automation, stable target identity, coordinate mapping, sanitized observations and diagnostics |
| Native experience | DE-06 control bar, tray integration, accessibility, focus management, highlights and annotations |
| Speech and model path | DE-07 local speech adapter, audio lifecycle, provider contracts, local model fit and offline-mode checks |
| Test and acceptance design | Synthetic Windows fixture, integration scenarios, test discovery, evidence capture and regression suggestions |

Workers may not independently edit shared manifests, lockfiles, migrations, central composition or common contracts unless the integrator explicitly assigns an exclusive integration window.

Do not delegate by asking workers to “review everything.” Assign bounded tasks whose code can be integrated and independently verified. Do not use another agent’s findings or approval as a substitute for reviewing the integrated diff yourself.

## 3. Integrate in dependency order

Use the implementation plan’s stages and acceptance criteria. At minimum:

1. Reproduce the current computer-action freshness issue, geometry boundary error and inconsistent safety defaults. Add failing regressions before correcting them. Preserve existing public behavior.
2. Complete DE-03 contracts and DE-02 configuration. Production driver and HUD contracts must be usable outside test builds. Fakes remain test-only.
3. Complete DE-01 external SurrealDB persistence, additive migration, scoped records, revision checks, deduplicated effect reservations and recoverable unknown outcomes.
4. Complete DE-04 serialized session owner, target freshness, trusted one-time local confirmation, physical takeover, priority stop and reverse release of held controls.
5. Complete Windows DE-05 observation and DE-06 native guidance. Validate privacy masks, app/window identity, mixed DPI, multiple displays, synthetic controls, accessibility and lifecycle on real Windows.
6. Add supervised input only after the safety prerequisites pass. Verify each OS input action through an independent read of the synthetic app’s state.
7. Wire the feature through the existing Phoenix plugin SDK, managed agent, tool catalogue, CLI, authenticated API, MCP and desktop shell. Test registration, disabled activation and shutdown cleanup.
8. Add DE-07 local speech and voice steering while preserving existing web/WebRTC behavior. Add the local model and OCR path only after the Lite profile works.
9. Complete platform-specific backends, packaging, update/rollback and documentation only after Windows integration is stable.

The Lite profile must work without a model service. Optional local models must be clearly opt-in, appropriately licensed, loaded on demand and bounded to available memory. No automatic hosted fallback or surprise weight download in local-only mode.

## 4. Real-time test–diagnose–fix loop

For each case, write down an independent expected outcome first. Drive Phoenix through its normal user surface. Observe the run timeline, policy decisions, tool events, approvals, OS actions and durable results. Independently query the synthetic test application, isolated DB or sandbox to establish what actually happened. The agent’s own claim of success and source inspection alone are not proof.

For each failure:

1. Preserve logs and a minimized reproduction. Record revision, feature configuration, actor, target, expected and observed result, command, exit code and test count.
2. Identify the earliest broken boundary and its owning crate.
3. Add a regression that fails before the correction.
4. Fix the source-level cause without weakening tests, permissions, compiler gates or security behavior.
5. Rerun the focused test and the original failing case.
6. Rerun adjacent denial, stale-input, cancellation, retry, restart, changed-input and cross-owner regressions as applicable.
7. Inspect the integrated diff and rerun affected consumers on the integrated revision.
8. Update the live-test evidence and tracker only with work actually performed.

Keep pure unit tests, fake drivers, scripted model tests, real OS fixture runs, isolated DB integration tests, real local-model evaluation and packaged release runs distinct. Report unavailable cases as blocked or unrun. Never call them passed.

### Required interactive synthetic-app journey

Build or select a small controlled desktop fixture with a “Wrap lines” switch, duplicate labels, a text field, a fake Send button, a draggable object and an independent effect counter.

- Ask Phoenix to locate a setting. It highlights the unique control without moving the real pointer or changing application state.
- Preview a multi-step task. No clicks, text, clipboard use, app launches or external effects occur.
- Ask Phoenix to turn on “Wrap lines.” It verifies target identity, acts once and independently observes the setting enabled.
- Repeat the request while already enabled. The result is a verified no-op with zero extra action.
- Replace the target with a different element at the same screen coordinates. Replay the previous action. Phoenix refuses and the effect counter stays at zero.
- Change focus, window identity, monitor geometry, DPI scale, owner or policy revision between observation and action. Stale actions are refused.
- Interrupt a key chord, text entry and drag with physical input and Stop. New actions cease, held input is released where possible, and any failed release is visible.
- Attempt to approve through voice, model output, API, MCP, window content and synthetic input. None can confirm.
- Approve one eligible review using the real trusted local UI. Verify that exactly that immutable action runs once.
- Correct the request mid-task. In-flight work is cancelled. Completed effects remain visible. Old transcripts, replies and approvals cannot act on the corrected task.
- Disconnect the DB before reservation and crash or stop after an OS effect but before the receipt. Recovery reports an unknown outcome and does not repeat the action automatically.
- Run local-only mode with outbound network blocked after installation. Confirm the offline profile stays local, Lite remains usable and no hosted fallback or download occurs.
- Repeat after application restart and through each supported client surface that can dispatch desktop actions.

Use only synthetic data and explicitly authorized test devices. Do not test against a user’s real desktop applications, personal screen, live accounts or external recipients.

## 5. Safety, architecture and repository rules

These are hard constraints from the repository. Apply them throughout implementation and testing.

- Phoenix backend capabilities belong in plugins. Hosts compose, configure, authorize, discover and route. Put desktop business behavior in desktop plugin crates.
- Keep Phoenix’s external SurrealDB server as the only durable database. Use the isolated test-store procedure for database tests. Never add an embedded engine, in-memory datastore endpoint or second migration system.
- Use Rust 1.99.1 and existing pinned dependencies. Follow the workspace MSRV and architecture direction.
- Add no unsafe code, lint suppressions, §unwrap()§, §expect()§, §panic!()§, swallowed fallible results, excluded production modules, disabled tests or weakened assertions. Retained existing unsafe may not be used as a shortcut.
- Add no secrets or live operator configuration. Treat §phoenix.toml§, §.env§ and §operator.toml§ as read-only.
- Keep app control off by default, require narrow grants and current scope, and fail closed on uncertain provenance, stale targets, missing approval, listener loss, persistence failures and unknown model output.
- The model proposes; the trusted local Phoenix controller validates and decides. The model, voice, API and MCP can never grant consent or bypass the controller.
- Never claim exactly-once effects across arbitrary desktop software and a database. Use idempotency keys, durable intent, reconciliation and explicit human review after ambiguous outcomes.

## 6. Verification matrix

Run exact project-required gates from AGENTS.md. Use a short, space-free target path and §-j 1§. Check the exact intended features and targets. Capture exit codes and nonzero, asserted test counts.

At minimum, when implementation reaches the required consumers, run:

- Owner crate tests for each changed contract, control, native, HUD, storage, speech and model module.
- Required isolated SurrealDB test suites through §powershell/tests/Run-IsolatedDbTests.ps1§.
- Existing and new §phoenix-computer§, tool registration, plugin activation, CLI feature, API authorization and MCP tests.
- Each applicable feature build, including the CLI without default features.
- Format, workspace check, workspace rustc at §-D warnings§, workspace Clippy at §-D warnings§, rustdoc at §-D warnings§ and architecture tests.
- Frontend and packaged-shell verification when shell lifecycle or client integration changes.
- The real Windows fixture journey above. A compile or fake driver does not establish actual OS capture, input provenance, local confirmation, takeover or stop.
- Local-only network-blocked scenarios and separately measured local inference scenarios only after such profiles are implemented.
- Linux X11, macOS and Wayland acceptance only on the applicable, authorized platform. Clearly state cases that cannot be exercised on the current machine.

Follow the exact commands and service constraints in the current AGENTS.md. Do not assume commands written in this prompt supersede it. Stop immediately when a gate fails, investigate and repair it, then rerun. A failing gate is evidence of remaining work. Do not start broad Cargo gates while another worker is compiling.

## 7. Continuous integration and closed-loop completion

Maintain one shared progress record for the team. For every case include owner, status, base SHA, current integrated SHA, changed paths, expected outcome, actual outcome, commands, exit codes, test counts, evidence, blockers and next action. Label any recommendation or estimate that has not been measured.

At each integration checkpoint:

- Fetch all worker handoffs and confirm base revisions.
- Review every diff, including manifests, migration checksums, permission declarations, generated files and untracked files.
- Detect changes since the worker’s base and resolve them without overwriting other work.
- Run owner tests, architecture boundary tests and relevant negative-path tests on the integrated revision.
- Update the plan evidence, tracker and handoff when appropriate, without rewriting generated status files manually.
- Keep unresolved failures open. Parallel agents do not approve their own safety exceptions.
- Stop a worker when its assumptions conflict with the current code, shared contract or permissions. Resolve the conflict centrally before further implementation.

The loop is complete only when every in-scope feature has an implementation, a verified normal journey, independent outcome evidence, applicable denial and recovery tests, reviewed integrated changes and accurate documentation. Every required gate must either pass with recorded evidence or remain explicitly open with a concrete blocker. Do not declare completion with unimplemented roadmap stages, stale failures, missing test counts or unverified live behavior.

Do not commit, push, publish or modify live services unless I explicitly authorize that operation. End with a concise implementation and evidence report, remaining blockers and the exact next step.

---

**Begin now** by reporting the active checkout, branch and SHA, worktree status (including untracked paths), available Cargo/test-service resources, and whether the current desktop implementation is present. Then start the first regressions and form disjoint work lanes only after assigning the integration owner.

