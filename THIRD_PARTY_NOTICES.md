# Third-Party Notices — Phoenix

This file records third-party material present in the Phoenix source tree.
License texts: [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).

## 1. Goose (Block)

- **License:** Apache-2.0
- **Origin:** `https://github.com/block/goose`
- **Material in this tree:** deprecated wire-protocol method names (`_goose/unstable/*`),
  and deprecated type aliases (`GooseMode`, `GooseExtension`, `GooseToolCall*`,
  `GooseSessionNotification`) retained for one release as backward-compatible aliases.
  New Phoenix-named equivalents (`_phoenix/unstable/*`, `PhoenixMode`,
  `PhoenixExtension`, `PhoenixToolCall*`) are the canonical API.
- **Notice:** Copyright (c) Block, Inc. Licensed under the Apache License, Version 2.0.
  See LICENSE-APACHE for the full license text.

## 2. Swiftide (bosun-ai)

- **License:** MIT
- **Version:** 0.33.0
- **Origin:** `https://github.com/bosun-ai/swiftide`
- **Material in this tree:** vendored source at
  `crates/plugins/memory/phoenix-graph-engine/vendor/swiftide-core` and
  `.../vendor/swiftide-indexing` (60 files), with local patches.
- **Notice:** Copyright (c) Swiftide contributors. See the LICENSE files inside
  each vendor directory and `vendor/VENDOR.md`.

## 3. nucleo (helix-editor)

- **Origin:** `https://github.com/helix-editor/nucleo`
- **Pinned revision:** `4253de9faabb4e5c6d81d946a5e35a90f87347ee`
- **Material in this tree:** git dependency used by `phoenix-file-search`
  (fuzzy matching engine). No source is vendored.
- **License:** verify against the pinned upstream revision before redistribution.

## 4. Prime Agent (prime-agent-rs)

- **Origin:** `prime-agent-rs` (third-party AI agent project)
- **Material in this tree:** residual backward-compatibility string constants
  (`PRIME_AGENT_*` env-var fallbacks, legacy daemon socket regexes, deprecated theme
  key aliases). No source code from that project remains after cleanup.
- **License:** **UNVERIFIED** — must be confirmed before any attribution or
  redistribution claim is made.

## Removed third-party material

The following were removed in earlier cleanup commits and are no longer present:
- `phoenix-brain-agent` experimental crate (copied Codex/Copilot/Claude provider code)
- DejaVu / Bitstream Vera / Arev / AMSFonts font files and their license
- `h3` / `h3-quinn` git dependencies (removed with `phoenix-tcp-tunnel`)
- 40 unused workspace crates (zero manifest dependents and zero source references)

## Registries

All other dependencies resolve from the default crates.io registry. Their
individual license terms are available in the crates.io registry metadata.
Run `cargo deny check licenses` with the repository `deny.toml` to enforce the
license policy.
