# Phoenix release readiness

Mirror of the release approval criteria in PHOENIX_ADVANCED_IMPLEMENTATION_PLAN.md section 8 and the
closure checklist in section 13. A checked box requires a linked, sanitized receipt - not an opinion.

## Profile readiness (one row per deployment profile: dev, svc, desk, ctr)

| Criterion | dev | svc | desk | ctr |
|---|---|---|---|---|
| All P0 findings closed with passing reproduction cases | - | - | - | - |
| Every advertised capability has an acceptance-evidence row | - | - | - | - |
| No core golden journey depends on partial response or ephemeral state after restart | - | - | - | - |
| Repository verification matrix green on the integrated SHA | - | - | - | - |
| Real external-DB browser acceptance | - | - | - | - |
| Populated migration and restore drill | - | - | - | - |
| Verified packaging artifact | - | - | - | - |
| Supervised trial with rollback rehearsal | - | - | - | - |

Legend: `-` not proven, `x` failed, `ok` proven with a receipt link.

## Closure checklist (plan section 13)

- [ ] All claimed features have an activated profile, a normal entry point, a persisted result and permission/restart/retry evidence.
- [ ] Section 11 scenarios pass on the integrated SHA with exact selected/executed/passed/failed/skipped counts.
- [ ] Live staging proves each enabled provider and integration class on the released path.
- [ ] New and populated installs pass; restore and rollback runbooks exercised; operators can reconcile unresolved work.
- [ ] All parallel subagent slices integrated; unresolved findings owned; coverage reflects the integrated build; the same release-candidate artifact is promoted.

## Current verdict

NOT READY. Blockers: P0 findings open (F01-F05, F07, F09, F11-F15), runtime receipts absent, populated
upgrade/restore drill not run, packaging not verified in this session.
