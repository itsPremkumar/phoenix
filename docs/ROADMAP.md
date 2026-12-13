# Roadmap

This roadmap is derived from the project's own open evidence: the release gates
in [`STATUS.md`](STATUS.md), the honest debt list in
[`HONEST_STATUS.md`](HONEST_STATUS.md), and the gaps recorded in this
documentation audit. It is a statement of priorities, **not** a promise of
dates or scope.

## Where Phoenix is now

Not production-ready: `production_ready: false`, seven unverified release
gates. The runtime, storage, API and UI are real and broad; the remaining work
is correctness, verification and consolidation, not greenfield features.

## Current priorities

### 1. Close the release gates (from `docs/STATUS.md`)

- [ ] Runtime bindings and required-plugin readiness.
- [ ] Reference-based persistence parity.
- [ ] All intended/excluded package builds.
- [ ] Host-enforced API namespaces and ownership.
- [ ] Browser-to-database end-to-end test.
- [ ] Populated schema upgrades and interruption recovery.
- [ ] Live backup/restore and production deployment.

### 2. Correctness and truth

- Fix documentation contradictions (database version, catalog counts,
  endpoint counts) at their sources.
- Regenerate `docs/STATUS.md` at HEAD and remove `unknown` fields.
- Resolve the two case-colliding model ids (invariant I1).
- Keep the compiled SurrealDB fallback pin equal to the toolchain authority.
- Retire stale comments and excluded-crate references.

### 3. Verification and quality

- Wire or remove the ~185 test files that are never compiled.
- Decide whether the strict lint matrix applies workspace-wide and make it so.
- Re-record the unsafe/suppression baselines from the current tree.
- Add the missing doc gate (`RUSTDOCFLAGS=-D warnings`) and the
  `--no-default-features` check.
- Add a documentation verification workflow.

### 4. Consolidation

- Decide the fate of `phoenix-workflow`, `phoenix-python`,
  `phoenix-context-management` and `phoenix-agent-terminal-ui`.
- Reconcile the duplicate goal/learning/proactive implementations.
- Reduce the 140 `unavailable()` compat operations.
- Unify SurrealDB connection/config creation.

### 5. Plugin ecosystem

- Resolve the 12 registration waivers before they expire (2027-06-30).
- Mount or retire the 20 exported-but-unconstructed plugin types.
- Clarify what "plugin" means in the crate taxonomy.

### 6. Documentation and discoverability

- Complete the architecture/development/user documentation set.
- Establish `PROJECT_FACTS.json` as the single metadata source.
- Regenerate `llms.txt` / `llms-full.txt` from canonical docs.
- Consider a documentation website only when the content outgrows the repo.

## Explicitly not claimed

- No dates, no guaranteed features, no production-readiness claim.
- Planned items above are not implemented today.
