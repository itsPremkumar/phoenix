# Projects and Workspace Subsystem Plan

**Goal:** Port the Projects and workspace surfaces of the old React app into the egui frontend: the Projects master-detail section, the read-only project inspector, the chat-shell project header/menu/detail panel, the new-project dialog, the bot workspace rail and the agent workspace sheet.

**Architecture:** Three layers. `ui-api` owns typed project reads (list, crew, state, threads, rooms, and the ~20 inspector routes) plus the workspace filesystem client; `ui-core` owns pure logic (list state, shape classification, filters, row merging, staffing, poll policy, floating-menu geometry, view registry, workspace-sheet collection); `ui-sections` owns the views under `projects/`, rendered from `TokenSet` primitives inside `ScreenContext` and exercised by `AppHarness`. Each project section is read independently, and an absent server field stays unknown - never zero, empty or a fabricated default.

**Tech Stack:** egui 0.38 + eframe 0.38, egui_kittest 0.38 for headless tests, serde/toml, and the foundation crates `ui-core`, `ui-design`, `ui-api`, `ui-sections`, `ui-verify`, `ui-app`. No new crate and no new workspace dependency.

**Spec:** Old reference (read-only): `frontend/src/components/sections/ProjectsSection.tsx`, `ProjectInspectorSection.tsx`, `frontend/src/components/chat-shell/{ProjectDetailPanel,ProjectContextHeader,ProjectDropdownMenu,NewProjectDialog,BotWorkspaceRail}.tsx`, `frontend/src/components/WorkspaceSheet.tsx`, `frontend/src/lib/project-inspector.ts`, `frontend/src/lib/workspace-{view,sheet,menu-geometry,fs,api}.ts`. Foundation plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md`.

## Global Constraints

- Soft coding only: no literal color, size, radius, string, route, timeout, limit, list or policy value in view code; every one resolves from `rust-frontend/config/*.toml`. Gateway route paths are the one exception: they are protocol constants owned once in `ui-api`'s routes module, documented there, never repeated in views.
- Rust toolchain 1.99.1 through `rust-frontend/rust-toolchain.toml`.
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors. Tests return `Result` and use `?`.
- No commits: this plan stops at the verification step; the working tree stays uncommitted unless the operator authorizes commits.
- No embedded storage: every read goes through `ui-api`'s HTTP client to the external Phoenix gateway.
- `frontend/` is read-only reference. Nothing in this subsystem edits it; `readonly-guard` proves `git status --porcelain -- frontend` has no new entries against the kickoff baseline in `.superpowers/sdd/frontend-baseline.txt`.

## Review Focus

1. **Unknown vs zero:** a missing counter, roster or room must render as unknown/not reported, never as `0`, "none" or a healthy default.
2. **Out-of-order async reads:** a slow read for project A must never paint rows under project B after a switch.
3. **Inspector partial failure:** one failing Gateway route blanks exactly its panel and states its own reason; every other panel still renders.
4. **Deep-link leakage:** `?project=`/`?panel=`/`?room=` survive a reload of their own view and are dropped when navigating to any other view.
5. **Small viewport and DPI:** floating menus flip and clamp instead of clipping, and text never truncates at scales 1.5/2.0 on the 960x600 minimum window.

## Old-Reference Inventory

| Old file | Behavior this subsystem ports |
|---|---|
| `sections/ProjectsSection.tsx` | Master-detail project list: create form (name, template, instructions, folder, company, constitution/presentation JSON, staffing), summary strip, search + crew/company/bot filters, 15 s background poll, per-project crew/threads/rooms reads, six detail tabs, inline inspector stack, archive/restore/delete, folder set/repair, folder file listing, start conversation and share in room. |
| `sections/ProjectInspectorSection.tsx` | Read-only 17-panel project read: identity, lifecycle state, crew/collaboration, conversations, memory, role context, constitution, decisions, events, locks, handoffs, approvals, checkpoints, War Room aggregate (incl. kill switch), self-config, meta lineage, perpetual daemon. |
| `chat-shell/ProjectDetailPanel.tsx` | Right-hand inspector beside the transcript: project summary, Overview/Conversations/Files/Tasks/Settings tabs, task counters, quick actions, empty state with project picker. |
| `chat-shell/ProjectContextHeader.tsx` | Bot + project chip row, bot > project > conversation breadcrumb, Conversation/Files/Tasks/Knowledge context tabs. |
| `chat-shell/ProjectDropdownMenu.tsx` | Project chip menu: overview, full details, new conversation, existing conversations, files, tasks, settings, switch-project submenu. |
| `chat-shell/NewProjectDialog.tsx` | Modal create: name capped at 128 chars, instructions, folder picker, company select, attach bot as lead. |
| `chat-shell/BotWorkspaceRail.tsx` | Sidebar rail: bot header, project rows with membership from the aggregate read, standalone chats, show more, pin/rename/delete conversation, per-project menu. |
| `components/WorkspaceSheet.tsx` | Agent workspace sheet: Files/Terminal/Browser/Artifacts tabs with counts and per-tab empty sentences, every row traced to a message. |
| `lib/project-inspector.ts` | Typed per-section client for the project routes; `InspectorSection<T>` ok/error; absent is never zero. |
| `lib/workspace-view.ts` | View registry, rail groups, per-view allowed URL params, deep-link builders. |
| `lib/workspace-sheet.ts` | Pure collector: messages -> file changes (with diff stats), browser, terminal, artifacts, total. |
| `lib/workspace-menu-geometry.ts` | Floating panel placement: flip up when room below is short, clamp to viewport margin, cap height. |
| `lib/workspace-fs.ts` | Typed client for `/workspace/fs` list/validate/read/write/mkdir. |
| `lib/workspace-api.ts` | Typed company-workspace plugin client (companies, projects, board, cards, rooms, analytics). The projects plan ports only the read models it consumes; board/card writes belong to the Kanban subsystem. |

## Typed API Models (`ui-api`)

`ui-api/src/projects/models.rs` (one owner; every optional field reflects the wire, no invented defaults):
- `ProjectSummary { id, name, instructions, status: ProjectStatus, folder: Option<String>, company_id: Option<String>, created_at, updated_at, presentation: BTreeMap<String, String> }`
- `ProjectStatus { Active, Archived, Other(String) }` - `Other` keeps a newer Gateway's word verbatim.
- `ProjectAgentInput { name, role }`; `ProjectCreateRequest { name, instructions, agents, folder: Option<String>, company_id: Option<String>, constitution: Option<JsonValue>, presentation: Option<JsonValue> }`; `ProjectPatch { name: Option<String>, instructions: Option<String>, folder: Option<Option<String>>, company_id: Option<Option<String>> }`
- `CrewMember { bot_name, role_in_project, status, current_task_id: Option<String>, blocked_reason: Option<String>, last_activity }`
- `CrewRoom { name, mode, moderator: Option<String>, members: Vec<String>, message_count: Option<u64>, parked: Option<bool> }`
- `CollaborationSettings { orchestration_mode, moderator: Option<String>, max_concurrent_speakers: Option<u32>, mention_policy, auto_handoff: Option<bool>, conflict_policy, lock_policy, require_evidence: Option<bool>, memory_budget_chars: Option<u64>, transcript_digest_n: Option<u32>, standup_interval_turns: Option<u32> }`
- `CrewView { project_id, members, room: Option<CrewRoom>, collaboration, shared_memory, state, active_locks, recent_events, updated_at }`
- `ProjectThread { thread_id, display_name: Option<String>, created_at, updated_at, metadata }`
- `ProjectRoomsView { project_id, rooms: Vec<ProjectRoomRow> }`; `ProjectRoomRow { name, status, member_count }`
- `ProjectStateDigest { project_id: Option<String>, goal, phase, state, arch_version, active_agents: Count, active_tasks: Count, blocked_tasks: Count, completed_tasks: Count, failed_tasks: Count, goals: Count, open_conflicts: Count, pending_approvals: Count, open_risks: Vec<String>, last_verified: Reported<String>, latest_decision: Reported<String>, updated_at }`
- `ProjectMemory`, `ProjectConstitution`, `ProjectContext`, `ProjectDecision`, `ProjectEvent`, `ResourceLock`, `LockAccessRequest`, `LocksView`, `HandoffRecord`, `ProjectApprovalRequest`, `WorkspaceCheckpoint`
- `ProjectRailRow { project_id, name, member_bots: Vec<String>, thread_ids: Vec<String>, pinned: bool }` - membership comes from the aggregate read, not the thread list.
- `ProjectReadError::{PaginationStalled { route }, ... }` - typed per-read failure; a stalled pagination is an error, never an empty page.
- `WarRoomAggregate`, `KillSwitch { active: Option<bool>, reason, paused_bots }`, `SelfConfigStatus`, `MetaLineage`, `PerpetualStatus`
- `ProjectInspection { record, state, crew, conversations, memory, context, constitution, decisions, events, locks, handoffs, approvals, checkpoints, war_room, self_config, meta_lineage, perpetual }`
- `InspectorSection<T> { Ok { data }, Error { route: String, message } }` (adds the route the old client dropped)
- `Reported<T> { Absent, Null, Value(T) }`; `Count { Measured(u64), Unknown }`
- `CompanyRef { company_id, name }`; `CompanyIndex { by_project: BTreeMap<String, Vec<CompanyRef>>, unreadable: Vec<String> }`
- `FsEntry { name, kind, is_dir }`; `FsListResult { path, entries, count, truncated }`; `FsValidateResult { path, exists, readable, writable, inside_root, canonical, read_only_mode }`

## Module Layout

`rust-frontend/crates/ui-core/src/projects/`:
- `mod.rs` - re-exports only.
- `state.rs` - `ProjectListState`, `ProjectDetailState`, `ProjectFilters`, `CreateDraft`, `EditDraft`, `MemberBusy`.
- `shape.rs` - `ProjectShape { Crew, Solo, Empty, Unknown }`, `ShapeCounts`.
- `filter.rs` - `visible_projects`, `project_matches_query` (domain-prefixed; Kanban keeps `matches_query`).
- `rows.rs` - `conversation_rows` (project record + workspace list merge).
- `staffing.rs` - `staff_rows`, `bot_matches_query`.
- `summary.rs` - `ProjectSummaryStrip`, `PartialCount`.
- `poll.rs` - `PollPolicy::decide`, `NoticeTimer`.
- `inspector.rs` - `InspectorPanelId` registry, `SectionSummary`.
- `menu_geometry.rs` - `place_floating_panel`.
- `view_registry.rs` - `WorkspaceViewId`, URL builders/parsers.
- `workspace_sheet.rs` - `collect_workspace_content`.

`rust-frontend/crates/ui-sections/src/projects/`:
- `mod.rs` - `pub use` of the section entry points; registers `SectionId::new("projects")` via `SectionRegistry::register(id, renderer)`.
- `section.rs` - master-detail composition (`projects_section`).
- `list.rs` - filter bar, list rows, summary strip.
- `create_form.rs`, `edit_form.rs`, `folder_picker.rs`.
- `detail.rs` - detail header, tab row, tab dispatch.
- `overview.rs`, `crew.rs`, `work.rs`, `messages.rs`, `operations.rs`, `room.rs`.
- `inspector.rs` - the 17 read-only panels.
- `chat_shell/{mod,context_header,project_dropdown,detail_panel,new_project_dialog,bot_workspace_rail}.rs`.
- `workspace_sheet.rs` - the agent workspace sheet view.

## TDD Task List

Fixtures live under `rust-frontend/tests/fixtures/`. The list fixture holds three projects: `proj-alpha`/"Alpha Research"/active/folder `/work/alpha`; `proj-beta`/"Beta Ops"/archived/no folder/company `northwind`; `proj-gamma`/"Gamma Lab"/active. The crew fixture is `proj-alpha` with members `analyst` (researcher) and `builder` (worker), room `project-alpha-room`, orchestration `moderated`.

### Task 1: Project record and lifecycle models from fixtures
**Files:** Create `ui-api/src/projects/{mod,models}.rs`, `ui-api/tests/projects_models.rs`, fixtures `api/{projects_list,project_state,project_crew,project_threads}.json`; Modify `ui-api/src/lib.rs`.
**Interfaces:** Produces `ProjectSummary`, `ProjectStatus`, `Reported<T>`, `Count`, `ProjectStateDigest`, `CrewMember`, `CrewRoom`, `CollaborationSettings`, `CrewView`, `ProjectThread`.
**Tests:**
- `project_list_fixture_decodes_three_records` - len 3; `[0].id == "proj-alpha"`, `[0].name == "Alpha Research"`.
- `project_status_is_typed` - `[0].status == Active`, `[1].status == Archived`, `[2].status == Active`.
- `optional_folder_stays_absent` - `[1].folder.is_none()`; `[0].folder.as_deref() == Some("/work/alpha")`.
- `state_digest_keeps_absent_and_null_distinct` - `last_verified == Reported::Null`; `latest_decision == Reported::Absent`.
- `missing_task_counter_is_unknown_not_zero` - `active_tasks == Count::Measured(3)`; `failed_tasks == Count::Unknown`.
- `crew_fixture_decodes_members_and_room` - `members.len() == 2`; `room.name == "project-alpha-room"`; `collaboration.orchestration_mode == "moderated"`.
- `thread_display_name_absence_is_kept` - `threads[1].display_name.is_none()`.

### Task 2: Inspector read client with independent sections
**Files:** Create `ui-api/src/projects/{inspector,routes,rooms,fs}.rs`, `ui-api/tests/projects_inspector.rs`, fixtures `api/{project_decisions,project_war_room,company_index,workspace_fs_list}.json`; Modify `ui-api/src/projects/mod.rs`.
**Interfaces:** Consumes `ApiClient` from the foundation. Produces `ProjectInspectorClient::read_all(project_id) -> ProjectInspection`, `ProjectRoutes` path constants, `ProjectRoomsClient`, `WorkspaceFsClient`, `FolderCheck { InsideRoot, OutsideRoot, Missing, Unreadable }`.
**Tests:**
- `one_failed_section_does_not_blank_the_rest` - decisions reader returns an error; `inspection.decisions == Error { route: "/projects/proj-alpha/decisions", .. }` and `inspection.events` is `Ok`.
- `kill_switch_missing_is_not_reported` - war-room fixture has no `kill_switch`; `kill_switch.active == None`.
- `thread_pagination_reports_a_repeating_boundary` - two 500-row pages with the same boundary -> `Err(ProjectReadError::PaginationStalled)`.
- `fs_validate_outside_root_is_a_typed_refusal` - `inside_root: false` -> `FolderCheck::OutsideRoot`.
- `company_index_keeps_unreadable_companies` - `unreadable == ["northwind"]`; `by_project.len() == 1`.

### Task 3: Project list state, shape classification and filters
**Files:** Create `ui-core/src/projects/{mod,state,shape,filter,summary}.rs`, `ui-core/tests/projects_state.rs`; Modify `ui-core/src/lib.rs`.
**Interfaces:** Consumes `ui-api::projects::ProjectSummary`, `CrewMember`. Produces `ProjectListState`, `ProjectFilters`, `ProjectShape`, `ShapeCounts`, `ProjectSummaryStrip`, `PartialCount { known, unknown }`.
**Tests:**
- `shape_unknown_while_the_roster_reads` - loading -> `Unknown`.
- `shape_unknown_when_the_roster_read_failed` - error -> `Unknown`.
- `shape_empty_solo_crew_by_member_count` - 0 -> `Empty`, 1 -> `Solo`, 2 -> `Crew`.
- `search_matches_name_or_id_case_insensitively` - query `" ALPHA "` -> `["proj-alpha"]`; `"proj-beta"` -> `["proj-beta"]`.
- `crew_filter_keeps_pending_unknown_and_drops_settled_unknown` - loading unknown kept; settled unknown dropped.
- `summary_is_unknown_while_loading` - `summary.projects == None`.
- `summary_counts_partial_crews` - 2 crew + 1 unknown -> `PartialCount { known: 2, unknown: 1 }`.

### Task 4: Conversation rows, staffing and refresh policy
**Files:** Create `ui-core/src/projects/{rows,staffing,poll}.rs`, `ui-core/tests/projects_rows.rs`.
**Interfaces:** Produces `conversation_rows(recorded: &[ProjectThread], workspace: &[ThreadRow]) -> Vec<ProjectConversationRow>`, `staff_rows`, `PollPolicy::decide`, `NoticeTimer`.
**Tests:**
- `conversation_rows_prefer_the_project_record_bot_binding` - recorded `analyst` wins over workspace `builder`.
- `conversation_rows_append_workspace_only_rows` - len 3; the extra row has `recorded == false` and title `"Untitled"`.
- `conversation_rows_sort_newest_first` - updated_at order yields `["thread-002", "thread-001", "thread-003"]`.
- `staff_rows_match_handle_or_display_name` - query `"data"` matches handle `data-analyst` and display `Data Analyst`.
- `staff_rows_stage_selected_agents_first` - selected `["builder"]` -> order `["builder", "analyst"]`.
- `background_poll_is_skipped_while_editing_or_creating` - `PollDecision::Skip`.
- `background_poll_does_not_stack` - in-flight -> `Skip`.
- `notice_clears_after_the_configured_ttl` - at 4000 ms with ttl 4000 -> `None`.

### Task 5: Floating menu geometry and view deep links
**Files:** Create `ui-core/src/projects/{menu_geometry,view_registry}.rs`, `ui-core/tests/projects_geometry.rs`.
**Interfaces:** Produces `PanelGeometryInput`, `PanelGeometry`, `place_floating_panel`, `WorkspaceViewId`, `workspace_view_from_search`, `workspace_view_url`, `workspace_view_url_for`, `project_view_url`, `board_view_url`, `room_view_url`, `company_view_url`, `bot_detail_url`.
**Tests:**
- `panel_opens_up_when_room_below_is_under_threshold` - trigger `{top: 800, bottom: 830, left: 1200}`, viewport `1280x900`, natural height 400 -> `PanelGeometry { top: 394, left: 1016, max_height: 400, opens_up: true }`.
- `panel_clamps_left_to_the_viewport_margin` - trigger left 2 -> left `8`.
- `panel_height_is_floored_for_a_tiny_viewport` - trigger `{top: 10, bottom: 20}`, viewport `320x180`, natural 400 -> `max_height == 200`.
- `project_view_url_carries_only_the_project_param` - `project_view_url("proj-alpha") == "/?view=projects&project=proj-alpha"`.
- `unknown_view_falls_back_to_chat` - `workspace_view_from_search("?view=nope") == WorkspaceViewId::Chat`.
- `foreign_query_param_is_dropped_on_navigation` - `workspace_view_url_for(Projects, "/", {project: "proj-alpha", room: "r1"}) == "/?view=projects&project=proj-alpha"`.

### Task 6: Workspace sheet collector
**Files:** Create `ui-core/src/projects/workspace_sheet.rs`, `ui-core/tests/workspace_sheet.rs`, fixture `api/workspace_sheet_messages.json`.
**Interfaces:** Produces `WorkspaceContent`, `WorkspaceFileChange`, `WorkspaceArtifactRow`, `collect_workspace_content(&[ChatMessage]) -> WorkspaceContent`.
**Tests:**
- `only_renderable_rows_are_counted` - 1 file write, 1 terminal, 1 search (unclassified), 1 artifact -> `files == 1`, `terminal == 1`, `browser == 0`, `artifacts == 1`, `total == 3`.
- `file_path_prefers_the_file_path_argument` - args `{file_path: "a.rs", path: "b.rs"}` -> `"a.rs"`.
- `completed_call_with_a_diff_counts_added_and_removed` - `added == 4`, `removed == 2`, `has_diff == true`.
- `in_flight_call_has_no_diff` - `has_diff == false`, `added == 0`, `removed == 0`.

### Task 7: Projects section list surface
**Files:** Create `ui-sections/src/projects/{mod,section,list}.rs`, `ui-sections/tests/projects_list.rs`; Modify `ui-sections/src/lib.rs`.
**Interfaces:** Consumes `ScreenContext<'_>`, `TokenSet`, `CopyCatalog`, `ProjectListState`. Produces `projects_section(ctx: &mut ScreenContext<'_>)` and `SectionId::new("projects")` registration.
**Tests** (kittest `AppHarness`): `lists_the_three_fixture_projects`; `empty_state_names_the_create_action` (copy `projects.empty.title == "No projects yet"`, hint `"Create one above, then move conversations into it."`); `failed_list_read_shows_retry_not_empty` (copy `projects.list.unavailable` node present, no empty-state node); `selecting_a_project_opens_its_detail` (click "Alpha Research" -> header `"Project: Alpha Research"`).

### Task 8: Create and edit project forms
**Files:** Create `ui-sections/src/projects/{create_form,edit_form,folder_picker}.rs`, `ui-sections/tests/projects_forms.rs`.
**Interfaces:** Produces `CreateDraft`, `EditDraft`, `FolderPickerState`; calls the `ui-api` project write methods through a `ProjectsService` trait so tests use a recorded fake.
**Tests:** `create_is_disabled_for_an_empty_name`; `create_is_disabled_at_129_chars_and_enabled_at_128`; `malformed_constitution_json_names_the_field` (`"Constitution: expected a JSON object"`); `folder_outside_the_roots_is_refused_before_any_write` (zero write calls, refusal copy shown); `template_apply_does_not_stomp_typed_instructions` (instructions unchanged once touched).

### Task 9: Project detail tabs and operations
**Files:** Create `ui-sections/src/projects/{detail,overview,crew,work,messages,operations,room}.rs`, `ui-sections/tests/projects_detail.rs`.
**Interfaces:** Consumes `ProjectDetailState`, `CrewView`, `ProjectThread`, `ProjectRoomsView`. Produces `detail_view`, `DetailTab`, `RoomAction`.
**Tests:** `detail_tabs_follow_the_configured_order` (`["overview", "crew", "details", "work", "messages", "operations"]`); `work_tab_distinguishes_empty_from_unreadable` (error copy present, no "Empty" node); `messages_tab_unknown_crew_is_not_no_room` (copy `projects.messages.crew_unknown`); `delete_requires_confirmation_naming_the_project` (title `Delete project "Alpha Research"?`); `archive_moves_the_project_out_of_the_active_filter`.

### Task 10: Read-only project inspector
**Files:** Create `ui-sections/src/projects/inspector.rs`, `ui-sections/tests/projects_inspector.rs`.
**Interfaces:** Consumes `ProjectInspection`, `InspectorPanelId`. Produces `inspector_view`, `PROJECT_PANELS`.
**Tests:** `panel_registry_matches_the_deep_link_parser`; `each_panel_renders_from_its_own_read` (decisions failed, events panel still shows 2 events); `kill_switch_not_reported_is_not_off` (badge `"not reported"`, never `"not engaged"`); `unknown_count_renders_a_dash_not_zero` (`"—"`); `constitution_absent_is_not_an_empty_constitution` (copy `projects.inspector.constitution_absent`).

### Task 11: Chat-shell project context
**Files:** Create `ui-sections/src/projects/chat_shell/{mod,context_header,project_dropdown,detail_panel,new_project_dialog}.rs`, `ui-sections/tests/projects_chat_shell.rs`.
**Interfaces:** Consumes `ProjectSummary`, `ProjectThread`, `BotProfile`, `CopyCatalog`. Produces `ProjectContextHeaderProps`, `ProjectDropdownState`, `ProjectDetailPanelState`, `NewProjectDraft`.
**Tests:** `project_chip_names_standalone_when_no_project_is_selected` (`"Standalone Chat"`); `switching_projects_updates_the_active_project` (click "Beta Ops" -> `"proj-beta"`); `files_item_is_hidden_in_a_project_row`; `new_project_dialog_disables_submit_past_the_name_limit`; `new_project_dialog_sends_the_selected_bot_as_lead` (`agents == [{name: "analyst", role: "lead"}]`); `breadcrumb_reports_an_unresolved_project_honestly` (copy `projects.breadcrumb.unresolved`).

### Task 12: Bot workspace rail and workspace sheet
**Files:** Create `ui-sections/src/projects/chat_shell/bot_workspace_rail.rs`, `ui-sections/src/projects/workspace_sheet.rs`, `ui-sections/tests/projects_rail.rs`.
**Interfaces:** Consumes `WorkspaceContent`, `ProjectRailRow`, `ThreadSummary` (from `ui-api`, owned by the chat plan; no local `ThreadRow`). Produces `BotWorkspaceRailProps`, `WorkspaceSheetProps`.
**Tests:** `rail_lists_standalone_chats_before_project_rows`; `show_more_reveals_the_next_page` (6 -> 12 rows at `rail_row_limit = 6`); `membership_comes_from_the_aggregate_read_not_the_thread_list` (a project with no threads still appears under its member bot); `workspace_sheet_badges_match_the_collected_rows` (tab counts 1/1/0/1, header total 3).

### Task 13: Snapshots, diagnostics and policy gates
**Files:** Create `ui-sections/tests/projects_snapshots.rs`, `tests/scripts/projects_flows.json`, `tests/fixtures/screens/{projects_clean,projects_bad_unnamed}.rs`; Modify `config/ui.toml` (the `[projects]` block below).
**Interfaces:** Consumes `AppHarness`, `SnapshotStore`, `diagnose`, `audit_source`; `SnapshotResult::Matched` and `DiagnosticCode::UnnamedControl` are consumed from `ui-verify` and are not redefined here.
**Tests:** `snapshot_matrix_is_complete` (48 snapshots, each `SnapshotResult::Matched`); `diagnose_projects_clean_screen_is_empty`; `diagnose_reports_the_unnamed_control_in_the_bad_fixture` (`== [DiagnosticCode::UnnamedControl]`); `audit_source_reports_no_findings_in_projects_modules`.

## Snapshot Matrix

Every combination is rendered for four screens - `projects_list`, `project_detail_overview`, `project_inspector`, `project_menu_open` - and named by `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"` (here `projects/{theme}_{scale}x_{width}x{height}_{screen}.png`):
- Themes: `phoenix-dark`, `phoenix-light`.
- Scales: `1.0`, `1.5`, `2.0`.
- Viewports: `1400x900` (configured window default) and `960x600` (configured minimum window).
- Total: 2 themes x 3 scales x 2 viewports x 4 screens = 48 golden images under `rust-frontend/tests/snapshots/projects/`.

## Acceptance Criteria

- `cargo test --workspace` is green in `rust-frontend/`, including all tasks above and the foundation suites.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` is clean on `projects_clean`; the bad fixture reports exactly its one intended code.
- `hardcode-audit --config rust-frontend/config/ui.toml` reports zero findings in the new projects modules.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

## Soft-Coding Table

| Value | Owner |
|---|---|
| `projects.refresh_interval_ms = 15000`, `projects.notice_ttl_ms = 4000` | `config/ui.toml` |
| `projects.thread_page_size = 500`, `projects.event_feed_limit = 1000` | `config/ui.toml` |
| `projects.name_max_chars = 128`, `projects.role_max_chars = 64` | `config/ui.toml` |
| `projects.rail_row_limit = 6`, `projects.fs_list_max = 500`, `projects.fs_read_max_bytes = 262144` | `config/ui.toml` |
| `projects.menu.{width_px = 256, gap_px = 6, viewport_margin_px = 8, min_height_px = 200, flip_threshold_px = 240}` | `config/ui.toml` |
| `projects.detail_tabs = ["overview","crew","details","work","messages","operations"]`, `projects.shape_filters = ["all","crew","solo","empty"]` | `config/ui.toml` |
| Gateway route path templates | `ui-api/src/projects/routes.rs` (documented protocol constants) |
| Host and port | `EndpointConfig` resolved through `ApiSettings` |
| Every user-visible label, empty state, error and noun (`projects.*`, `chat.project.*`, `workspace.sheet.*`) | `config/copy.toml` |
| Colors, spacing, radius, type scale, motion | `config/themes/phoenix-{dark,light}.toml` |

## Foundation Integration Points

- `UiConfig` - read `api`, `limits` and the new `projects` block; the section never re-declares timeouts, page sizes or caps.
- `TokenSet` - all colors, spacing, radius and typography for rows, chips, badges, panels and menus come from `ui_design::tokens`.
- `CopyCatalog` - every string through dotted keys; a missing key is a typed `CopyError::Missing`, not a fallback literal.
- `ScreenContext<'_>` - the section signature is `projects_section(ctx: &mut ScreenContext<'_>)`; no global state or second context type.
- `AppHarness` - all interaction and snapshot tests use `ui_verify::harness::AppHarness` (`from_config`, `from_parts(config, tokens, copy, state, reader)`) plus `egui_kittest` queries, never a bespoke test driver; raw `egui_kittest::Harness` keeps its own name.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; this plan owns `projects`.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
- `ui-design` primitives - buttons, badges, tabs, search fields, modals and toolbars come from the foundation primitives; this subsystem adds no second widget vocabulary.
