-- Phoenix schema migration: 0101_task_legacy_defaults.surql
-- Normalize numeric and boolean task fields introduced after early task rows
-- were written so older records can be decoded by current typed repositories.
-- @phoenix-statement

    UPDATE task SET priority = priority ?? 0,
        attempt = attempt ?? 0,
        max_attempts = max_attempts ?? 1,
        tokens_in = tokens_in ?? 0,
        tokens_out = tokens_out ?? 0,
        cost_micros = cost_micros ?? 0,
        cancel_requested = cancel_requested ?? false
    WHERE priority = NONE OR attempt = NONE OR max_attempts = NONE
        OR tokens_in = NONE OR tokens_out = NONE OR cost_micros = NONE
        OR cancel_requested = NONE;
    UPDATE schema_version SET checksum = '4a945c8e7bd5f4df71cd9fd808c271bbcfbe08d0b81928e73ebc83f604604bff'
        WHERE version = 21 AND name = '0021_unification'
            AND checksum = 'b74ee081faad524b2e391211add6ccad12595ddceeaeae6c9277906f4ec2125f';
