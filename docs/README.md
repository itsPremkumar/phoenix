# Phoenix documentation

This directory holds Phoenix's documentation, organized by audience. Start with
whatever matches who you are.

## New to Phoenix?

1. [`../README.md`](../README.md) — what Phoenix is.
2. [`GETTING_STARTED.md`](GETTING_STARTED.md) — install, configure, run.
3. [`FAQ.md`](FAQ.md) — direct answers.
4. [`ARCHITECTURE_OVERVIEW.md`](ARCHITECTURE_OVERVIEW.md) — how the system fits together.

## By audience

| Audience | Directory | Start here |
|---|---|---|
| Users / operators | [`user/`](user/) | [`user/INSTALLATION.md`](user/INSTALLATION.md), [`user/CONFIGURATION.md`](user/CONFIGURATION.md) |
| Developers / contributors | [`development/`](development/) | [`development/DEVELOPER_GUIDE.md`](development/DEVELOPER_GUIDE.md), [`development/TESTING.md`](development/TESTING.md) |
| Architects / AI engineers | [`architecture/`](architecture/) | [`architecture/ARCHITECTURE_INDEX.md`](architecture/ARCHITECTURE_INDEX.md) |
| Community | [`community/`](community/) | [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md), [`SUPPORT.md`](SUPPORT.md), [`community/GOVERNANCE.md`](community/GOVERNANCE.md) |
| Everyone | root docs | [`FEATURES.md`](FEATURES.md), [`FEATURE_MATRIX.md`](FEATURE_MATRIX.md), [`ROADMAP.md`](ROADMAP.md), [`STATUS.md`](STATUS.md) |

## Current vs historical

- **Current** (maintained): README, GETTING_STARTED, FEATURES, FEATURE_MATRIX,
  FAQ, ROADMAP, ARCHITECTURE_OVERVIEW, architecture/, development/, user/,
  community/, STATUS (generated), PROJECT_FACTS (generated/checked),
  ARCHITECTURE.md (model/provider configuration authority).
- **Historical** (point-in-time, kept for provenance): `superpowers/`,
  `consolidation/`, `reviews/`, `HONEST_STATUS.md`, and dated plan documents.
  They carry a banner and may not match current code.

## Generated files (never hand-edit)

| File | Generator |
|---|---|
| [`STATUS.md`](STATUS.md) | `node scripts/inventory/production-inventory.mjs` |
| [`CONFIGURATION.md`](CONFIGURATION.md) and the other stubs in [`index.json`](index.json) | `node scripts/generate-doc-stubs.mjs` |
| [`PROPOSED_OPERATOR_PATCHES.md`](PROPOSED_OPERATOR_PATCHES.md) | `node scripts/propose-live-config-patches.mjs` |
| [`PROJECT_FACTS.json`](PROJECT_FACTS.json) | `node scripts/docs/generate-facts.mjs` |

## Machine-readable

- [`PROJECT_FACTS.json`](PROJECT_FACTS.json) with [`project-facts.schema.json`](project-facts.schema.json)
- [`index.json`](index.json)
- [`../llms.txt`](../llms.txt) and [`../llms-full.txt`](../llms-full.txt)
- [`AI_DOCUMENTATION_INDEX.md`](AI_DOCUMENTATION_INDEX.md)

## Writing documentation

- Put each document where its audience expects it (see the table above).
- Cite source paths for technical claims.
- Never state a planned capability as implemented; use
  [`FEATURE_MATRIX.md`](FEATURE_MATRIX.md) labels.
- Define every count you quote (see `count_semantics` in
  `PROJECT_FACTS.json`).
- Verify relative links resolve from the file's location:
  `node scripts/docs/check-docs.mjs`.
