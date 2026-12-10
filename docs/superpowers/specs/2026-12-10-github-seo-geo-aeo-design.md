# GitHub SEO / GEO / AEO — Design

**Date:** 2026-12-10 · **Repo:** `itsPremkumar/phoenix` · **Approved scope:** full
package incl. live repo settings (user-selected).

## Intent

Make Phoenix discoverable and accurately quotable everywhere it is found:
GitHub search/explore (SEO), web search (SEO), AI answer engines (AEO —
direct question→answer blocks), and LLM crawlers (GEO — `llms.txt` files and
citable fact tables). Current gaps measured 2026-12-10: repo description
empty, topics none, homepage unset, no `llms.txt`, no hero/social image;
README accurate but written as an operator manual, not a discovery page.

## Surfaces

1. **`README.md`** (primary): direct-answer intro ("What is Phoenix?"),
   hero image with alt text, badges (license, Rust, SurrealDB — factual
   only), feature table, "Who is it for", quickstart preserved, FAQ section
   with real user questions and short factual answers, honest status line.
   Existing accurate sections (prerequisites, everyday commands,
   verification gates, security, license) are preserved, not rewritten.
2. **`llms.txt`** — curated index per the llms.txt convention: title,
   one-paragraph summary, linked sections (README, ARCHITECTURE,
   CONFIGURATION stub pointer, FAQ in README, CONTRIBUTING, SECURITY).
3. **`llms-full.txt`** — expanded plain-text bundle (README essentials +
   FAQ + architecture summary) for crawlers that read one file.
4. **`assets/social/phoenix-hero.svg`** — 1280×640 text banner (no UI
   screenshots exist in-repo; only icons). Embedded at README top and
   offered as the GitHub social-preview image.
5. **Live repo settings via `gh`**: description (≤350 chars, factual) and
   ≤20 accurate topics. Homepage left unset (no site exists; none invented).
   Social-preview upload attempted via API; if it fails, the asset is
   committed with manual-upload instructions.

## Content rules

- Verifiable facts only; every number recounted from the tree at build time
  (models/providers, plugin crates, workspace crates). No superlatives
  ("best", "#1"), no fake popularity signals, no keyword stuffing.
- AEO: FAQ answers ≤3 sentences, first sentence is the direct answer.
- GEO: facts in tables/lists (extractable), canonical doc links, dates on
  status claims, honest "not production-ready" posture matching
  `docs/STATUS.md`.
- SurrealDB described as external-only (project rule); never embedded.

## Non-goals

GitHub Pages site, invented homepage URLs, generated screenshots, editing
docs beyond README/discovery files, committing without instruction.

## Verification

Link/path checker over README + llms files (0 broken), `gh repo view`
confirms description/topics live, SVG well-formed (XML parse), numbers in
copy match recount output exactly.
