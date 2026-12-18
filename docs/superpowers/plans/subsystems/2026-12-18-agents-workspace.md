# Agents Workspace Subsystem Plan - Phoenix Rust Frontend (egui)

> Subsystem 6 of the Task 12 rollout. Parent plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md`. Gap triage: `.superpowers/sdd/2026-12-18-rust-frontend-egui-rewrite/gap-triage.md`. The old frontend is read-only reference.

**Goal:** Port the Agents workspace - the custom-agent manager with its USER.md profile, the roster workspace (local rail, roster sidebar, agent stage), and the Subagents host page (running fleet, spawn, delegated work, work batches, catalog) - to egui in `rust-frontend/`, keeping every honesty rule of the React app and soft-coding every value.

**Architecture:** `ui-api` owns the agents wire models and endpoint calls over the foundation `ApiClient`. `ui-core::agents` owns pure logic - roster normalization, read state, filtering/sorting/grouping, stage decisions, custom-agent drafts, profile drafts, subagent catalog sentences, live-fleet status vocabulary, batch item states - plus the per-view state objects. `ui-sections::agents` renders the two registered sections (`agents`, `subagents`) from `ui_design` primitives and the design-system-owned agent primitives. Views never compute a number or sentence they display: every count, label and disclosure comes from a tested `ui-core` function or `CopyCatalog` key.

**Tech Stack:** egui 0.38, eframe 0.38, egui_extras 0.38, egui_kittest 0.38 (Harness, snapshots), Rust 1.99.1 (edition 2024), serde + serde_json + toml from the foundation workspace. No new runtime dependencies.

**Spec:**
- Old reference (read-only): `frontend/src/components/sections/{AgentsSection,SubagentsSection}.tsx`, `frontend/src/components/agents/{shell,roster,shared}/`, `frontend/src/lib/{agents,agent-roster,subagents,subagent-catalog-view,batches}.ts`, `frontend/src/components/SubagentList.tsx`, `frontend/tests/unit/{agent-roster,agent-workspace-shell,subagent-catalog-view}.test.mjs`.
- Foundation plan: Global Constraints, File Structure, Soft-Coding Policy, and Task 12 row 6 (`Team ops, workforce, company, groups` is a different row; this plan covers the triage's Agents workspace grouping).
- Design-system plan (`2026-12-18-design-system-gallery.md` Task 8) owns `agents/shared` primitives; chat plan owns `agent-ui/*` blocks and the transcript `subagent_list`.

**Global Constraints**
- Soft coding only: every color, size, string, route, endpoint, timeout, limit and feature list resolves from `rust-frontend/config/*.toml`; structural literals (type/enum names, TOML keys, HTTP verbs, protocol route roots) are named constants documented where non-obvious.
- Rust 1.99.1, edition 2024; `rust-frontend` workspace lints apply (`unsafe_code = "forbid"`; `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented` denied).
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors; tests return `Result` and use `?`.
- `frontend/` stays untouched; the readonly guard must stay clean.
- No commits are made by this subsystem; commit steps run only when the operator authorizes them. Cargo commands run with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

**Review Focus (5 risks)**
1. **Unknown status is never success** - a lifecycle word newer than the build keeps its verbatim text and a neutral tone in roster, live fleet and batches; green means the server said a success state.
2. **A failed read is never an empty list** - roster, catalog, live fleet and batches each keep error separate from measured zero; counts render "unavailable", never `0`.
3. **Null vs empty vs absent** - `unread_count`, `tools`, `skills`, `system_prompt`, `max_turns`, `config_overrides`, `hidden_count` keep the three-way distinction from wire to screen.
4. **Stale snapshot honesty** - a failed refresh keeps the last good roster visible and names the failure; only a failed first read is an unknown roster.
5. **Mutating actions** - custom-agent create/edit/delete, profile save, roster patch, spawn, cancel, batch pause/resume/cancel/retry each guard double-submits and confirm destructive actions, and never paint success optimistically.

## Old-Reference Inventory

- `sections/AgentsSection.tsx` - custom agents tab (list, create form, edit, delete confirm) plus About-you tab (USER.md editor, save); tri-state feature gate and live 403 classified as "off"; one error surface for both domains.
- `sections/SubagentsSection.tsx` - host page with 5 tabs: Running now (fleet rows, result panel), Start a helper (objective + spawn), Delegated work (embeds the runs-owned ledger), Work batches (expand, items, retry, pause/resume/cancel), Catalog (grouped list + full detail pane with prompt disclosure).
- `components/agents/shell/AgentsWorkspace.tsx` - workspace shell: roster read via `useAsyncRead`, rail + roster sidebar + stage; stage precedence selected > first-read error > pick; classic-gallery escape hatch.
- `components/agents/shell/AgentsWorkspaceRail.tsx` - seven destinations (inbox, agents, group-chats, routines, runs, fleet, settings), labels, icons, order, active marker, create-agent button.
- `components/agents/roster/AgentRosterSidebar.tsx` - search, sort, attention inbox, pinned, machine/section tree, hidden drawer, footer create; distinct error/skeleton/empty states; stale-refresh banner.
- `components/agents/roster/AgentRosterTree.tsx` - query matching over every field, hidden-included-when-searching filter, name/status/recent sort, machine then section buckets, collapsible groups.
- `components/agents/shared/` (types, AgentAvatar, AgentCard, AttentionBadge, MachineGroup, StatusDot, roster-state, index) - owned by the design-system plan Task 8; this plan consumes `ui_design::agents::*` and adds no second definition.
- `lib/agents.ts` - custom agent list/create/update/delete (name fallback id > role, display-name fallback), USER.md read/save (the read swallowed errors as `null`).
- `lib/agent-roster.ts` - `GET /bots/roster`, `PATCH /bots/{name}/roster`, `/bot-sections` CRUD; strict envelope with named payload keys, `unread_count` as measured-or-null, status reported separately.
- `lib/subagents.ts` - catalog transport (15 fields, null vs empty preserved), live fleet strict parse (contract-nested fields preferred over flat), spawn/cancel/result routes, status tone + known-status vocabulary.
- `lib/subagent-catalog-view.ts` - source metadata, title, enabled view, three-state list view, limit view, prompt disclosure, overrides view, conflict note, grouping, counts sentence, row capability line.
- `lib/batches.ts` - thread-scoped batch list/items and pause/resume/cancel/retry.
- `components/SubagentList.tsx` - shared transcript widget (dual-claimed in the triage); the chat plan owns `ui-sections/src/chat/subagent_list.rs` and the subagent status vocabulary (`ui-api::models::subagent`), which this plan consumes and never redefines.
- Boundary, not planned here: `components/agent-ui/*` (chat/swarm plans, G5), `components/entities/*` (intentionally dropped - no importer outside its own index), `AgentStatusPanel.tsx` (Home & observability), `DelegatedWorkPanel.tsx` (run-inspector plan owns the ledger; this plan only hosts its tab), `BotCreateDialog`/`BotGallery` (bots plan).

## Typed API Models (`ui-api`)

One `list_from(value, keys)` helper accepts a bare array or the named envelope keys; no per-call ad hoc parsing. Route roots are named constants in the client module (`/agents`, `/user-profile`, `/bots`, `/bot-sections`, `/subagents`, `/subagents/control`, `/threads`, `/features`).

- `AgentRosterSnapshot` - `agents: Vec<AgentRosterRow>`, `sections: Vec<AgentSectionRow>`, `hidden_count: Option<u32>`, `read_at: Option<String>`.
- `AgentRosterRow` - `name: String`, `display_name: Option<String>`, `title: Option<String>`, `description: Option<String>`, `avatar: Option<String>`, `status: Option<String>`, `status_reported: Option<bool>`, `machine: Option<String>`, `section_id: Option<String>`, `hidden: Option<bool>`, `pinned: Option<bool>`, `is_default: Option<bool>`, `sort_order: Option<i64>`, `unread_count: Option<u32>`, `attention_kind: Option<String>`, `last_active: Option<String>`, open extra map.
- `AgentSectionRow` - `id: String`, `name: Option<String>`, `sort_order: Option<i64>`.
- `AgentRosterPatchBody` - `section_id: Option<Option<String>>` (serialized as explicit `null` when `Some(None)`), `hidden: Option<bool>`, `pinned: Option<bool>`, `sort_order: Option<i64>`, `is_default: Option<bool>`; `AgentSectionCreateBody` - `name`; `AgentSectionPatchBody` - `name: Option<String>`, `sort_order: Option<i64>`.
- `CustomAgentRow` - `name: Option<String>`, `id: Option<String>`, `role: Option<String>`, `display_name: Option<String>`, `description: Option<String>`, `instruction: Option<String>`, `model: Option<String>`, `soul: Option<String>`, open extra map.
- `CustomAgentCreateBody` - `name`, `description`, `model: Option<String>`, `soul: String`; `CustomAgentUpdateBody` - `description: Option<String>`, `model: Option<String>`, `soul: Option<String>`, `display_name: Option<String>`.
- `UserProfileBody` - `content: Option<String>`, `text: Option<String>`; `UserProfileUpdateBody` - `content: String`.
- `SubagentCatalogRow` - `name: String`, `display_name: Option<String>`, `description: Option<String>`, `system_prompt: Option<String>`, `tools: Option<Vec<String>>`, `disallowed_tools: Option<Vec<String>>`, `skills: Option<Vec<String>>`, `model: Option<String>`, `max_turns: Option<u32>`, `timeout_seconds: Option<u32>`, `enabled: Option<bool>`, `source: Option<String>`, `editable: Option<bool>`, `conflict: Option<bool>`, `config_overrides: Option<BTreeMap<String, Value>>`, open extra map.
- `LiveSubagentRow` - `id: Option<String>`, `subagent_id: Option<String>`, `name: Option<String>`, `role: Option<String>`, `objective: Option<String>`, `task: Option<String>`, `status: Option<String>`, `state: Option<String>`, `parent_agent_id: Option<String>`, `parent: Option<String>`, `contract: Option<LiveSubagentContract>`, open extra map.
- `LiveSubagentContract` - `objective: Option<String>`, `role: Option<String>`, `instructions: Option<String>`, `timeout_seconds: Option<u32>`, open extra map.
- `SpawnSubagentBody` - `name`, `objective`, `role`, `parent_agent_id`; `SpawnSubagentResponse` - `id: Option<String>`, `name: Option<String>`, `status: Option<String>`, open extra map.
- `CancelSubagentBody` - `reason: String`.
- `SubagentResultBody` - `status: Option<String>`, `result: Option<Value>`, `rest: BTreeMap<String, Value>`; a present `result` key with `null` is the server's "no deliverable" answer, not a failed read.
- `SubagentBatchRow` - `id`, `batch_id: Option<String>`, `status: Option<String>`, `state: Option<String>`, `title: Option<String>`, `objective: Option<String>`, `name: Option<String>`, open extra map.
- `SubagentBatchItemRow` - `id`, `item_id: Option<String>`, `status: Option<String>`, `state: Option<String>`, `label: Option<String>`, `title: Option<String>`, `objective: Option<String>`, `result_preview: Option<String>`, `error: Option<String>`, open extra map.
- `FeatureGateBody` - `agents: Option<bool>`; reuse the foundation `/features` model when it lands instead of adding a second feature reader.

## Module Layout

```
crates/ui-core/src/agents/
  mod.rs                # AgentsError, re-exports, AgentsSectionState
  roster.rs             # normalization, RosterReadState, query filter, sort, machine/section buckets, patch body
  workspace.rs          # WorkspaceDestination, Stage decision, WorkspaceMode, AgentsWorkspaceState
  catalog.rs            # CustomAgentDraft, AgentPatch, ProfileState, validation, delete-confirm model
  subagent_catalog.rs   # source/title/enabled/list/limit/prompt/overrides/conflict/group/counts/capability line
  fleet.rs              # LiveSubagent normalization, consumed subagent status + tone, result disclosure, spawn guard/name
  batches.rs            # BatchItemsState, BatchesState, busy guard, retry eligibility, header count line
crates/ui-sections/src/agents/
  mod.rs                # register(): SectionId::new("agents"), SectionId::new("subagents")
  workspace.rs          # Agents workspace shell (rail + sidebar + stage), classic-mode action
  roster_sidebar.rs     # search/sort/attention/pinned/tree/hidden/footer over ui_design::agents primitives
  stage.rs              # agent stage facts, placeholder stage, read-error stage, pick stage
  custom_agents.rs      # old AgentsSection "Agents" tab (list, create, edit, delete)
  about_you.rs          # old AgentsSection "About you" tab (USER.md)
  subagents/
    mod.rs              # five-tab host page
    running.rs          # live fleet rows + result panel
    start.rs            # objective + spawn
    catalog.rs          # grouped list, filter, detail pane
    detail.rs           # one catalog definition, prompt disclosure
    batches.rs          # batch expand/items/lifecycle
```

`agents` renders tabs Workspace | Custom agents | About you (the old AgentsSection and the chat-hosted workspace shell are the same rail group; the flat foundation registry cannot nest the shell inside chat). `agents_workspace` is re-exported for the chat-owned `WorkspaceSections` registry. `subagents` is its own section, matching the old rail.

## TDD Tasks

### 1. Roster wire models and honesty parsing
**Files:** create `rust-frontend/tests/fixtures/agents/agent_roster.json`, `agents/agent_roster_unreadable.json`; `crates/ui-api/src/models/agents.rs`, `crates/ui-api/src/client/agents.rs`, `crates/ui-api/tests/agents_api.rs`; `crates/ui-core/src/agents/roster.rs`, `crates/ui-core/tests/agents_roster.rs`.
**Interfaces:** `AgentRosterSnapshot`, `AgentRosterRow`, `AgentSectionRow`, `AgentRosterPatchBody`; `AgentsApi::fetch_roster(&ApiClient)`, `patch_roster`, `create_section`, `rename_section`, `delete_section`; `parse_roster(&Value) -> Result<AgentRosterSnapshot, AgentModelError>`; `normalize_roster_row(&Value) -> Option<AgentRosterItem>` (item type from `ui_design::agents::types`).
**Tests:**
- `roster_fixture_parses_three_agents` - fixture has 3 rows and 2 sections; first name `"ada"`, first display name `"Atlas Prime"`.
- `unread_count_preserves_null_zero_and_positive` - `null` -> `None`, `0` -> `Some(0)`, `3` -> `Some(3)`.
- `unreadable_roster_body_is_an_error` - `{}`, `{"bots":[]}` and `42` each -> `Err` naming `agents, sections, hidden_count, read_at`.
- `nameless_agent_row_is_dropped` - 2 rows, one without name -> 1 agent.
- `section_without_id_is_dropped` - 2 section rows, one without id -> 1 section.
- `hidden_count_is_derived_only_when_absent` - absent + 2 hidden agents -> `2`; reported `0` -> `0`.
- `unknown_status_word_survives_parsing` - `"sleeping"` -> status `Some("sleeping")`, known `false`.
- `status_reported_is_separate_from_status` - no status -> `status_reported == false`.

### 2. Roster read state, ordering and buckets
**Files:** `crates/ui-core/src/agents/roster.rs` (extend), `crates/ui-core/tests/agents_roster_order.rs`.
**Interfaces:** `RosterReadState::{Unknown{reason}, Ready{snapshot, agent_count, stale_error}}`; `roster_read_state`, `agents_matches_query`, `filter_roster`, `sort_roster`, `section_buckets`, `machine_buckets`.
**Tests:**
- `first_read_failure_is_unknown` - no snapshot + `"network unreachable"` -> `Unknown { reason: Some("network unreachable") }`.
- `refresh_failure_keeps_the_snapshot_and_names_the_error` - 3 rows + error -> `Ready { agent_count: 3, stale_error: Some(...) }`.
- `hidden_agents_stay_in_search` - query `"quiet"` finds hidden `quiet`; empty query excludes it.
- `status_sort_ranks_attention_first` - `[offline, attention, online]` -> `[attention, online, offline]`.
- `recent_sort_puts_unparsed_dates_last` - `"not-a-date"` sorts after every ISO row.
- `section_buckets_configured_then_unassigned_then_unknown` - sections `Workshop(order 0)`, `Team(order 1)` -> `["Workshop","Team","Unassigned","s9"]`.
- `machine_buckets_put_unassigned_last` - -> `["box-a","Unassigned machine"]`.

### 3. Workspace shell state
**Files:** `crates/ui-core/src/agents/workspace.rs`, `crates/ui-core/tests/agents_workspace.rs`.
**Interfaces:** `AgentsWorkspaceState { destination, selected, mode, roster, create_open }`; `WorkspaceDestination { id, label_key, icon, section: Option<SectionId> }`; `Stage::{Placeholder(id), Agent(name), ReadError(reason), PickAgent}`; `stage_for`, `facts_for`, `WorkspaceMode::{Workspace, Classic}`.
**Tests:**
- `destinations_match_config_order` - ids `["inbox","agents","group-chats","routines","runs","fleet","settings"]`.
- `stage_prefers_selection_then_error_then_pick` - selected + error -> `Agent`; error with no snapshot -> `ReadError`; snapshot with no selection -> `PickAgent`.
- `placeholder_destination_names_the_later_wave` - destination `runs`, no section -> `Placeholder("runs")` and copy key `agents.workspace.later_wave`.
- `configured_section_destination_emits_navigation` - destination with `section_id = "runs"` -> navigation event for `runs`.
- `unreported_status_is_not_offline` - `status_reported == false` -> label `agents.status.not_reported`, dot tone neutral.
- `unread_fact_is_absent_when_null` - `None` -> no Unread fact; `Some(0)` -> fact `"Unread 0"`.
- `classic_mode_swaps_to_the_bots_gallery` - `Classic` -> `BotsGallery` target; back -> `Workspace`.
- `last_active_unparsed_renders_verbatim` - `"yesterday"` -> `"yesterday"`, never a date.

### 4. Custom agents and USER.md profile
**Files:** `crates/ui-core/src/agents/catalog.rs`, `crates/ui-core/tests/agents_catalog.rs`.
**Interfaces:** `CustomAgentDraft`, `AgentPatch`, `ProfileState::{Unknown(reason), Absent, Loaded(String)}`; `normalize_name`, `validate_draft`, `patch_from_edits`, `profile_read_state`.
**Tests:**
- `name_is_trimmed_and_lowercased` - `"  My-Assistant "` -> `"my-assistant"`.
- `blank_name_is_refused_with_the_copy_key` - `""` -> `Err("agents.custom.name_required")`.
- `built_in_row_falls_back_to_id_then_role` - `{id:"x"}` -> `"x"`; `{role:"y"}` -> `"y"`.
- `display_name_falls_back_to_name` - absent -> `"ada"`.
- `create_omits_blank_model_and_sends_empty_soul` - model `""`, soul `""` -> body model `None`, soul `Some("")`.
- `patch_contains_only_changed_fields` - description changed, soul same -> `{description}` only.
- `profile_read_failure_is_named_not_rendered_as_empty` - read error -> `Unknown { reason }`; editor keeps a typed draft. Deliberate deviation from the old client that swallowed the error as `null`.
- `delete_confirmation_names_the_agent` - confirm model contains `"ada"`.

### 5. Subagent catalog models and view derivations
**Files:** `crates/ui-core/src/agents/subagent_catalog.rs`, `crates/ui-core/tests/agents_subagent_catalog.rs`; fixture `tests/fixtures/agents/subagent_catalog.json`.
**Interfaces:** `SubagentCatalogEntry`, `SourceMeta`, `EnabledView`, `ListView`, `PromptDisclosure`, `OverridesView`; `source_meta`, `title_of`, `enabled_view`, `list_view`, `limit_view`, `prompt_disclosure`, `overrides_view`, `conflict_note`, `group_by_source`, `catalog_counts`, `counts_sentence`, `row_capability_line`.
**Tests:**
- `null_allowlist_is_unrestricted` - state `Absent`, summary contains `"not restricted"`, never `"no tools"`.
- `empty_allowlist_is_explicit` - state `Empty`, summary contains `"no tool is callable"`.
- `null_and_empty_are_different_states` - `Absent != Empty`.
- `single_entry_is_not_pluralised` - 1 tool -> `"1 allowlist entry."`.
- `enabled_unknown_is_muted` - `None` -> label `"unknown"`, tone `Muted`.
- `enabled_true_and_false_are_measured` - `true` -> `("on", Success)`, `false` -> `("off", Neutral)`.
- `limit_null_is_unreported` - `None` -> `"turns not reported"`; `Some(50)` -> `"50 turns"`.
- `prompt_null_names_the_admin_gate` - reason contains `"admin gate"`.
- `overrides_empty_is_the_normal_case` - `{}` -> 0 rows, note contains `"defaults are in force"`.
- `group_order_is_builtin_config_managed_then_unknown` - input `[managed, weird, builtin]` -> `["builtin","managed","weird"]`.
- `counts_sentence_discloses_unknown` - 8 total, 5 enabled, 1 disabled, 2 unknown -> `"5 of 8 enabled | 1 disabled | 2 not reporting an enabled flag"`.
- `row_capability_line_uses_the_three_states` - tools `None`, skills `[]`, turns `None` -> `"all tools | no skills | turns unreported"`.

### 6. Live fleet, status vocabulary and mutations
**Files:** `crates/ui-core/src/agents/fleet.rs`, `crates/ui-core/tests/agents_fleet.rs`; fixture `tests/fixtures/agents/live_subagents.json`.
**Interfaces:** `LiveSubagent`, `normalize_live_row`, `subagent_status` (a projection over the consumed status type), `agents_status_tone`, `is_known_status`, `result_disclosure`, `spawn_name`, `spawn_guard`; consumes the subagent status vocabulary from `ui-api::models::subagent` (chat plan owner) - no second status enum or tone table.
**Tests:**
- `contract_fields_win_over_flat_fields` - contract objective `"Research"`, flat `"old"` -> `"Research"`.
- `flat_shape_still_parses` - older Gateway row -> role `"coder"`.
- `unknown_status_is_verbatim_and_neutral` - `"awaiting_approval"` -> `Unknown`, tone `Neutral`, known `false`.
- `known_status_tones` - `running` Info, `completed` Success, `failed` Danger, `blocked` Warn, `created` Info.
- `result_explicit_null_is_no_deliverable` - `{status:"running", result:null}` -> `NoResult`.
- `result_payload_is_the_deliverable` - `{answer:42}` -> `Deliverable`.
- `result_read_failure_is_an_error_not_no_result` - transport error -> `ReadError(reason)`, never `NoResult`.
- `spawn_name_is_bounded_to_48_chars` - 60-char objective -> 48 chars; blank -> copy fallback.
- `spawn_in_flight_ignores_a_second_request` - busy guard -> recorded calls `1`.

### 7. Work batches
**Files:** `crates/ui-core/src/agents/batches.rs`, `crates/ui-core/tests/agents_batches.rs`.
**Interfaces:** `BatchRow`, `BatchItemsState::{Unread, Loading, Loaded(Vec<BatchItem>), Error(reason)}`, `BatchesState`; `items_state`, `can_retry`, `busy_guard`, `batch_header_line`.
**Tests:**
- `list_failure_is_not_an_empty_list` - read error -> `Error`, header `"count unavailable"`.
- `item_failure_is_per_batch` - batch a `Error`, batch b `Loaded(2 rows)`.
- `terminal_item_offers_retry` - `"failed"`/`"error"` -> true; `"running"` -> false.
- `busy_batch_ignores_a_second_lifecycle_request` - -> 1 POST.
- `cancel_confirmation_names_the_batch` - contains `"batch-7"`.
- `no_thread_shows_pick_a_chat` - `None` -> copy `agents.batches.pick_chat`.

### 8. Workspace shell views
**Files:** `crates/ui-sections/src/agents/{mod,workspace,roster_sidebar,stage}.rs`, `crates/ui-sections/tests/agents_workspace.rs`; modify `crates/ui-sections/src/lib.rs`, `rust-frontend/config/ui.toml` (navigation entries `agents`, `subagents`; `[agents]` block).
**Interfaces:** `agents_workspace(ctx: &mut ScreenContext<'_>) -> AgentsAction`; `roster_sidebar(...)`; `agent_stage(...)`; `register()` -> `SectionRenderer` for both ids.
**Tests (kittest, `AppHarness::from_config`):**
- `rail_renders_every_configured_destination` - 7 tab nodes, labels from copy, `agents` active.
- `roster_read_failure_shows_reason_and_retry` - alert contains `"network unreachable"`; a `Retry` node exists.
- `stale_refresh_keeps_the_list_and_names_the_error` - 3 agent cards plus alert `"The roster could not be refreshed"`.
- `selecting_an_agent_updates_the_stage` - click `"Atlas Prime"` -> stage heading `"Atlas Prime"`.
- `hidden_drawer_starts_closed_and_toggles` - 0 hidden cards; click `"Hidden agents"` -> 1; click again -> 0.
- `search_narrows_the_tree` - type `"grey"` -> 1 card.
- `classic_mode_button_emits_the_gallery_route` - click -> `AgentsAction::OpenClassic`.
- `stage_omits_unreported_unread_and_names_status` - status unreported -> `"Status not reported"`, no unread fact.

### 9. Custom agents and About-you views
**Files:** `crates/ui-sections/src/agents/{custom_agents,about_you}.rs`, `crates/ui-sections/tests/agents_custom.rs`.
**Interfaces:** `custom_agents_tab(ctx, &mut CustomAgentsState)`; `about_you_tab(ctx, &mut ProfileState)`.
**Tests:**
- `disabled_api_shows_the_disabled_view` - gate `false` -> `agents.custom.disabled.title`.
- `unreported_gate_says_not_reported` - gate `None` -> `"Agent management status was not reported"`.
- `create_form_toggles_from_the_header` - click `"New agent"` -> form nodes appear.
- `blank_create_submits_nothing` - click Create with empty name -> error copy, client calls `0`.
- `card_edit_saves_only_the_patch` - change description -> PUT body `{description}`.
- `delete_confirm_names_the_agent` - dialog contains `"ada"`.
- `about_you_keeps_the_draft_across_a_tab_switch` - type, switch tab, return -> text kept.
- `save_profile_is_disabled_until_loaded_or_dirty` - loaded clean -> disabled; one edit -> enabled.

### 10. Subagents host page
**Files:** `crates/ui-sections/src/agents/subagents/{mod,running,start,catalog,detail,batches}.rs`, `crates/ui-sections/tests/agents_subagents.rs`.
**Interfaces:** `subagents_page(ctx: &mut ScreenContext<'_>)`; `SubagentsState { tab, catalog, live, spawn, result, batches }`.
**Tests:**
- `five_tabs_come_from_config` - labels `["Running now","Start a helper","Delegated work","Work batches","Catalog"]`.
- `running_count_is_unavailable_on_read_failure` - header `"Running now (count unavailable)"`.
- `unknown_status_row_keeps_the_word_and_a_note` - `"awaiting_approval"` plus `agents.subagents.status_unknown` copy.
- `objective_missing_says_not_reported` - `"Objective not reported by the server."`.
- `start_is_disabled_without_an_objective` - initially disabled; after typing -> enabled.
- `result_panel_separates_fetch_failure_from_missing_result` - error text vs `"The server reported no result"`.
- `catalog_filter_discloses_hidden_count` - 8 definitions, filter hides 2 -> `"2 of 8 hidden by the filter"`.
- `catalog_selection_resets_when_the_catalog_changes` - selected row removed -> first row selected.
- `batch_expand_shows_items_or_the_read_error` - error node for a failed read, 2 item rows for a good one.
- `delegated_tab_hosts_the_run_inspector_ledger` - the run-inspector panel node is present; this crate defines no second delegation fetch.

### 11. Snapshots, diagnose and subsystem acceptance
**Files:** `crates/ui-verify/tests/agents_snapshots.rs`; `rust-frontend/tests/scripts/{agents_workspace,agents_subagents,agents_custom}.json`.
**Interfaces:** `AppHarness::from_config`, `SnapshotStore::new(&VerificationConfig)`, `phoenix-ui-verify --script/--diagnose`.
**Tests:** the matrix below, plus `agents_snapshot_matrix_has_no_diagnostics` (zero findings for every configured code), `workspace_story_visits_every_destination` (active ids in config order), `subagents_story_visits_five_tabs`, `catalog_story_filters_and_selects`.

## Snapshot Matrix

- Axes: theme `phoenix-dark` | `phoenix-light` x scale `1.0` | `1.5` | `2.0` x viewport `1400x900` | `1024x768` | `960x600` = 18 combinations.
- **Tier A, all 18 combinations (36 PNGs):** `agents_workspace`, `subagents_running`.
- **Tier B, dark+light at scale 1.0 / 1400x900 only (10 PNGs):** `agents_stage`, `custom_agents`, `about_you`, `subagents_catalog`, `subagents_batches`.
- **Interaction states, dark / 1.0 / 1400x900 (7 PNGs):** hidden drawer open, stale refresh error, roster first-read error, create form open, catalog filter active, batch expanded, result read error.
- Naming: the configured `snapshot_name_template` - `agents/{theme}_{scale}_{viewport}_{screen}.png`, e.g. `agents/phoenix-dark_1.5_1024x768_agents_workspace.png`.
- Policy: `snapshot_threshold = 0.6`, `snapshot_max_failed_pixels = 0` from `VerificationConfig`; a failure writes `.new.png` and `.diff.png` and is reviewed, never accepted blindly. Total: **53 golden PNGs**.

## Acceptance Criteria

- `cargo test --workspace` in `rust-frontend/` (`CARGO_TARGET_DIR=C:\phx-t`, `-j 1`) green; every task's test count asserted, no filter matching zero tests.
- `cargo clippy --workspace --all-targets -j 1 -- -D warnings` and `cargo fmt --all --check` exit 0.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` clean on all three agents scripts (zero overlap/clipped_text/zero_size/duplicate_id/unnamed_control/contrast/off_screen findings).
- `hardcode-audit --config rust-frontend/config/ui.toml` reports no findings under `ui-sections/src/agents`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No `unsafe`, `allow`/`expect`, `unwrap`/`expect`, `panic!`/`todo!` in new code (grep count 0).
- All 53 snapshots reviewed and stored under `tests/snapshots/agents/`; no unreviewed `.new.png` remains.
- No commits unless the operator authorizes them.

## Soft-Coding Table

| Value | Source |
|---|---|
| API endpoints, timeouts, retries, user agent | `ApiSettings` (foundation `ui.toml`); route roots are named constants in `ui-api` |
| Workspace destinations (id, label key, icon, order, optional section), default mode | `UiConfig.agents.workspace` |
| Roster sort options, attention badge cap, skeleton rows, machine/unassigned labels | `UiConfig.agents.roster` |
| Notice timer, spawn name cap, result preview cap, batch list/item limits | `UiConfig.agents` |
| Subagents tab order, catalog list height, prompt preview height | `UiConfig.agents.subagents` |
| Every label, empty/error/loading sentence, status word, confirmation | `CopyCatalog` keys `agents.*` and `subagents.*` |
| Colors, spacing, radius, type scale, motion, avatar accent palette | `TokenSet` (`config/themes/*.toml`) |
| Snapshot dir, script/fixture dirs, diagnostic codes, threshold, max failed pixels | `VerificationConfig` |
| Feature gates, navigation ids, section order | `UiConfig.navigation` + the foundation `/features` read |
| No inline numeric literals in views | hardcode-audit patterns plus the review checklist |

## Foundation Integration Points

- `UiConfig` - consume `UiConfig.agents: AgentsConfig`; validation (unique destination ids, positive limits, non-empty tab list) follows the foundation `validate` style with dotted field names. Never redefine `UiConfig`.
- `TokenSet` - all colors, spacing, typography, motion and the avatar accent palette come from `ui_design::tokens::TokenSet`; no `Color32` literal in agents views.
- `CopyCatalog` - every string through `CopyCatalog::get("agents.…")?` / `("subagents.…")?`; a missing key is a typed error rendered by the shell, never a silent default.
- `ScreenContext` - every agents view takes `&mut ScreenContext<'_>`; `AgentsConfig` travels inside the section state built at app start, so `ScreenContext` is consumed, not redefined.
- `AppHarness` - `ui_verify::harness::AppHarness::from_config` drives every kittest flow and the snapshot matrix; `SnapshotStore` owns golden comparison.
- Cross-plan: `SectionRegistry` registers `agents` and `subagents`; `ui_design::agents` supplies the agent primitives; bots supplies `BotCreateDialog`/`BotGallery`; run-inspector supplies the delegation ledger; chat's `subagent_list` consumes this plan's status vocabulary.
