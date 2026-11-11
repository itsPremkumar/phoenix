# Remaining Duplications Consolidation Plan

This document details the plan to consolidate the remaining duplicate implementations across Phoenix into canonical owners, preserving all features and public APIs by delegating to canonical implementations.

## 1. Terminal Color Primitives
* **Canonical owner**: `phoenix-tui` (`src/style/color.rs`, `src/palette/contrast.rs`).
* **Duplicates**:
  * `phoenix-tui/src/terminal_workspace/color_support.rs`: duplicate `indexed_to_rgb`.
  * `phoenix-agent-terminal-ui/src/theme.rs`: duplicate `indexed_to_rgb` and `luminance`.
* **Action**: Re-export `indexed_to_rgb` from `crate::style::color` in `color_support.rs`. In `phoenix-agent-terminal-ui`, delegate to `phoenix_tui::style::color::indexed_to_rgb` and `contrast::luminance_rgb`.

## 2. Shell Command Analysis
* **Canonical owner**: `phoenix-command-analysis`.
* **Duplicate**: `crates/experimental/phoenix-brain-agent/src/shim/utils/{shell_scan,command_label,long_command}.rs`.
* **Action**: Re-export canonical functions and types from `phoenix-command-analysis`.

## 3. JSON Repair
* **Canonical owner**: `phoenix-json-repair`.
* **Duplicate**: `crates/experimental/phoenix-brain-agent/src/provider/json_repair.rs`.
* **Action**: Delegate parsing and repair to `phoenix_json_repair::json_repair`.

## 4. Rank Fusion (RRF)
* **Canonical owner**: `phoenix-memory`.
* **Duplicates**: `phoenix-graph-engine/src/hybrid_rag.rs`, `phoenix-storage-surrealdb/src/records/memory_search.rs`.
* **Action**: Provide canonical reciprocal rank fusion function in `phoenix-memory` and delegate.

## 5. Deterministic Embedder
* **Canonical owner**: `phoenix-storage-surrealdb`.
* **Duplicates**: `phoenix-graph-engine/src/embed.rs`, `phoenix-memory/src/retrieval/retrieval.rs`.
* **Action**: Align hashing embedders to the canonical implementation while preserving interfaces.
