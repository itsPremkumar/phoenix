# SurrealDB feature decisions

Decision log for SurrealDB features evaluated by the Full-Potential program
(`docs/superpowers/plans/2026-12-07-surrealdb-full-potential.md`, Task 20).
Each entry records the measured evidence, not just a preference.

## Views (`DEFINE TABLE ... AS SELECT`)

**Rejected: no measured benefit** for the graph active-relations read model
(Task 19).

The production read is `SurrealGraphRepository::active_relations`:

```surql
SELECT ... FROM graph_rel
WHERE owner_id = $owner AND workspace = $ws AND expired_at = NONE;
```

Measured on the isolated SurrealDB 4.0.1 store with 350 owner-scoped
`graph_rel` rows (80 active), 10 samples per variant (server execution time):

| variant | median | average |
|---|---|---|
| current query | 31.86 ms | 32.20 ms |
| current query + index `(owner_id, workspace, expired_at)` | 13.12 ms | 14.38 ms |
| view `graph_rel_active` (active rows) + index `(owner_id, workspace)` | 14.42 ms | 14.44 ms |

An in-process repository measurement (2 runs, 20 samples each, 300 seeded
relations with 30 active) agreed that the view beats the unindexed query
(manual 38.96/61.41 ms vs view 30.75/38.06 ms) with no measurable write cost.
But the composite index delivers the same read reduction (31.86 ms -> 13.12 ms)
without duplicating every active relation into a second table, without view
maintenance on `graph_rel` writes, and without adding a view to every
backup/restore. The view is not faster than the simpler alternative, so it is
rejected.

Follow-up (not part of this slice): add the composite index in a migration if
the graph read path is hot enough to justify it.

Graph traversal parity (`->edge->node` vs the manual edge join) is covered by
`graph_traversal_matches_the_manual_mentions_join` in
`phoenix-storage-memory-graph`: both forms return the same chunk ids and
per-chunk mention counts, and the owner predicate is what keeps the walk
scoped.

## Not evaluated in this slice

`DEFINE ACCESS`, `DEFINE API`, `DEFINE BUCKET`, `DEFINE CONFIG`, `DEFINE MODULE`,
`DEFINE SEQUENCE`, changefeeds: owned by Task 20.
