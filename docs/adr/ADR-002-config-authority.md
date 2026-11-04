# ADR-002: `phoenix.toml` is the configuration authority; Alpha's `config.yaml` is an import source

- Status: accepted
- Date: 2026-10-19
- Scope: `crates/kernel/phoenix-config`

## Context

Alpha's configuration is a 275 KB `config.yaml` with 73 config modules and a `config_version`
gating mechanism. It contains 55–59 top-level keys, several of which are open-ended
passthrough maps (`providers{}`, `plugins[]`, `extensions{}`) whose keys are not known to the
schema.

Phoenix's configuration is a small, typed TOML document. A literal port of Alpha's surface
would give Phoenix a 275 KB configuration file, a version-gating mechanism, and a set of
passthrough maps it cannot type-check — all to preserve compatibility with a Python project
Phoenix is not running.

## Decision

`phoenix.toml` stays the only configuration Phoenix reads.

Alpha installations are supported through an **importer**, not through a compatible schema:

```
phoenix config import --from /path/to/alpha/config.yaml
```

The importer maps the v63 and v66 union of Alpha's keys onto `phoenix.toml` keys, warns on
keys it does not recognise, and applies the known renames (`api_base` → `base_url`,
`checkpoint_delta_snapshot_frequency` → `checkpoint_delta.snapshot_frequency`).

Alpha's passthrough maps are modelled as **open maps** (`BTreeMap<String, toml::Value>`) in
the Phoenix schema rather than fixed structs, so an unknown provider or plugin is carried
rather than rejected.

## Consequences

- Phoenix's configuration stays small, typed and validated at load time.
- Migrating from Alpha is an explicit, auditable step rather than a silent reinterpretation.
- Alpha configuration keys that have no Phoenix equivalent are reported by the importer, not
  silently dropped.
- `config_version` gating is not ported: Phoenix's configuration is validated by its own
  schema, and an unknown key is a load-time error under `--strict-config`.
