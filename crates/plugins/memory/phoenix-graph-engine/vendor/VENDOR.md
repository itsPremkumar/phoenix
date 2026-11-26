# Vendored third-party source

This directory contains vendored source code used by `phoenix-graph-engine`.

## Swiftide

- **Crates:** `swiftide-core`, `swiftide-indexing`
- **Version:** v0.33.0
- **Upstream:** https://github.com/bosun-ai/swiftide
- **License:** MIT (see `swiftide-core/LICENSE` and `swiftide-indexing/LICENSE`)

The vendored copies may contain local patches applied for Phoenix integration.
Do not remove or replace these crates without first checking which patches are
in use and whether `phoenix-graph-engine` still depends on them.
