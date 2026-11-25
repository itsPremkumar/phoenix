# Third-Party Notices — Phoenix

This file records third-party material present in the Phoenix source tree.
License texts: [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).

## 1. Swiftide (bosun-ai)

- **License:** MIT
- **Version:** 0.33.0
- **Origin:** `https://github.com/bosun-ai/swiftide`
- **Material in this tree:** vendored source at
  `crates/plugins/memory/phoenix-graph-engine/vendor/swiftide-core` and
  `.../vendor/swiftide-indexing` (60 files), with local patches.
- **Notice:** Copyright (c) Swiftide contributors. See the LICENSE files inside
  each vendor directory and `vendor/VENDOR.md`.

## 2. nucleo (helix-editor)

- **Origin:** `https://github.com/helix-editor/nucleo`
- **Pinned revision:** `4253de9faabb4e5c6d81d946a5e35a90f87347ee`
- **Material in this tree:** git dependency used by `phoenix-file-search`
  (fuzzy matching engine). No source is vendored.
- **License:** verify against the pinned upstream revision before redistribution.

## Removed third-party material

Earlier versions of Phoenix contained Goose-derived code; that material is no longer present.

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
