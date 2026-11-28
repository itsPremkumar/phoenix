-- Phoenix schema migration: 0029_canonical_dto_fields.surql (W2 phase 0/1, staged)
-- Canonical DTO alignment without data loss. ProjectRow's serde-defaulted
-- columns (company_id, folder, presentation) and the phase/state fields are
-- already defined on phoenix_project in 0001_base.surql, so no column is added
-- or rewritten here. The missing owner-leading state index is ported from the
-- legacy `project_state` index (0004) onto the canonical table.
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS phoenix_project_owner_state
        ON TABLE phoenix_project FIELDS owner_id, state;

    -- Deliberately no data group: every canonical DTO field is already
    -- present, and the code-side backfill copies legacy rows behind a
    -- PHOENIX_CONSOLIDATION_* flag after an attestation guard. A defaulting
    -- write here would silently hide a missing legacy field.
