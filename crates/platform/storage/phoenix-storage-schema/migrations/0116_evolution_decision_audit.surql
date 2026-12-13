-- Phoenix schema migration: 0116_evolution_decision_audit.surql
-- F12: evolution decisions must be a recoverable audit record. The base
-- 0008_evolution decision row already stored who/when/candidate/decision/reason;
-- these optional columns add the compare-and-set evidence (the live baseline the
-- reviewer observed, the candidate content digest, the reviewer's RBAC role) and
-- the resulting live version so an interrupted or disputed promotion can be
-- reconciled from durable rows alone. Every field is optional: legacy rows keep
-- reading with NONE.
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS actor_role ON TABLE evolution_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS baseline_version ON TABLE evolution_decision TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS candidate_digest ON TABLE evolution_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result_version ON TABLE evolution_decision TYPE option<int>;
