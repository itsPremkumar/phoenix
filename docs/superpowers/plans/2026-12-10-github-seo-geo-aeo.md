# GitHub SEO/GEO/AEO Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan inline (user chose native execution for this session's work).

**Goal:** Phoenix's GitHub repo is fully discoverable/citable: optimized README, llms.txt discovery files, hero image, live description + topics.

**Architecture:** Restructure README top for answer engines while preserving its accurate operator sections; add llms.txt/llms-full.txt + SVG asset; set live metadata via gh; verify with existing link checker + gh repo view.

**Tech Stack:** Markdown, SVG, GitHub CLI, existing `.tmp/docs-fix/check-docs.mjs`.

**Spec:** `docs/superpowers/specs/2026-12-10-github-seo-geo-aeo-design.md`

## Global Constraints

- Factual claims only; recount numbers before writing them. No superlatives.
- Preserve README quickstart/prerequisites/commands/gates/security/license content.
- SurrealDB external-only wording. No homepage URL invented.
- No commit/push without user instruction (gh *settings* edits are the approved exception in Option A).

## Review Focus

- A cited count (models/providers/plugins/crates) disagrees with a fresh recount.
- FAQ claims production-readiness or capabilities the generated STATUS denies.
- A topic/description word implies an unbuilt feature.
- New internal links break (checker must pass).
- gh settings edit lands on the wrong repo or fails silently (verify with gh repo view).

---

### Task 1: Recount facts

- [ ] Recount: `[[models]]`, `[[providers]]`, plugin crates, workspace crates, licence. Record outputs for copy.
- Expected: numbers recorded from command output, not prose.

### Task 2: README restructure

**Files:** Modify `README.md` (top restructure + FAQ + badges + hero embed; preserve lower sections)

- [ ] Add hero `<img>` with alt text, title line, What-is/ Who-for/features table, keep status blockquote.
- [ ] Add FAQ section (AEO) before Security; verify each answer against code/docs.
- [ ] Run checker on README. Expected: 0 findings.

### Task 3: Discovery files + hero asset

**Files:** Create `llms.txt`, `llms-full.txt`, `assets/social/phoenix-hero.svg`

- [ ] SVG 1280×640, XML-parse check passes.
- [ ] llms files link only existing paths (checker clean).

### Task 4: Live repo settings

- [ ] `gh repo edit --description "..." --add-topic ...` (≤20 topics).
- [ ] Attempt social-preview upload via API; report outcome honestly.
- [ ] `gh repo view` confirms description/topics. Expected: exact match to intended values.

### Task 5: Final verification + report

- [ ] Checker over README+llms; recount spot-check of every number in new copy.
- [ ] Report per-surface results + manual follow-ups (social preview if API failed). No commit unprompted.
