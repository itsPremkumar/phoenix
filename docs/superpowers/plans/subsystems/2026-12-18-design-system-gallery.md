# Design system gallery subsystem plan

**Subsystem:** Design system gallery - the `/design-system` catalog: token readback, every primitive in every variant, the page patterns and the shared agent primitives, plus the styling entry it documents.
**Plan id:** `2026-12-18-design-system-gallery`
**Foundation plan:** [2026-12-18-rust-frontend-egui-rewrite](../2026-12-18-rust-frontend-egui-rewrite.md)
**Old reference:** `frontend/` (React 19 + Tauri), strictly read-only.

**Goal:** Port the design-system catalog into `rust-frontend/` as an egui view that renders the same primitives, patterns and agent primitives the product ships, reads every token back from the loaded `TokenSet` (the Rust replacement for `getComputedStyle`), lists every demo variant in configuration, and takes every caption from `CopyCatalog` - so the catalog cannot drift from the theme or the components it documents.

**Architecture:** `ui-design` owns the primitives, page patterns, agent primitives and token lookup. `ui-core::design_system` owns the pure catalog model (section order, token groups, roving tab index, attention ordering, read-state decision, overlay state) and `DesignSystemConfig`. `ui-sections::design_system` owns only egui composition and local demo state. `ui-verify` drives kittest flows, diagnostics and snapshots. The gallery composes shipped widgets; it never re-implements one for display. Per the ownership rulings, `ui-design` never imports `ui-core`: primitives take resolved labels as `&str`, never `CopyCatalog`.

**Tech Stack:** Rust 1.99.1; egui/eframe 0.38; egui_extras 0.38; egui_kittest 0.38 (tests only); serde + serde_json + toml; foundation crates `ui-core`, `ui-design`, `ui-api`, `ui-sections`, `ui-verify`. No new runtime dependencies.

**Spec:** Old reference paths `frontend/src/components/design-system/DesignSystemView.tsx`, `frontend/src/components/primitives/` (Button, Badge, StatusBadge, StatusDot, Tabs, Toolbar, SearchField, overlays/{Dialog,ConfirmDialog,Sheet}, index), `frontend/src/components/patterns/` (PageHeader, PageTabs, MasterDetail, SettingsCard, AttentionList, DataTablePage, StateBoundary, index), `frontend/src/components/agents/shared/` (AgentAvatar, AgentCard, AttentionBadge, MachineGroup, StatusDot, roster-state, types, index), `frontend/src/lib/status-vocabulary.ts`, `frontend/src/styles/globals.css`, the route mount in `frontend/src/App.tsx`; foundation plan Global Constraints, File Structure, Soft-Coding Policy and Subsystem rollout table row 11.

## Global Constraints

- **Soft coding only:** no color, size, radius, font, motion constant, user-visible string, route, section list, limit, diagnostic code or feature toggle appears as a literal in view code; each resolves from `rust-frontend/config/*.toml`.
- Rust 1.99.1 via `rust-frontend/rust-toolchain.toml`, edition 2024.
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors; tests return `Result` and use `?`.
- No commits: stop after the verification step; committing requires separate operator authorization.
- `frontend/` is read-only: no edits, moves, deletes or regeneration. Pre-existing operator changes there are never reverted by this work.
- Cargo commands run with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

## Review Focus

1. **Catalog drift** - every swatch, type row and radius row resolves from the loaded `TokenSet` and every demo renders the shipped widget; no second palette, font table or look-alike component exists in the gallery.
2. **Honest absence** - a null status, count, attention kind or timestamp renders "not reported" or nothing, never `0`, a guessed tone or a borrowed neighbour colour; unknown statuses render verbatim in the neutral tone.
3. **Error-first read states** - `StateBoundary` and `DataTablePage` check error before loading, empty and ready, so a failed read can never read as "nothing here yet".
4. **Keyboard and accessible names** - each tab strip keeps exactly one roving tab stop with wrapping arrows, Home/End and disabled skipping; every primitive exposes a role and a name, and overlays trap and restore focus.
5. **Snapshot determinism across theme, scale and viewport** - the catalog has no clock, random or network input; the same state renders identically at 1x/1.5x/2x in both themes, and DPI changes never clip text.

## Old-reference inventory

- `frontend/src/components/design-system/DesignSystemView.tsx` - the catalog page: page header, section index nav, token groups read through `getComputedStyle`, and the tokens/primitives/patterns/agent-primitives sections with captioned demos.
- `frontend/src/App.tsx` - the lazy `/design-system` route mounted outside the workspace shell.
- `frontend/src/styles/globals.css` - the semantic token declarations (`:root` light, `.dark` dark), elevation scale, motion durations and easing, hit-target floor, focus-visible ring, selection, scrollbar, prose typography, density, reduced-motion and forced-colors rules.
- `frontend/src/components/primitives/index.ts` - the primitive contract barrel.
- `frontend/src/components/primitives/Button.tsx` - five variants, three sizes, loading that stays focusable and inert, native disabled.
- `frontend/src/components/primitives/Badge.tsx` - six tones carried by the border; the label stays primary ink.
- `frontend/src/components/primitives/StatusDot.tsx` - six statuses exposed as a named image, never colour alone.
- `frontend/src/components/primitives/StatusBadge.tsx` - known-status chip, "not reported" for null, verbatim neutral for an unknown value.
- `frontend/src/components/primitives/Tabs.tsx` - roving tab stop, wrapping arrow keys, Home/End, disabled skipped, count pill where `0` is a real count.
- `frontend/src/components/primitives/Toolbar.tsx` - named start/content/end slots; deliberately not a toolbar role.
- `frontend/src/components/primitives/SearchField.tsx` - named field, one clear affordance, Escape clears only a non-empty query.
- `frontend/src/components/primitives/overlays/Dialog.tsx` - centred modal, focus trap, scroll lock, press-and-click backdrop rule, sm/md/lg sizes.
- `frontend/src/components/primitives/overlays/ConfirmDialog.tsx` - async confirm, pending gate on every cancel path, inline failure, destructive focus policy.
- `frontend/src/components/primitives/overlays/Sheet.tsx` - edge-anchored left/right panel sharing the dialog accessibility contract.
- `frontend/src/components/patterns/index.ts` - the pattern contract barrel.
- `frontend/src/components/patterns/PageHeader.tsx` - eyebrow/title/description/badge/actions/leading/tabs slots, one `h1`.
- `frontend/src/components/patterns/PageTabs.tsx` - underline and segmented variants over the shared tab item, stable tab/panel id pairs.
- `frontend/src/components/patterns/MasterDetail.tsx` - wide two-pane, narrow one-pane, empty slot, collapse only with a toggle, focus follows the visible pane.
- `frontend/src/components/patterns/SettingsCard.tsx` - titled card whose container owns the row dividers, optional footer, labelled row with a separate control.
- `frontend/src/components/patterns/AttentionList.tsx` - priority order approval > input > failure > running > unread, newest-first ties, stable missing-time order, honest empty text.
- `frontend/src/components/patterns/DataTablePage.tsx` - caption and headers in every state; body error > loading > empty > rows; optional retry.
- `frontend/src/components/patterns/StateBoundary.tsx` - error > loading > empty > ready, optional retry, skeleton override.
- `frontend/src/components/agents/shared/index.ts` - the agent primitive barrel.
- `frontend/src/components/agents/shared/types.ts` - `AgentStatus`, `AttentionKind`, `AgentRosterItem` with `statusReported` separate from `status` and nullable `unreadCount`.
- `frontend/src/components/agents/shared/AgentAvatar.tsx` - initials from up to two words, stable accent ring per name, sm/md/lg.
- `frontend/src/components/agents/shared/AgentCard.tsx` - button-role body with sibling menu and unread badge; the accessible name folds status and unread.
- `frontend/src/components/agents/shared/AttentionBadge.tsx` - counts above 99 abbreviated, zero renders nothing, kind wording in the name.
- `frontend/src/components/agents/shared/MachineGroup.tsx` - disclosure only when `onToggle` exists; collapsed children leave the tree.
- `frontend/src/components/agents/shared/StatusDot.tsx` - unknown status gets a neutral dot and the server's own word.
- `frontend/src/components/agents/shared/roster-state.ts` - unknown versus ready snapshot carrying a stale refresh error.
- `frontend/src/lib/status-vocabulary.ts` - the one status reading: absent, known, unknown-verbatim.

## Typed API models (`ui-api`)

This subsystem adds **no new `ui-api` models**. The catalog is a local-state development surface: it performs no network read, has no endpoint, and every demo is driven by local state. Adding the types below to `ui-api` would create a second roster truth beside `ui_api::models::bots`, so they are presentation models owned by `ui-design`/`ui-core`.

When the Bots subsystem fills `AgentRosterItem`, it maps `BotProfile.{name, display_name, role, avatar, status, unread_count, last_active}` onto the matching fields (`role` -> `title`, `status: Option<String>` -> read status plus `status_reported = status.is_some()`); `machine`, `pinned`, `is_default`, `hidden`, `sort_order` and `attention_kind` come from `BotRosterRow`/`BotHealthRow` owned by that plan. The gallery fixture sets them directly and never calls the gateway.

| Type | Owner | Fields |
|---|---|---|
| `StatusReading` | `ui-core::status` | `label: String`, `reported: Option<String>`, `known: bool` |
| `AgentRosterItem` | `ui-design::agents` | `name`, `display_name`, `title: Option<String>`, `description: Option<String>`, `avatar: Option<String>`, `status: AgentStatus`, `status_reported: bool`, `machine: Option<String>`, `section_id: Option<String>`, `hidden: bool`, `pinned: bool`, `is_default: bool`, `sort_order: i64`, `unread_count: Option<u32>`, `attention_kind: Option<AttentionKind>`, `last_active: Option<String>` |
| `TabItem` | `ui-design::primitives` | `id`, `label`, `count: Option<u32>`, `disabled: bool`, `title: Option<String>` |
| `AttentionItem` | `ui-design::patterns` | `id`, `kind: AttentionKind`, `title`, `detail: Option<String>`, `at: Option<String>`, `href: Option<String>` |
| `TokenSwatch` | `ui-core::design_system` | `group: String`, `token: ColorTokenName`, `role_copy_key: String` |

## Module layout

### `crates/ui-sections/src/design_system/`
- `mod.rs` - `design_system_view(&mut ScreenContext<'_>)`, `SectionId::new("design-system")` registration, section dispatch from `DesignSystemConfig.sections`.
- `section.rs` - one section frame: heading, description, anchor id.
- `demo.rs` - captioned demo card and `GalleryState` (active section, tab selections, search query, selected project, overlay flags, confirm pending/failure, machine-group open, last action).
- `tokens.rs` - token groups, swatches, type rows and radius rows read from `TokenSet`.
- `primitives.rs` - button, badge, status, tabs, toolbar, search and toast demos.
- `overlays.rs` - dialog, confirm and sheet triggers plus their local pending state.
- `patterns.rs` - page header, page tabs, master-detail, settings card, attention list, data table and state boundary demos.
- `agent_primitives.rs` - avatar, agent status dot, attention badge, agent card and machine group demos.

### `crates/ui-design/src/`
- `tokens.rs` - foundation `TokenSet`; this plan adds `ColorTokenName` parsing plus `TokenSet::color`, `spacing`, `radius` and `type_style` lookups - no second palette.
- `primitives/mod.rs` - foundation set (button, badge, status_dot, tabs, toolbar, search_field, modal, toast) plus `status_badge`.
- `primitives/overlays/{mod,dialog,confirm_dialog,sheet}.rs` - modal compositions with focus, dismissal and pending policy.
- `patterns/{mod,page_header,page_tabs,master_detail,settings_card,attention_list,data_table_page,state_boundary}.rs` - page-level compositions.
- `agents/{mod,types,avatar,attention_badge,agent_card,machine_group,status_dot,roster_state}.rs` - the shared agent vocabulary.
- `a11y.rs` - AccessKit role/label helpers every primitive uses.

### `crates/ui-core/src/design_system/`
- `mod.rs`, `model.rs` - `CatalogModel`, `CatalogError`, config validation.
- `tabs.rs`, `attention.rs`, `overlay.rs` - pure decision functions; `../read.rs` - the one generic `ReadState<T>`.
- `status.rs` at `crates/ui-core/src/` - `StatusReading` and status reading helpers; the presentation vocabulary (`AgentStatus`, `AttentionKind`) lives in `ui-design::agents`/`ui-design::patterns`.

**Signature ruling:** every `copy` parameter shown in a `ui-design` signature below is resolved by the caller. `ui-design` receives only `&str` labels (or a label bundle made of `&str` fields) and never imports `ui-core::CopyCatalog`.

## TDD task list

### Task 1: Gallery configuration, copy and catalog model
**Files:** modify `rust-frontend/config/ui.toml` (`[design_system]`), `rust-frontend/config/copy.toml` (`design.*`), `crates/ui-core/src/config.rs`; create `crates/ui-core/src/design_system/{mod,model}.rs`, `crates/ui-core/tests/design_system_model.rs`, `tests/fixtures/copy/partial.toml`.
**Interfaces:** `DesignSystemConfig { sections, token_groups, button_variants, button_sizes, badge_tones, statuses, type_styles, radii, tabs, page_tabs, attention_priority, attention_abbreviation_threshold, skeleton_rows, agent_samples, project_samples, attention_samples }`; `GallerySectionId`; `CatalogModel::from_config(&DesignSystemConfig, &CopyCatalog) -> Result<Self, CatalogError>`; `CatalogError::{UnknownSection, UnknownToken { group, name }, Copy}`.
**Tests (exact):** `shipped_section_order_is_tokens_primitives_patterns_agent_primitives` - ids `["tokens","primitives","patterns","agent-primitives"]`, titles `["Tokens","Primitives","Patterns","Agent primitives"]`; `unknown_section_id_names_the_field` - append `mystery` -> `ConfigError::Validation { field: "design_system.sections[4]" }`; `duplicate_section_id_is_rejected` - `["tokens","tokens"]` -> field `design_system.sections[1]`; `shipped_variant_lists_have_the_old_cardinality` - 5 button variants, 3 sizes, 6 badge tones, 6 statuses, 2 type styles, 3 radii; `token_groups_cover_every_color_token_once` - 5 groups, 13 swatches, no duplicate; `unknown_token_name_names_group_and_name` - `surface` + `mystery` -> `UnknownToken { group: "surface", name: "mystery" }`; `missing_copy_key_names_the_key` - `tests/fixtures/copy/partial.toml` lacks `design.section.tokens` -> `CopyError::Missing { key: "design.section.tokens" }`; `sample_rows_reference_copy_keys_not_literal_text` - every sample title key resolves in the shipped catalog.

### Task 2: Token readback and the token gallery
**Files:** modify `crates/ui-design/src/tokens.rs`; create `crates/ui-design/tests/token_lookup.rs`, `crates/ui-sections/src/design_system/{tokens.rs,swatch.rs}`, `crates/ui-sections/tests/design_system_tokens.rs`, `tests/fixtures/themes/gallery_test.toml`.
**Interfaces:** `ColorTokenName::parse(&str) -> Option<Self>`; `TokenSet::color(ColorTokenName) -> Color32`, `TokenSet::spacing(&str) -> Option<f32>`, `TokenSet::radius(&str) -> Option<f32>`, `TokenSet::type_style(&str) -> Option<&TextStyle>`; `token_swatch(ui, tokens, copy, &TokenSwatch)`.
**Tests (exact, fixture `gallery_test.toml`):** `gallery_fixture_surface_is_010203` - `surface` -> `#010203`; `gallery_fixture_focus_ring_is_252627` - `focus_ring` -> `#252627`; `unknown_color_token_parses_to_none` - `mystery` -> `None`; `swatch_shows_the_resolved_hex` - surface swatch text `#010203`, never a second palette; `type_rows_use_theme_sizes` - body `11.0`, title `18.0`, exactly 2 rows; `radius_rows_use_theme_values` - `1.0`, `2.0`, `3.0`; `spacing_lookup_rejects_a_missing_step` - `xxl` -> `None`.

### Task 3: Status vocabulary and status primitives
**Files:** create `crates/ui-core/src/status.rs`, `crates/ui-core/tests/status.rs`, `crates/ui-design/src/primitives/status_badge.rs`, `crates/ui-design/tests/status_primitives.rs`; modify `crates/ui-design/src/primitives/mod.rs` and `crates/ui-design/src/agents/types.rs`.
**Interfaces:** `StatusReading` (`ui-core::status`); `read_status(Option<&str>, &[&str], &BTreeMap<&str, &str>) -> StatusReading`; `read_agent_status(Option<&str>) -> StatusReading`; `AgentStatus` (`Online, Busy, Attention, Error, Offline, Paused`) and `BadgeTone` (`Neutral, Info, Success, Warn, Danger, Attention`) in `ui-design::agents`; `status_badge(ui, tokens, label: &str, tone: BadgeTone, status: Option<&str>) -> Response`.
**Tests (exact):** `known_status_uses_its_human_label` - `online` -> `Online`, reported `Some("online")`, known true; `unknown_status_is_kept_verbatim` - `sleeping` -> `sleeping`, known false; `blank_status_is_not_reported` - `"  "` -> `not reported`, reported `None`; `status_badge_unknown_tone_is_neutral` - `wizard` -> tone `Neutral`, label `wizard`; `status_badge_absent_status_says_not_reported` - `None` -> `not reported`; `status_dot_exposes_a_name_not_a_color` - `Attention` -> AccessKit role `Image`, name `Needs attention`.

### Task 4: Tabs, page tabs and toolbar
**Files:** create `crates/ui-core/src/design_system/tabs.rs`, `crates/ui-core/tests/tabs.rs`, `crates/ui-design/src/patterns/page_tabs.rs`, `crates/ui-design/tests/tabs.rs`; extend in place the foundation-owned `crates/ui-design/src/primitives/{tabs.rs,toolbar.rs}` (one agreed signature each, no second primitive) and modify `crates/ui-design/src/{primitives,patterns}/mod.rs`.
**Interfaces:** `next_enabled(items: &[TabItem], from: usize, step: isize) -> Option<usize>`; `roving_index(items: &[TabItem], selected: &str) -> Option<usize>`; agreed `tabs(ui, tokens, items: &[TabItem], selected: &mut String) -> Response` (id-based; replaces the foundation's index form at the owner); `page_tabs(ui, tokens, items, selected, variant) -> Response`; agreed `toolbar(ui, tokens, start, content, end) -> Response` (the foundation's `content`-only signature is extended to named slots).
**Tests (exact):** `arrow_right_wraps_and_skips_disabled` - items `overview, runs(disabled), settings` from `overview` -> `settings`, from `settings` -> `overview`; `arrow_left_wraps_and_skips_disabled` - from `overview` -> `settings`; `home_and_end_land_on_enabled_tabs` - Home -> `overview`, End -> `settings`; `all_disabled_strip_has_no_tab_stop` - `roving_index` -> `None`; `count_zero_renders_a_pill_and_null_renders_none` - `0` -> `Some("0")`, `null` -> `None`; `selected_tab_is_the_only_tab_stop` - exactly 1; `page_tabs_variants_share_the_same_selection` - underline and segmented both mark `runs`; `toolbar_renders_start_content_end_in_order` - `["start","content","end"]`; `toolbar_has_no_toolbar_role` - role is `Group`, not `Toolbar`.

### Task 5: Overlay primitives
**Files:** create `crates/ui-design/src/primitives/overlays/{mod,dialog,confirm_dialog,sheet}.rs`, `crates/ui-core/src/design_system/overlay.rs`, `crates/ui-core/tests/overlay.rs`, `crates/ui-design/tests/overlays.rs`; modify `crates/ui-design/src/primitives/mod.rs`.
**Interfaces:** `dialog(ui, tokens, copy, title, size, content) -> ModalResponse`; `confirm_dialog(ui, tokens, copy, &ConfirmState, on_confirm) -> ConfirmAction` (`Cancel`, `Confirm`); `sheet(ui, tokens, copy, side, title, content) -> ModalResponse`; `ConfirmState { pending: bool, error: Option<String> }`; `request_cancel(&ConfirmState) -> bool`.
**Tests (exact):** `escape_closes_the_dialog_and_restores_focus` - focus returns to the trigger; `backdrop_press_outside_closes_but_a_drag_from_the_panel_does_not` - press panel + release backdrop -> open; `destructive_confirm_focuses_cancel_first` - focused node `Cancel`; `pending_confirm_ignores_cancel_escape_and_backdrop` - pending true; three paths -> still open, 0 cancel events; `confirm_failure_keeps_the_dialog_open_with_reason` - `name taken` -> alert node `name taken`; `sheet_side_anchors_right_or_left` - right -> panel right edge equals viewport right, left -> panel left edge equals 0; `dialog_is_modal_and_named_by_its_title` - role `Dialog`, name `Sample dialog`.

### Task 6: Page patterns - header, settings, master-detail, attention
**Files:** create `crates/ui-design/src/patterns/{mod,page_header,settings_card,master_detail,attention_list}.rs`, `crates/ui-core/src/design_system/attention.rs`, `crates/ui-core/tests/attention.rs`, `crates/ui-design/tests/patterns.rs`, `tests/fixtures/design_system/attention_edge.toml`.
**Interfaces:** `AttentionKind` (presentation vocabulary in `ui-design::patterns`); `order_attention(items, priority) -> Vec<AttentionItem>`; `master_detail_panes(viewport_width, breakpoint, collapsed, has_toggle, has_detail) -> PaneVisibility { list, detail }`; `page_header(ui, tokens, &PageHeaderModel)`; `settings_card(ui, tokens, title: &str, rows, footer)`; `master_detail(ui, tokens, list, detail, empty)`; `attention_list(ui, tokens, items, empty_text: &str)`.
**Tests (exact):** `attention_orders_approval_input_failure_running_unread` - ids `["approval-1","input-1","failure-1","running-1","unread-1"]`; `attention_ties_break_newest_first` - `approval-old` 18:04, `approval-new` 19:04 -> new first; `attention_missing_time_keeps_stable_order` - `input-no-time` before `running-no-time`; `attention_empty_shows_the_configured_empty_text` - `Nothing needs attention right now.`; `narrow_viewport_shows_detail_over_list` - 1000 wide, detail present -> list false, detail true; `collapsed_list_hides_only_when_a_toggle_exists` - collapsed+toggle -> hidden, collapsed without toggle -> visible; `master_detail_renders_empty_when_detail_is_absent` - `Select a project to see its detail.`; `page_header_renders_optional_slots_only_when_present` - badge absent -> no badge node, badge `catalog` -> node; `settings_card_with_two_rows_has_one_row_divider` - exactly 1.

### Task 7: Read-state patterns
**Files:** create `crates/ui-design/src/patterns/{state_boundary,data_table_page}.rs`, `crates/ui-core/src/read.rs`, `crates/ui-core/tests/read_state.rs`, `crates/ui-design/tests/read_state.rs`.
**Interfaces:** `ReadState<T> { Error(String), Loading, Empty, Ready(T) }` - the one generic read state consumed by every section; `read_state(error: Option<&str>, loading: bool, empty: bool) -> ReadState<()>`; `state_boundary(ui, tokens, &ReadState<T>, content, retry) -> Option<Response>`; `data_table_page(ui, tokens, &TableModel, &ReadState<T>, retry)`.
**Tests (exact):** `error_wins_over_empty` - error `The roster read failed (HTTP 503).` + empty -> `Error`; `loading_wins_over_empty_but_not_error` - loading+empty -> `Loading`, loading+error -> `Error`; `ready_when_no_state_claims` - -> `Ready`; `state_boundary_renders_one_node_per_state` - exactly 4 nodes for the 4 states; `retry_emits_once_per_click` - 2 clicks -> 2 events; `data_table_keeps_caption_and_headers_in_every_state` - caption `Agents · rows`, headers `["Agent","Status"]` in all 4 states; `data_table_skeleton_rows_match_config` - `skeleton_rows = 3` -> 3 skeleton rows.

### Task 8: Agent primitives
**Files:** create `crates/ui-design/src/agents/{mod,types,avatar,attention_badge,agent_card,machine_group,status_dot,roster_state}.rs`, `crates/ui-design/tests/agent_primitives.rs`; modify `crates/ui-design/src/lib.rs`.
**Interfaces:** `initials_for(name: &str) -> String`; `accent_index_for(name: &str, accents: usize) -> usize`; `format_attention_count(count: u32, threshold: u32) -> Option<String>`; `attention_badge(ui, tokens, count, kind) -> Option<Response>`; `agent_avatar(ui, tokens, name, label, size)`; `agent_card(ui, tokens, &AgentRosterItem) -> AgentCardAction`; `machine_group(ui, tokens, name, status, count, collapsed, children)`; `roster_read_state(snapshot, error) -> RosterReadState`.
**Tests (exact):** `avatar_initials_two_words` - `Atlas Prime` -> `AP`; `avatar_single_word_uses_two_letters` - `Atlas` -> `AT`; `avatar_empty_name_is_question_mark` - `""` -> `?`; `avatar_accent_is_stable_and_bounded` - `Atlas` -> 5, `Grey` -> 7, `Atlas` again -> 5 (8 accents); `attention_badge_abbreviates_above_the_threshold` - 120 -> `99+`, 99 -> `99`; `attention_badge_zero_renders_nothing` - 0 -> `None`, 1 -> `Some("1")`; `agent_card_names_status_and_unread` - `Open Atlas, Online, 4 approval needed`; `unreported_card_says_status_not_reported` - `Open Grey, Status not reported`, no unread badge; `machine_group_collapsed_hides_children` - collapsed -> 0 child rows, expanded -> 2; `roster_keeps_snapshot_when_refresh_fails` - snapshot 3 rows + error `network unreachable` -> ready, 3 rows, stale error shown.

### Task 9: Gallery composition and registration
**Files:** create `crates/ui-sections/src/design_system/{mod,section,demo,primitives,patterns,agent_primitives}.rs`; modify `crates/ui-sections/src/lib.rs`; create `crates/ui-sections/tests/design_system.rs`.
**Interfaces:** `design_system_view(&mut ScreenContext<'_>)`; `GalleryState`; `GalleryAction` (`SelectSection`, `SelectTab`, `SelectPageTab`, `Search`, `SelectProject`, `OpenDialog`, `OpenConfirm`, `OpenSheet`, `CloseOverlay`, `ToggleMachine`, `Toast`); `section_index(&CatalogModel) -> Vec<NavEntry>`.
**Tests (exact):** `gallery_renders_the_configured_section_order` - nav labels `["Tokens","Primitives","Patterns","Agent primitives"]`; `gallery_nav_selects_the_clicked_section` - click Patterns -> active `patterns`; `gallery_section_is_registered_but_not_in_the_rail` - registry resolves `design-system`, navigation ids do not contain it; `button_demo_shows_every_configured_variant` - 5 variants + 3 sizes + loading + disabled = 10 button nodes; `disabled_button_refuses_click` - click -> no action; `search_demo_escape_clears_the_query` - `abc` -> `""`; `tab_demo_keeps_one_selection` - click Runs -> tab `runs`, page tab unchanged `agents`; `dialog_demo_opens_and_closes_from_local_state` - open -> node, Escape -> gone; `toast_demo_respects_the_configured_capacity` - 6 pushes, cap 5 -> 5 visible; `gallery_renders_without_an_api_client` - harness built from config, tokens and copy only -> frame summary has no error.

### Task 10: Snapshots, diagnostics and agent stories
**Files:** create `crates/ui-sections/tests/design_system_snapshots.rs`, `rust-frontend/tests/scripts/{gallery_nav,gallery_overlays,gallery_tabs}.json`.
**Interfaces:** `AppHarness` from `ui-verify` (wrapper around the raw `egui_kittest::Harness`); `SnapshotStore`; `phoenix-ui-verify --script` stories.
**Tests (exact):** `gallery_snapshot_matrix_has_no_diagnostics` - all 52 snapshots below produce empty `diagnose` for every configured code; `nav_story_visits_every_section` - clicks each nav entry -> active ids `["tokens","primitives","patterns","agent-primitives"]`; `overlay_story_opens_and_closes_each_overlay` - dialog, confirm and sheet each open then Escape -> all closed; `tabs_story_keeps_one_tab_stop` - after one ArrowRight -> exactly 1 tab stop.

## Snapshot matrix

- Themes: `phoenix-dark`, `phoenix-light` (`config/themes/*.toml`).
- Scales (`pixels_per_point`): `1.0`, `1.5`, `2.0`.
- Viewports: `1400x900` (default window), `1024x768` (master-detail wide/narrow boundary), `960x600` (minimum window).
- Each row is two combinations (one per theme), so 9 rows = 18 core combinations:

| Viewport | Scale | Themes | Suffix |
|---|---|---|---|
| 1400x900 | 1.0 | dark, light | `s100_1400x900` |
| 1400x900 | 1.5 | dark, light | `s150_1400x900` |
| 1400x900 | 2.0 | dark, light | `s200_1400x900` |
| 1024x768 | 1.0 | dark, light | `s100_1024x768` |
| 1024x768 | 1.5 | dark, light | `s150_1024x768` |
| 1024x768 | 2.0 | dark, light | `s200_1024x768` |
| 960x600 | 1.0 | dark, light | `s100_960x600` |
| 960x600 | 1.5 | dark, light | `s150_960x600` |
| 960x600 | 2.0 | dark, light | `s200_960x600` |

- **Tier A, all 18 combinations (36 PNGs):** `gallery_overview`, `gallery_primitives`.
- **Tier B, dark+light at 1.0/1400x900 only (16 PNGs):** `gallery_tokens`, `gallery_patterns`, `gallery_agent_primitives`, `gallery_dialog`, `gallery_confirm`, `gallery_sheet`, `gallery_search_focused`, `gallery_tabs`.
- Naming: the shared `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`; here `<subsystem>` is `design_system` and `<state>` is `{screen}` (for example `design_system/phoenix-dark_1.5_1024x768_primitives.png`). The `s{scale}_{viewport}` suffixes in the table above are the `<scale>_<viewport>` components.
- Policy: threshold `0.6`, max failed pixels `0` from `[verification]`; a failure writes `.new.png` and `.diff.png` and is reviewed, never accepted blindly. Total: **52 golden PNGs**.

## Acceptance criteria

- `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test --workspace` in `rust-frontend/` exits 0 with every design-system test counted (a filter matching nothing is a failure, not a pass).
- `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo run -p ui-verify --bin phoenix-ui-verify -- --config rust-frontend/config/ui.toml --diagnose` exits 0 with no diagnostics from any configured code.
- `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo run -p ui-verify --bin hardcode-audit -- --config rust-frontend/config/ui.toml` reports no findings in `ui-sections/src` or `ui-app/src`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No new `unsafe`, `#[allow]`/`#[expect]`, `unwrap`/`expect`/`panic!`; `cargo clippy --workspace --all-targets -- -D warnings` exits 0.
- All 52 snapshots reviewed against the matrix; no unreviewed `.new.png` remains.

## Soft-coding table

| Value | Owner | Consumer |
|---|---|---|
| Colors, spacing, radius, typography, motion, elevation, focus ring, layout metrics (nav width, swatch size, demo gap) | `config/themes/*.toml` via `TokenSet` (extend `[layout]` at the owner) | every gallery and primitive |
| Section order, token group membership, button variants/sizes, badge tones, statuses, type style names, radius names, tab and page-tab items, attention priority and abbreviation threshold, skeleton rows, sample rows | `config/ui.toml` `[design_system]` | `ui-core::design_system`, `ui-sections::design_system` |
| Every label, caption, note, empty state, error and tooltip | `config/copy.toml` `design.*` | `CopyCatalog::get` |
| Toast capacity | `config/ui.toml` `[limits] toast_capacity` (existing) | gallery toast demo |
| Snapshot dir, script dir, fixture dir, diagnostic codes, threshold, max failed pixels | `config/ui.toml` `[verification]` (existing) | `ui-verify` |
| Read-only paths | `config/ui.toml` `[readonly]` (existing) | readonly guard |

## Foundation integration points

- `UiConfig` - the gallery reads `[design_system]` (added at the owner `ui-core::config`), `[limits]`, `[theme]` and `[verification]`; there is no second config file.
- `TokenSet` - every visual value and the token inventory; `ui-design::tokens` is extended at its owner with name lookup, never redefined or shadowed.
- `CopyCatalog` - every string; a missing key surfaces as `CopyError::Missing { key }`.
- `ScreenContext` - `design_system_view` receives `&mut ScreenContext<'_>` and borrows `ui`, `tokens`, `copy`, `state` and `limits`; it is never stored in a struct.
- `AppHarness` - the kittest wrapper `ui_verify::harness::AppHarness` (`from_config`, `from_parts(config, tokens, copy, state, reader)`) drives flows, diagnostics and snapshots; raw `egui_kittest::Harness` keeps its own name; no bespoke harness.
- `SectionId`/`SectionRegistry` - `design-system` is registered by id; it is deliberately absent from the rail because the old route sits outside the workspace shell.
- `AppState` - `GalleryState` lives in `AppState.design_system`; views emit `GalleryAction` and never mutate business state.
- No module in this subsystem redefines any of these; extensions happen at the named owner and keep the foundation names.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; this plan owns `design-system` (registered but not in the rail).
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
