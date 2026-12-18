# Team Ops, Workforce, Company and Groups Subsystem Plan - Phoenix Rust Frontend (egui)

> Subsystem 7 of the Task 12 rollout. Parent plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md`. The old frontend is read-only reference.

**Goal:** Port the Team Ops console, the Workforce queue page, the Company hub and the Groups rooms surface to egui in `rust-frontend/`, preserving every honesty rule of the React app - unknown is never off, an unread value is never zero, a failed read is never an empty list - and soft-coding every value.

**Architecture:** `ui-api` owns the wire models and endpoint calls over the foundation `ApiClient`. `ui-core` owns the pure derivations in `crates/ui-core/src/workforce/` (read states, kill-switch and pause views, org chart and audit rows, worker fleet windows, swarm lifecycle, company directory/overview/workforce projections, group tree and roster, group profile, coordination, activity, mention palette, avatar) plus `WorkforceState`, the one state object the views mutate. `ui-sections` renders each surface from `ui_design` primitives under `crates/ui-sections/src/workforce/`, registered as `SectionId::new("workforce")`. Views never compute a number or sentence they display: every count, label and disclosure comes from a tested `ui-core` function.

**Tech Stack:** egui 0.38, eframe 0.38, egui_extras 0.38, egui_kittest 0.38 (Harness, snapshots), Rust 1.99.1 (edition 2024), serde + serde_json + toml from the foundation workspace. No new runtime dependencies.

**Spec:**
- Old reference (read-only): `frontend/src/components/sections/{TeamOpsSection,WorkforceSection,CompanySection,GroupTreeSidebar,GroupProfilePanel,GroupCoordinationPanel,GroupActivityPanel}.tsx`, `frontend/src/components/groups/MentionComposer.tsx`, `frontend/src/lib/{groups-*,group-*,company,company-directory,teamops,teamops-progress,swarm-structure-view,workforce,inbox,agent-mentions}.ts`.
- Foundation plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md` - Global Constraints, File Structure, Soft-Coding Policy, Tasks 1-8 and Task 12 row 7.

**Global Constraints**
- Soft coding only: every color, size, string, route, endpoint, timeout, limit, retry ladder, reason text and feature list resolves from `rust-frontend/config/*.toml`; structural literals (enum/type names, TOML keys, HTTP verbs, fixture names) are named constants documented where non-obvious.
- Rust 1.99.1, edition 2024; the `rust-frontend` workspace lints apply (`unsafe_code = "forbid"`; `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented` denied).
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors; tests return `Result` and use `?`.
- `frontend/` stays untouched; the readonly guard must stay clean.
- No commits are made by this subsystem; commit steps run only when the operator authorizes them. Cargo commands run with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

**Review Focus (5 risks)**
1. **Honest absence** - an unknown kill switch must never paint OFF, a null count must never render 0, and a failed read must never render as an empty list ("nobody is working" and "we could not ask" are opposite claims).
2. **Count integrity** - direct and effective membership travel together; a header that says "3 members" over six visible bots is a fabricated count, not a rounded one.
3. **Crash versus slowness** - `crashed` and `unresponsive` keep distinct tones, and reclaim is offered only for an orphaned claim whose holder is confirmed crashed; a slow agent may be mid-tool-call.
4. **Stale reads and live freshness** - a late response for the previous company or room must not overwrite the current selection, and a green LIVE badge over a five-minute-old snapshot is the exact lie `lastReadView` exists to catch.
5. **Mutating actions** - kill switch, pause/resume, handoff, promote/terminate, archive/delete, claim create/release/reclaim and group profile saves must confirm, render the Gateway's verbatim refusal and never paint success optimistically.

## Old-Reference Inventory

`frontend/src/components/sections/TeamOpsSection.tsx` - tabbed ops console (groups, workers, inbox, swarms, arena, jobs, company): summary strip, kill switch, pause/resume, handoff, bot matching, org chart, audit events, worker fleet, swarm lifecycle.
`frontend/src/components/sections/WorkforceSection.tsx` - seven-queue page (War Room, Inbox, Presence, Curator, Automation, Oversight, Insights) with queue filter and per-panel read states.
`frontend/src/components/sections/CompanySection.tsx` - company portfolio (two directories), summary strip, hub with six panels (Overview, Workforce, Projects, Board, Messages, Settings), deep-link mapping and archive confirm.
`frontend/src/components/sections/GroupTreeSidebar.tsx` - nested group forest, busy/unread badges, both membership counts, subtree errors, new-subgroup form, breadcrumbs.
`frontend/src/components/sections/GroupProfilePanel.tsx` - group charter read-only by default: profile, links, goals, project binding, clone; every block has its own edit control.
`frontend/src/components/sections/GroupCoordinationPanel.tsx` - live room coordination: activity/health axes, claims board, reconcile vs reclaim, assignment form, poll freshness, room discovery retry ladder.
`frontend/src/components/sections/GroupActivityPanel.tsx` - live activity read: urgent-first agent rows, crash evidence, overlapping claims, unclaimed-after-stop subjects.
`frontend/src/components/groups/MentionComposer.tsx` - `@` composer: roster-only palette, server mention preview with chips, routing line, send.
`frontend/src/lib/groups-tree.ts` - TreeNode/RoomScope/RoomRoster/Breadcrumb/TreeEntry, `buildTree`, `flattenTree`, `visibleTreeNodes`, `subtreeRooms`, `membershipHeadline`, `acceptsSubgroups`, `breadcrumbText`, `rosterBuckets`, state label/tone.
`frontend/src/lib/groups-profile.ts` - profile/links/goals/project-link/clone/pin/thread/search/receipts/typing/SSE/mention-preview network layer; failed reads throw.
`frontend/src/lib/groups-profile-model.ts` - PROFILE_FIELDS, profile completion/headline, `safeHref`, `linksByType`, goal summary, readers summary, typing headline, unread count, bounded event append.
`frontend/src/lib/group-coordination.ts` - coordination/claim/release/reclaim/reconcile/tree calls; release defaults to `supervisor`; reconcile is evidence, reclaim is a decision.
`frontend/src/lib/group-coordination-model.ts` - activity/claim vocabulary, badges, reclaim affordance, room headline, urgency order, claims by subject, assignment draft/problems/warnings/receipt, expiry view, duration label, poll freshness.
`frontend/src/lib/group-activity.ts` - RoomActivity normalization, tone map, urgency rank, conflict rows, available subjects, activity and membership headlines.
`frontend/src/lib/group-avatar.ts` - deterministic FNV-1a glyph from the room name plus the "generated, not stored" title.
`frontend/src/lib/company.ts` - Company OS client and models (Charter, CompanySummary, Overview, Metrics, Health, WorkSummary, RosterDrift, CostStatus, LoopState, Rituals, Employment, OrgUnit, Role, Approval, WorkItem, ProjectLink, GroupLink, TickRecord); absent numbers normalize to null.
`frontend/src/lib/company-directory.ts` - shared directory row for the two registries and `companyStatusTone` (unknown is gray, never green).
`frontend/src/lib/teamops.ts` - group rooms/roster/messages, workers/fleet/leases, swarms/progress/actions/messages, company status/KPIs, org chart, kill switch, pause/resume, handoff, bot matching, org events.
`frontend/src/lib/teamops-progress.ts` - swarm progress view derivation consumed by the Team Ops swarm tab.
`frontend/src/lib/swarm-structure-view.ts` - swarm structure/telemetry view and mode badge.
`frontend/src/lib/workforce.ts` - War Room snapshot, inbox DMs, presence, project state, curator, blueprints, benchmark suites, insights, approvals, council cases, self-config, meta lineage, perpetual daemon, reported lists.
`frontend/src/lib/inbox.ts` - roster agent registration and DM inbox helpers behind the Team Ops roster and MentionComposer.
`frontend/src/lib/agent-mentions.ts` - mention grammar helpers (`findMentionAtCaret`, `filterMentionRows`, `applyMention`) consumed, not re-implemented.
`frontend/src/components/companies/*` - CompanySummaryStrip, CompanyOverviewPanel, CompanyBoardPanel, CompanyMessagesPanel, CompanySettingsPanel, company-state (Chip, Tile, MeasuredCount, StateDot, ReadState), company-tabs.
`frontend/src/components/workspace/CompanyWorkspacePanel.tsx` - workspace-registry company directory and navigation requests.
`frontend/src/components/common/CompanyDirectoryCard.tsx` - one directory row.
`frontend/src/lib/{server-reasons,time,use-async-read,http}.ts` - reason extraction, time stamps, retaining read lifecycle, request error wrapping.

## Typed API Models (`ui-api`)

- `GroupRoom` - `name`, `members`, `status`, `mode: Option<String>`, `moderator: Option<String>`; `GroupRoster` - `room: Option<String>`, `effective`/`direct: Option<Vec<String>>`, `direct_count`/`effective_count: Option<u32>`.
- `GroupTreeNode` - owned by `ui-core::workforce` (this plan); wire shape at `ui-api::models::groups` consumed by the Messages and War Room plans: `room_id`, `name`, `topic`, `summary`, `project_id: Option<String>`, `mode`, `moderator: Option<String>`, `message_count`, `created_at`/`updated_at: Option<String>`, `scope`, `child_count`, `direct_count`/`effective_count: Option<u32>`.
- `RoomScope` - `room_id`, `parents`, `authority_parent: Option<String>`, `path`, `depth`, `state: Option<RoomState>`, `inbound`, `outbound`, `max_hop`, `mark_relayed`; `RoomState` - `Draft | Active | Parked | Archived | Dissolved | Unknown(String)` (unknown words render verbatim).
- `RoomRoster` - `room_id`, `direct`, `rule_matched`, `inherited`, `inherited_from: BTreeMap<String, Vec<String>>`, `rule_sources: BTreeMap<String, Vec<String>>`, `excluded`, `expired`, `effective`, `effective_count`, `direct_count`, `scope`, `rules`; `MembershipRule` - `id`, `field`, `op`, `value`, `enabled`, `label`; `Breadcrumb` - `room_id`, `name`, `path`, `depth`, `inherited_count`.
- `GroupProfile` - `name: Option<String>`, `topic`/`description`/`purpose`/`category`/`avatar_url`/`banner_url`/`avatar_color`/`created_by: Option<String>`, `goals: Vec<Value>`, `tags: Vec<String>`, `valid_categories: Vec<String>`.
- `GroupLink` - `link_id`, `room_id: Option<String>`, `label`, `url`, `link_type: Option<String>`, `icon: Option<String>`, `position: Option<u32>`, `created_at`; `GroupLinkList` - `room`, `links`, `count`, `valid_types`.
- `GroupGoal` - `goal_id`, `title`, `description: Option<String>`, `status`/`state: Option<String>`, `progress: Option<f64>`, `created_at`, `completed_at: Option<String>`; `ProjectLink` - `project_id`, `project_name: Option<String>`, `project_type: Option<String>`.
- `MentionPreviewResponse` - `text`, `spans`, `targets`, `unresolved`, `resolved_handles`, `resolvedHandles`, `ok`, `human_line`, `mode: Option<String>`, `moderator: Option<String>`, `next_speakers: Vec<String>`; `MentionSpan` - `start`, `end`, `raw`, `kind`, `body`; `MentionTarget` - `kind`, `selector`, `resolved`, `via`; `MentionUnresolved` - `raw`, `reason`.
- `RoomCoordination` - `ok`, `room`, `project_id: Option<String>`, `agents`, `count`, `by_activity`, `by_tone`, `claims`, `live_claim_count`, `conflicts`, `orphaned`, `direct_count: Option<u32>`, `effective_count`.
- `AgentActivity` - `bot_name`, `activity`, `detail`, `tone`, `since`, `run_id: Option<String>`, `claim_ids`, `held_paths`, `health: Option<String>`, `last_heartbeat_at: Option<f64>`, `attributed_by`, `room_name: Option<String>`, `evidence`.
- `WorkClaim` - `claim_id`, `room_name`, `holder`, `kind`, `subject`, `intent`, `project_id: Option<String>`, `run_id: Option<String>`, `detail`, `created_at: f64`, `renewed_at: f64`, `expires_at: f64`, `state`, `orphaned_at: Option<f64>`, `orphan_evidence: Option<Value>`, `live: bool`.
- `SoftConflict` - `subject`, `kind`, `holders`, `claim_ids`, `reasons`, `states: BTreeMap<String, ActivityState>`, `reclaimable`, `dead_holder: Option<String>`, `detail`.
- `RoomActivity` - `room`, `agents`, `count: Option<u32>`, `by_activity`, `by_tone`, `claims`, `live_claim_count: Option<u32>`, `conflicts`, `orphaned`, `members`, `direct_count: Option<u32>`, `effective_members`, `effective_count: Option<u32>`.
- `WorkerLiveness` - `id`, `name`, `role`, `state`, `liveness`, `last_heartbeat_at: Option<String>`, `seconds_since_heartbeat: Option<f64>`, `dispatchable`, `paused_reason: Option<String>`; `WorkerFleet` - `workers`, `summary` (`reported`, `online_heartbeat`, `stale_heartbeat`, `liveness_unknown`, `limit: Option<u32>`, `truncated: Option<bool>`), `stale_after_seconds: Option<u32>`.
- `KillSwitchState` - `active: Option<bool>`, `detail`, `reason: Option<String>`, `paused_count: Option<u32>`; `Swarm` / `SwarmProgress` - owned here at `ui-api::models::swarm` (`Swarm` - `id`, `objective`, `status`, `mode: Option<String>`, `max_concurrency: Option<u32>`, `member_limit: Option<u32>`, `progress: Option<SwarmProgress>`, `quality_score: Option<f64>`, `terminal_reason: Option<String>`, `revision: Option<u32>`; progress counters `Option<u32>`), and the Swarm view plan consumes them.
- `SwarmCostProjection` - `projected_tasks`, `projected_wall_seconds`, `projected_serial_seconds`, `estimated_speedup: Option<f64>`, `wall_budget_seconds: Option<f64>`, `wall_budget_exceeded: Option<bool>`, `tool_budget_calls`/`projected_tokens`/`projected_tool_calls: Option<u64>`, `max_concurrency`, `estimate_method`, `basis`.
- `CompanySummary` - `company_id`, `name`, `archetype`, `description`, `state`, `charter: Charter`, `created_at`, `updated_at`; `Charter` - `mission`, `vision`, `values`, `constraints`, `autonomy_tier`, `budget_daily_usd: Option<f64>`, `budget_total_usd: Option<f64>`, `currency`.
- `Overview` - `company` (CompanySummary + `roles`, `units`, `employments`, `accountabilities`, `objectives`, `projects`, `work_items`, `groups`, `schedules`, `approvals`, `loop_policy`, `cost`), `metrics`, `health`, `work`, `workforce`, `cost`, `loop`, `rituals`, `approvals`, `invariants_ok`, `invariant_problems`.
- `Metrics` - `headcount`, `active_headcount`, `project_count`, `active_project_count`, `open`/`blocked`/`in_review`/`completed_work_items`, `room_count`, `schedule_count`, `objective_count`, `pending_approvals`, `health_percent: Option<f64>`, `health_basis`, `measured_at: Option<f64>`.
- `Employment` - `employment_id`, `agent_handle`, `employment_type`, `status`, `role_id: Option<String>`, `unit_id: Option<String>`, `reports_to_handle: Option<String>`, `backup_agent_handle: Option<String>`, `performance_score: Option<f64>`, `performance_basis`, `last_review_at: Option<f64>`; `OrgUnit` - `unit_id`, `name`, `kind`, `parent_unit_id: Option<String>`, `lead_agent_handle: Option<String>`, `purpose`.
- `Role`, `Approval`, `WorkItem`, `ProjectLink`, `GroupLink`, `Accountability`, `ScheduleLink`, `Objective`, `KeyResult` - the fields read by the hub today, with every optional numeric kept `Option`.
- `Health` - `health_percent: Option<f64>`, `basis`, `reason: Option<String>`; `WorkSummary` - `reachable`, `error: Option<String>`, `measured: Option<bool>`, `total`/`open`/`ready`/`blocked`/`in_review`/`done`/`unassigned`/`items_missing_dod: Option<u32>`; `RosterDrift` - `employment_count`, `active_employment_count`, `missing_profile_count`, `missing_profiles`, `unassigned_bot_count`, `unassigned_bots`, `measured: Option<bool>`; `CostStatus` - `spent_today_usd`/`budget_daily_usd`/`budget_total_usd`/`utilization_percent: Option<f64>`, `basis`, `measured_run_count`, `last_measured_at: Option<f64>`.
- `PresenceMember` - `bot_name`, `status`, `role_in_project`, `current_task_id: Option<String>`, `blocked_reason: Option<String>`; `DMInboxMessage` - `delivery_id`, `sender`, `recipient`, `body`, `status`, `created_at: f64`.
- `CuratorReport` - `tiers`, `recent`; `WarRoomSnapshot` - `project_id`, `phase`, `open_conflicts`, `pending_handoffs`, `recent_events`, `status: Option<String>`, `members: Option<Vec<WarRoomMember>>`, `active_locks: Option<Vec<Value>>`, `events: Option<Vec<Value>>`, `kill_switch: Option<KillSwitchState>`, plus the optional cost/standup/contract/checkpoint/leaderboard/canary/lineage/claim/RSI/trajectory fields.

## Module Layout

```
crates/ui-core/src/workforce/
  mod.rs                 WorkforceState, WorkforceTab (TeamOps | Queues | Company | Groups), re-exports
  read_guard.rs          consumes ui_core::read::ReadState<T> (design-system owner); OptionalReadState, latest-read sequence guard
  honesty.rs             text_of, number_field, row_key, describe_server_value, reported_list, format_count
  teamops_summary.rs     KillSwitchView, BotPauseView, SummaryTile, team_ops_summary, bot_initials
  org_chart.rs           OrgChartGroup/Row, org_chart_groups, visible_org_groups, org_event_rows, match_bots_rows
  workers.rs             WorkerLiveness/Fleet projections, heartbeat_text, worker filter, virtual window
  ../swarm/              shared swarm domain owned by this plan: `mod.rs`, `progress.rs` - Swarm/SwarmProgress, SwarmProgressView, swarm_progress, swarm_progress_label, is_terminal_swarm_status, has_refreshable_swarms, is_restart_recoverable (consumed by the Swarm view plan)
  swarms.rs              SwarmAction, swarm_actions and the Team Ops swarm tab views over the shared domain
  company_directory.rs   CompanyDirectoryEntry, company_os_entry, workspace_company_entry, company_status_tone
  company_overview.rs    Overview projections, health_label/tone, usd, tick_tone, tab_for_request, summary_facts
  company_workforce.rs   unit_name, roster grouping, available bots, missing profiles, hire validation, confirm copy
  company_queues.rs      queue catalog/filter, presence picker, inbox delivery, war-room reported lists, curator tones
  groups_tree.rs         GroupTreeNode/RoomScope/RoomRoster, build/flatten/visible, subtree, headlines, roster buckets
  groups_profile.rs      GroupProfile/Link/Goal, completion, headline, safe_href, links_by_type, goal summary, readers, typing
  groups_coordination.rs ActivityState, AgentActivity, WorkClaim, SoftConflict, badges, reclaim, assignment, expiry
  groups_activity.rs     RoomActivity normalization, tones, urgency, headlines, conflict rows
  groups_mention.rs      mention rows from the roster, routing line, clipped span chips
  groups_avatar.rs       deterministic FNV-1a glyph from the room name

crates/ui-sections/src/workforce/
  mod.rs                 register() -> SectionRenderer for SectionId::new("workforce"); inner tab strip
  team_ops.rs            summary strip, kill switch card, pause/resume, handoff, match, org chart, audit events
  worker_fleet.rs        searchable virtualized worker inventory
  swarms.rs              swarm list, mode picker, lifecycle verbs, progress
  arena.rs, jobs.rs      arena host; MCP tasks and jobs with cancel
  company/mod.rs         portfolio list/detail shell, deep-link requests, new company form
  company/hub.rs         company hub header and six-panel contract
  company/overview.rs, projects.rs, board.rs, messages.rs, settings.rs
  groups/mod.rs          room shell: tree sidebar, transcript, composer, profile/coordination/activity panels
  groups/tree.rs         GroupTreeSidebar, NewSubgroupForm, GroupBreadcrumbs
  groups/profile.rs, coordination.rs, activity.rs, mention.rs   room panels + MentionComposer
  queues/mod.rs          Workforce queues page: warroom, inbox, presence, curator, automation, oversight, insights
```

## TDD Tasks

### 1. Group tree, roster buckets and derived avatar
**Files:** create `rust-frontend/tests/fixtures/api/groups_tree.json`, `api/groups_roster.json`; `crates/ui-api/src/models/groups.rs`, `crates/ui-core/src/workforce/groups_tree.rs`, `groups_avatar.rs`, `crates/ui-core/tests/workforce_groups_tree.rs`. **Interfaces:** `GroupTreeNode`, `RoomScope`, `RoomRoster`, `Breadcrumb`, `TreeEntry`; `build_tree`, `flatten_tree`, `visible_tree_nodes`, `subtree_rooms`, `membership_headline` (the one shared formatter), `accepts_subgroups`, `breadcrumb_text`, `roster_buckets`, `state_label`, `state_tone`; `group_avatar_emoji`.
**Tests:**
- `build_tree_attaches_children_by_parent_scope` - fixture roots `["cto","design","ghost"]`; `cto` children `["platform"]`; `platform` children `["backend"]`.
- `unknown_parent_is_promoted_to_root` - `ghost` has parent `r-missing`: `ghost.depth == 0` and `ghost.children.is_empty()`.
- `flatten_tree_respects_collapsed_branches` - no collapse `["cto","platform","backend","design","ghost"]`; collapsed `{platform}` -> `["cto","platform","design","ghost"]`; `subtree_rooms(&entries, "r-cto") == ["cto","platform","backend"]`; `visible_tree_nodes_keeps_rooms_the_flat_list_never_reported` - visible `{cto,platform}`, known `{cto,platform,backend,design,ghost}` -> `["cto","platform","ghost"]`.
- `membership_headline_reports_both_counts` - direct 1/effective 2 -> `"2 members (1 direct)"`; 3/3 -> `"3 members"`; 1/1 -> `"1 member"`; 6/2 -> `"6 members (2 direct)"`; no roster -> `"Roster not read yet"`; error -> `"Roster could not be read"`. This is the one format; `groups_activity` consumes it.
- `roster_buckets_separate_direct_inherited_and_rule_matched` - direct `["ada"]`; inherited `[("erin", Some("parent room"))]`; rule matched `[("carol", Some("rule-1"))]`; excluded `["bob"]`; expired `["dave"]`.
- `subgroup_nesting_requires_a_nested_lifecycle_state` - active/parked/archived `true`; draft/dissolved/`None` `false`; `unknown_state_label_is_never_green` - `state_label("weird") == "state not reported"`, tone `Gray`; `active` -> `"Active"`, `Green`.
- `group_avatar_is_deterministic_and_palette_bounded` - `group_avatar_emoji("platform") == group_avatar_emoji("platform")`, glyph is in the configured palette, `group_avatar_emoji("  ") == None`.

### 2. Group profile, links, goals, receipts and bounded events
**Files:** create `rust-frontend/tests/fixtures/api/group_profile.json`, `api/group_links.json`, `api/group_goals.json`; `crates/ui-core/src/workforce/groups_profile.rs`, `crates/ui-core/tests/workforce_groups_profile.rs`. **Interfaces:** `GroupProfile`, `GroupLink`, `GroupGoal`, `ProfileCompletion`, `GoalSummary`; `profile_completion`, `profile_headline`, `safe_href`, `links_by_type`, `goal_summary`, `readers_summary`, `typing_headline`, `unread_count`, `append_bounded`.
**Tests:**
- `profile_completion_measures_against_every_offered_field` - `{ filled: 3, total: 7, percent: 43, missing: ["purpose","tags","banner_url","avatar_color"] }`.
- `profile_headline_never_claims_an_unread_profile` - `None` -> `"Profile not read yet"`; all filled -> `"Profile complete"`; fixture -> `"Profile 3/7 fields (43%)"`.
- `safe_href_allows_only_http_and_https` - `https://example.com/x` kept; `javascript:alert(1)`, `data:text/html,x` and `"  "` -> `None`.
- `links_by_type_preserves_declaration_order_then_position` - keys `["docs","chat","custom"]`; docs ids `["l3","l1"]`; chat `["l2"]`.
- `goal_summary_averages_each_goals_progress` - `{ total: 3, completed: 1, percent: 50, next: Some("Roster rules") }`; empty list -> percent `0`.
- `readers_summary_pairs_read_and_total` - readers `["ada","bob"]`, members `["ada","bob","carol"]` -> `{ read: 2, total: 3, unread: ["carol"], percent: 67 }`; readers `["ada"]`, members `[]` -> total `1`, percent `100`.
- `typing_headline_covers_zero_one_two_and_many` - `""`, `"ada is typing…"`, `"ada and bob are typing…"`, `"ada, bob and 1 more are typing…"`; `append_bounded([1,2], 3, 2) == [3,1]`, limit `0` -> `[1]`.

### 3. Coordination board, assignment form and lease views
**Files:** create `rust-frontend/tests/fixtures/api/group_coordination.json`; `crates/ui-core/src/workforce/groups_coordination.rs`, `crates/ui-core/tests/workforce_groups_coordination.rs`. **Interfaces:** consumes `AgentActivity`, `WorkClaim`, `SoftConflict` and `RoomCoordination` from `ui-api` (defined once in the model table above; never re-declared in `ui-core`); produces `ActivityState`, `ActivityTone`, `ClaimState`, `AssignmentDraft`; `activity_badge`, `health_badge`, `reclaim_affordance`, `room_headline`, `by_urgency`, `claims_by_subject`, `assignment_problems`, `assignment_warnings`, `assignment_receipt`, `claim_expiry_view`, `duration_label`, `last_read_view`.
**Tests:**
- `activity_badge_never_greens_an_unknown_word` - `working` -> `("Working", Blue)`; `unknown` -> `("Not measured", Gray)`; `haunting` -> `("Not measured", Gray)`.
- `health_badge_is_the_second_axis` - `None` -> `("Health unknown", Gray)`; `healthy` -> `("Healthy", Green)`; `stalled` -> `("Stalled", Red)`; `sleeping` -> `("Sleeping", Indigo)`.
- `reclaim_requires_an_orphaned_claim_and_a_crashed_holder` - active, no conflict -> `allowed == false`, reason `"The holder has not crashed, so its work is still in progress"`; orphaned -> `allowed == true`, reason `"Its holder crashed"`; released -> reason `"This claim is released, so nobody is holding it"`.
- `room_headline_leads_with_the_effective_count` - effective 6/direct 2 -> `("6 bots", "2 direct · 4 inherited or rule-matched")`; direct `None` -> caption `"resolved through the effective roster"`; 6/6 -> `"all members are direct"`; effective 1 -> primary `"1 bot"`; `claims_by_subject_sorts_by_count_then_subject` - a:2, b:1, c:1 -> `["a","b","c"]`.
- `assignment_problems_mirror_the_server_bounds` - empty draft -> fields `["holder","subject"]`; 65-char holder -> `"65 characters — the server accepts at most 64"`; 2001-char subject -> names 2000; 501-char detail -> names 500; kind `nope` -> field `kind`; ttl `0` and `3601` -> field `ttl_seconds`.
- `assignment_warnings_do_not_block_an_unknown_holder` - holder `zed`, roster `["ada","bob"]` -> 1 warning containing `zed is not in this room's roster`; holder `ada` -> `[]`; roster `[]` -> `[]`.
- `assignment_receipt_is_written_from_the_response` - live claim ada/`src/lib.rs`/editing/file, created 1000, expires 1600, now 1200 -> `ada holds "src/lib.rs" — editing file, 10m lease.`; not live, state released -> `"src/lib.rs" was recorded for ada as released, so nobody is holding it right now.`
- `claim_expiry_counts_down_without_lying` - expires 1600 at 1570 -> `("expires in 30s", Amber)`; at 1540 -> `("expires in 1m", Green)`; at 1601 -> `("expired 1s ago", Gray)`; missing expiry -> `("expiry not reported", Gray)`.
- `duration_label_rounds_once` - `599.7 -> "10m"`, `59.7 -> "1m"`, `3599.7 -> "1h"`, `7199.7 -> "2h"`, `0.5 -> "<1s"`, `-1.0 -> "not reported"`.
- `last_read_view_is_about_the_data_not_the_toggle` - `None` -> `("no read yet", Gray, stale true)`; 2 s old -> `("read 2s ago", Green, false)`; 10 s old (2x 5 s poll) -> `("read 10s ago", Amber, true)`; 500 ms -> `"read just now"`.

### 4. Group activity snapshot and tones
**Files:** create `rust-frontend/tests/fixtures/api/group_activity.json`; `crates/ui-core/src/workforce/groups_activity.rs`, `crates/ui-core/tests/workforce_groups_activity.rs`. **Interfaces:** consumes `RoomActivity`, `AgentActivity`, `WorkClaim` and `SoftConflict` from `ui-api` (defined once in the model table) and `membership_headline` from `workforce::groups_tree` (the one owner); produces `activity_tone`, `is_known_activity`, `urgency_rank`, `sort_by_urgency`, `to_room_activity`, `available_subjects`, `conflict_rows`, `activity_headline`.
**Tests:**
- `unknown_activity_is_never_idle` - `activity_tone("haunting") == Unknown`; `is_known_activity("unknown") == true`; `is_known_activity("haunting") == false`.
- `urgency_order_puts_crashed_first_and_unknown_words_last` - ranks: crashed 0, unresponsive 1, blocked 2, working 3, unknown 4, idle 5, offline 6, haunting 7; sorted names `["ada","bob","carol","dave","erin","frank","gina","hank"]`.
- `missing_counts_stay_null` - absent `count` -> `None`; `count: 0` -> `Some(0)`.
- `membership_headline_needs_both_counts` is owned by Task 1 (`membership_headline_reports_both_counts`); this task asserts the activity headline only: `activity_headline_names_crash_and_conflict` - 2 working, 1 crashed `ada`, 1 unresponsive, 2 conflicts -> `"2 working · 1 crashed (ada) · 1 unresponsive · 2 overlapping"`; error `boom` -> `"activity not read - boom"`; `None` -> `"activity not read yet"`; count null -> `"activity count not reported"`; no agents -> `"no members have any recorded work yet"`; `conflict_rows_put_reclaimable_first` - conflicts `[reclaimable false, true]` -> order `[true, false]`; orphaned subjects `["b","a","b"]` -> `available_subjects == ["a","b"]`.

### 5. Team Ops summary, kill switch and pause views
**Files:** create `rust-frontend/tests/fixtures/api/teamops_summary.json`; `crates/ui-core/src/workforce/teamops_summary.rs`, `crates/ui-core/tests/workforce_teamops_summary.rs`. **Interfaces:** `KillSwitchView`, `BotPauseView`, `SummaryTile`, `TeamOpsSummaryInput`; `kill_switch_view`, `bot_pause_view`, `team_ops_summary`, and `initials_for` consumed from `ui_design::agents` (the one avatar-initials owner; no local copy).
**Tests:**
- `kill_switch_has_exactly_three_states` - `None` -> `("unknown", "UNKNOWN", "Emergency stop state unknown", "The Gateway has not reported whether the team is halted. Unknown is not off.")`; active `Some(true)`, reason `drill` -> `("engaged", "ENGAGED", "Emergency stop is engaged", "Reason: drill")`; active `Some(false)` -> `("off", "OFF", "Emergency stop is off", "The team is taking work.")`.
- `bot_pause_view_prefers_a_reported_reason` - paused reason `maintenance` -> `("Paused", "maintenance")`; not dispatchable, no reason -> `("Not dispatchable", "The Gateway did not report a pause reason.")`; online -> `("Online", "Heartbeat is recent.")`; stale -> `("Stale heartbeat", "The heartbeat is older than the stale threshold.")`; unknown liveness -> `("Liveness unknown", "The Gateway did not report this bot's liveness.")`.
- `summary_tiles_never_turn_missing_into_zero` - kill paused_count `None`, bots `None` -> paused tile value `"not reported"`, detail `"Neither the stop read nor the worker roster reported a count."`; health reading -> fleet value `"reading…"`; health `{healthy:2,total:4}` -> `"2 of 4 healthy"`, tone `Online`; events `None` -> `"reading…"`; events unavailable -> `"not reported"`.
- `paused_count_precedence_stop_then_roster` - stop `3` and roster paused 2 -> value `"3"`, detail `"Reported by the emergency-stop read."`; stop `None`, roster paused 2 -> value `"2"`, detail `"Counted from the loaded worker roster."`.
- `bot_row_uses_the_shared_initials_helper` - `initials_for("Data Engineer") == "DE"`, `"ada" -> "A"`, `"ada.lovelace" -> "AL"`, `"  " -> "?"` (the `ui-design` helper, not a second implementation).

### 6. Org chart, audit events and bot matching projections
**Files:** create `rust-frontend/tests/fixtures/api/org_chart.json`; `crates/ui-core/src/workforce/org_chart.rs`, `crates/ui-core/tests/workforce_org_chart.rs`. **Interfaces:** `OrgChartRow`, `OrgChartGroup`, `OrgEventRow`, `MatchBotsRow`; `org_chart_groups`, `org_chart_row_count`, `visible_org_groups`, `org_event_rows`, `match_bots_rows`, `describe_server_value`.
**Tests:**
- `org_chart_groups_prefer_the_data_grouping_then_graph_nodes` - data fixture -> departments `["Engineering","Design"]`, Engineering rows `2`; graph fallback -> `["Ops","No department reported"]`; empty chart -> `[]`.
- `org_chart_rows_name_absent_fields` - member `{}` -> name `"member 1"`, role `"role not reported"`, reportsTo `"not reported"`, state `None`; key `"Engineering-bob-1"` for `{name:"bob"}` at index 1.
- `visible_org_groups_slices_whole_groups` - groups of 3, 2, 2 rows with limit 4 -> row counts `[3,1]`; limit 3 -> `[3]`; limit 0 -> `[]`.
- `event_rows_disclose_absent_fields` - full event -> time `Some(123)`, type `"bot.paused"`, summary `"ada paused"`, actor `"operator"`, extra `[("entity","bot · ada"),("sequence","7"),("payload","reason: maintenance")]`; `{}` -> type `"event"`, summary `"No summary was reported."`, actor `"actor not reported"`, extra `[]`.
- `match_rows_keep_the_server_rank` - `[{bot_name:"ada",match_score:0.9,reasons:["fast","cheap"]},{name:"bob"}]` -> rank 1 `("ada", Some(0.9), "fast · cheap")`, rank 2 `("bob", None, "No reason was reported.")`; `describe_server_value_is_readable_and_bounded` - `null -> "not reported"`, `"" -> "(empty)"`, `[] -> "none"`, `{} -> "none"`, `[1,2] -> "1, 2"`, `{a:1,b:"x"} -> "a: 1 · b: x"`, 300-item array length `<= 240`.

### 7. Worker fleet inventory and swarm lifecycle
**Files:** create `rust-frontend/tests/fixtures/api/worker_fleet.json`, `api/swarms.json`; `crates/ui-core/src/workforce/workers.rs`, `crates/ui-core/src/workforce/swarms.rs`, `crates/ui-core/tests/workforce_workers.rs`, `crates/ui-core/tests/workforce_swarms.rs`. **Interfaces:** `WorkerLiveness`, `WorkerFleet`, `WorkerFilter`; `heartbeat_text`, `worker_matches`, `filter_workers`, `virtual_window`, `format_workforce_count`; `Swarm`, `SwarmAction`, `SwarmProgressView` (shared swarm domain owned here); `swarm_actions`, `is_terminal_swarm_status`, `has_refreshable_swarms`, `is_restart_recoverable`, `swarm_progress`, `swarm_progress_label`.
**Tests:**
- `heartbeat_text_is_coarse_and_honest` - `None -> "Heartbeat age unknown"`, `59.9 -> "59s ago"`, `60 -> "1m ago"`, `3599 -> "59m ago"`, `3600 -> "1h ago"`.
- `worker_filter_matches_name_role_and_id_case_insensitively` - query `ENGINEER` -> `[w-ada, w-dave]`; query `W-ADA` -> `[w-ada]`.
- `worker_filters_are_disjoint_by_claim` - dispatchable `[w-ada, w-erin]`; stale heartbeat `[w-bob, w-erin]`; not dispatchable `[w-bob, w-carol, w-dave]`.
- `virtual_window_keeps_the_configured_overscan` - visible 30, row height 66, viewport 462, scroll 660, overscan 5 -> `(5, 22)`.
- `fleet_summary_discloses_truncation_and_staleness` - truncated 500/500 -> `"Showing 500 of a larger worker roster; the API limit is 500."`; stale threshold `None` -> `"The stale threshold was not reported."`; `Some(90)` -> `"A heartbeat becomes stale after 90s."`; `format_workforce_count_never_renders_unknown_as_zero` - `None -> "not reported"`, `Some(0) -> "0"`, `Some(1200) -> "1,200"`.
- `swarm_actions_follow_the_status` - paused -> `[Resume, Cancel]`; planning -> `[RunAsync, Step, Pause, Cancel]`; completed/failed/cancelled/budget_exhausted/stalled -> `[]`; `weird` -> `[Cancel]`.
- `swarm_progress_never_fabricates_a_ratio` - `None` -> all counts `None`, percent `None`, measured `false`; `{total:10, completed:3}` -> percent `30.0`, running note `"not reported"`; `{total:0, completed:0}` -> percent `None`; label 3/10 -> `"3 of 10 tasks complete"`, missing total -> `"Task total not reported by the server"`, total 0 -> `"No tasks in this swarm yet"`.
- `terminal_refresh_and_restart_recovery_are_distinct` - terminal completed `true`, paused `false`; refreshable `[running]` `true`, `[completed, paused]` `false`; restart recoverable only `paused` + `process_restart_requires_resume`.

### 8. Company directory, overview projections and deep links
**Files:** create `rust-frontend/tests/fixtures/api/company_list.json`, `api/company_overview.json`; `crates/ui-core/src/workforce/company_directory.rs`, `company_overview.rs`, `crates/ui-core/tests/workforce_company_overview.rs`. **Interfaces:** `CompanyDirectoryEntry`; `company_os_entry`, `workspace_company_entry`, `company_status_tone`; `Overview` projections, `health_label`, `health_tone`, `usd`, `tick_tone`, `tab_for_request`, `summary_facts`, `roster_groups`.
**Tests:**
- `directory_row_adapts_both_registries` - `company_os_entry(co-1)` -> `("co-1","Acme","agency","active")`; `workspace_company_entry({id:"acme",status:"paused"})` -> id `"acme"`, status `"paused"`.
- `company_status_tone_never_greens_an_unknown` - active/running Green; paused/draft Amber; archived and `weird` Gray.
- `health_label_fabricates_no_number` - `None -> "Not measured"`; percent `None`, reason `no runs` -> `"Not measured — no runs"`; `72.0 -> "72%"`.
- `health_tone_thresholds` - `70 -> Green`, `69.9 -> Amber`, `40 -> Amber`, `39.9 -> Gray`, `None -> Gray`.
- `usd_never_prints_a_fabricated_zero` - `None -> "not measured"`, `1.5 -> "$1.5000"`.
- `tick_tone_maps_known_outcomes_and_keeps_unknown_gray` - dispatched Green, idle Blue, deferred/paused/budget_exhausted/no_progress Amber, error Red, `weird` Gray.
- `deep_link_panels_keep_every_old_destination` - work->Board, groups->Messages, budget->Settings, loop->Settings, approvals->Board, workforce->Workforce, projects->Projects, overview->Overview, unknown->Overview.
- `summary_facts_stay_null_when_unmeasured` - list 3 loaded, active headcount 4, project count 2, work unreachable -> `[("Companies",Some(3)),("Active employees",Some(4)),("Projects",Some(2)),("Board tasks",None)]`; list loading -> Companies `None`; `roster_groups_sort_units_by_name` - employments in Engineering (2), Design (1), no unit (1) -> group order `["Design","Engineering","No unit"]` with counts `[1,2,1]`.

### 9. Company workforce actions and Workforce queues
**Files:** create `rust-frontend/tests/fixtures/api/workforce_queues.json`, `api/workforce_inbox.json`; `crates/ui-core/src/workforce/company_workforce.rs`, `company_queues.rs`, `crates/ui-core/tests/workforce_company_actions.rs`, `crates/ui-core/tests/workforce_queues.rs`. **Interfaces:** `unit_name`, `available_bots`, `is_missing_profile`, `hire_form_valid`, `confirm_copy`; `QUEUES`, `filter_queues`, `focused_project`, `dm_delivery_notice`, `reported_list`, `curator_tier_tone`, `LatestRead`.
**Tests:**
- `available_bots_exclude_active_employments_case_insensitively` - bots `[ada,bob]`, active `ADA`, terminated `bob` -> `[bob]`.
- `missing_profile_matches_case_insensitively` - missing `["ada"]`, employment `"ADA"` -> `true`; `"bob"` -> `false`.
- `unit_name_names_absent_and_unknown_units` - `None -> "No unit"`, `u-missing -> "Unknown unit"`, `u-eng -> "Engineering"`.
- `hire_form_requires_handle_role_and_unit` - any missing -> `false`; all set -> `true`; bots error -> `false`.
- `promote_and_terminate_confirmations_are_explicit` - promote -> title `"Promote ada?"`, destructive `false`; terminate -> `"Terminate ada?"`, destructive `true`.
- `queue_filter_matches_label_or_hint_case_insensitively` - `"COST"` -> `[warroom]`; `"skill"` -> `[curator]`; `"council"` -> `[oversight]`; `""` -> all 7.
- `focused_project_wins_only_when_the_server_lists_it` - focused `p2` present -> `p2`; focused `gone` -> first `p1`; empty list -> `None`.
- `dm_delivery_notice_uses_the_server_answer` - `{status:"delivered"}` -> `"Delivered to inbox."`; `{status:"queued",detail:"offline"}` -> `"Not delivered: offline"`; `{status:"queued"}` -> `"Not delivered: queued"`.
- `reported_lists_keep_absent_and_empty_apart` - `reported_list(None) == {reported:false, items:[]}`; `Some([]) == {reported:true, items:[]}`; `Some([1]) == {reported:true, items:[1]}`.
- `curator_tier_tones` - graduated Green, loadable Blue, candidate Amber, quarantined Red, `weird` Gray; `latest_read_guard_drops_a_stale_response` - begin -> 1, begin -> 2, apply 1 -> `None`, apply 2 -> `Some(value)`.

### 10. Groups view and mention composer (kittest)
**Files:** `crates/ui-sections/src/workforce/groups/{mod,tree,mention}.rs`; `crates/ui-sections/tests/workforce_groups_view.rs`; screen fixtures `rust-frontend/tests/fixtures/screens/{groups_tree_ok,groups_tree_failed_subtree,mention_preview_error}.rs`. **Interfaces:** `groups_view(ctx: &mut ScreenContext<'_>, state: &mut WorkforceState)`; `group_tree_sidebar`, `new_subgroup_form`, `group_breadcrumbs`; `mention_composer(ctx, state, room: &str)`.
**Tests (kittest, `AppHarness::from_config`):**
- `tree_row_shows_both_membership_counts_or_neither` - direct 2/effective 6 -> chip `"2/6"`; 3/3 -> `"3"`; one `None` -> no membership chip.
- `busy_dot_requires_a_measured_roster` - busy `None` -> no dot; `0` -> no dot; `3` -> dot labelled `"3 members working now"`.
- `unread_badge_only_for_positive_measured_counts` - unread `None`/`0` -> no badge; `5` -> badge `"5"` labelled `"5 unread messages in backend"`; `150` -> badge `"99+"` labelled `"150 unread messages in backend"`.
- `failed_subtree_read_is_disclosed_on_the_node` - error `403` -> text `"Subgroups could not be read — 403"`.
- `mention_palette_offers_only_roster_handles` - effective `["ada","bob"]`, direct `["ada"]` -> rows `ada`/`direct member`, `bob`/`inherited or rule-matched`, `@everyone`/`2 agents`.
- `everyone_is_refused_for_an_empty_roster` - effective `[]` -> `@everyone` disabled with refusal `"The roster is empty, so this tag would address nobody."`.
- `routing_line_prefers_the_servers_next_speakers` - next speakers `["ada"]` -> `"Will route to: ada"` tone good; resolved handles only -> warn sentence; mode `mention`, no speakers -> neutral sentence.
- `draft_chips_clip_out_of_range_spans` - text `hello`, spans `[(-2,2),(3,99)]` -> chips `"he"` and `"lo"`, no panic; `preview_failure_keeps_send_available` - preview error shown; non-empty draft -> send enabled.

### 11. Team Ops and Company views (kittest)
**Files:** `crates/ui-sections/src/workforce/{team_ops.rs,worker_fleet.rs,swarms.rs,company/mod.rs,company/hub.rs}`; `crates/ui-sections/tests/workforce_teamops_view.rs`, `workforce_company_view.rs`; screen fixtures `rust-frontend/tests/fixtures/screens/{teamops_kill_unknown,company_hub_ok,company_list_error}.rs`. **Interfaces:** `team_ops_view(ctx, state)`, `worker_fleet_panel(ctx, state)`, `swarms_view(ctx, state)`, `company_view(ctx, state)`, `company_hub(ctx, state, company_id: &str)`.
**Tests (kittest, `AppHarness::from_config`):**
- `unknown_kill_switch_is_not_painted_as_off` - active `None` -> badge `UNKNOWN`, never `OFF`; tone attention.
- `pause_action_requires_confirmation_naming_the_bot` - Pause on `ada` -> dialog `"Pause ada?"`; confirm -> exactly one pause call.
- `handoff_form_explains_every_missing_field` - empty -> `"Still needed: a task id, the bot handing work over, the bot receiving it, an objective."`; same bot both sides -> includes `"two different bots"`; valid -> submit enabled.
- `company_deep_link_selects_the_requested_company_or_reports_it` - request `co-2` -> selected `co-2`; request `co-gone` -> notice `"This installation's company list does not contain co-gone, so it was not opened."`.
- `company_switch_ignores_the_previous_companys_late_overview` - begin co-1 (token 1), select co-2 (token 2), deliver co-1 -> hub still shows co-2/loading; deliver co-2 -> co-2 data.
- `archive_requires_confirmation_and_keeps_history_copy` - Archive -> dialog `"Archive this company?"`; cancel -> 0 calls; confirm -> one archive call; `worker_search_narrows_and_discloses_rendered_rows` - query `engineer` -> 2 rows and footer `"2 matching workers · rendering 2 rows at a time"`.
- `failed_company_read_shows_reason_and_retry_not_empty` - overview error `boom` -> `boom` and Retry visible; `"No employees yet"` absent.

### 12. Snapshots, diagnose and subsystem acceptance
**Files:** `crates/ui-verify/tests/workforce_snapshots.rs`; `rust-frontend/tests/scripts/{workforce_teamops,workforce_queues,company_portfolio,company_hub,groups_tree,group_coordination}.json`. **Interfaces:** `AppHarness::from_config(config_path)`, `SnapshotStore::new(&VerificationConfig)`, the `phoenix-ui-verify` CLI with `--script`, `--snap`, `--tree`, `--diagnose`.
**Tests:** the snapshot matrix below, plus `diagnose_is_clean_for_every_workforce_script` - each of the six scripts yields zero `Diagnostic`s for the configured codes.

## Snapshot Matrix

- Axes: theme `phoenix-dark` | `phoenix-light` x scale `1.0` | `1.5` | `2.0` x viewport `desktop 1400x900` | `compact 960x600` = 12 combinations per screen; screens are `workforce_teamops`, `workforce_queues`, `company_portfolio`, `company_hub`, `groups_tree`, `group_coordination`.
- Every screen runs all 12 combinations: 72 golden PNGs named by `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`, i.e. `workforce/{theme}_{scale}_{viewport}_{screen}.png` under the configured snapshot directory.
- Extra interaction states at `phoenix-dark`, scale `1.0`, desktop only: kill switch unknown, handoff invalid, worker search active, company deep-link error, group tree with a failed subtree, mention preview error, coordination with a reclaimable conflict, empty company portfolio.
- Comparison uses `snapshot_threshold = 0.6` and `snapshot_max_failed_pixels = 0` from `VerificationConfig`; failures write `.new.png` and `.diff.png`.

## Acceptance Criteria

- `cargo test --workspace` in `rust-frontend/` (`CARGO_TARGET_DIR=C:\phx-t`, `-j 1`) green; every task's test count asserted, no filter matching zero tests.
- `cargo clippy --workspace --all-targets -j 1 -- -D warnings` and `cargo fmt --all --check` exit 0.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` clean on all six workforce scripts (zero overlap/clipped_text/zero_size/duplicate_id/unnamed_control/contrast/off_screen findings).
- `hardcode-audit --config rust-frontend/config/ui.toml` reports no findings under `ui-sections/src/workforce` or `ui-app`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No `unsafe`, `allow`/`expect`, `unwrap`/`expect`, `panic!`/`todo!` in new code (grep count 0).
- All 72 matrix snapshots plus 8 interaction snapshots reviewed and stored under `tests/snapshots/workforce/`.
- No commits unless the operator authorizes them.

## Soft-Coding Table

| Value | Source |
|---|---|
| API endpoints, timeouts, retries, user agent | `ApiSettings` (foundation `ui.toml`) - no literals |
| Colors, spacing, radius, type scale, motion | `TokenSet` (`config/themes/*.toml`); status tones map to token roles |
| Every label, empty/error/loading sentence, status word, confirm copy | `CopyCatalog` keys `workforce.*`, `company.*`, `groups.*` |
| Inner tab order (Team Ops 7, Workforce queues 7, Company panels 6, Group panels) | `UiConfig.workforce.tabs`, `company_panels`, `groups_panels` |
| Kill/pause/handoff default reasons sent to the Gateway | `UiConfig.workforce.reasons` |
| Audit event window 20, org preview rows 8, worker page limit 500, row height 66, viewport 462, overscan 5 | `UiConfig.workforce.limits` |
| Swarm modes (10) and action captions | `UiConfig.workforce.swarm_modes` + `CopyCatalog` |
| Group avatar glyph palette | `UiConfig.workforce.groups.avatar_glyphs` |
| Presence stale threshold, live poll interval, bounded recent events | `UiConfig.workforce.groups` |
| Claim bounds (holder 64, subject 2000, detail 500, TTL 1..3600, default 120) and room discovery retry ladder | `UiConfig.workforce.claims`, `groups.room_retry_ms` |
| Profile field order (7 offered fields) | `UiConfig.workforce.groups.profile_fields` |
| Mention draft cap, palette cap, preview debounce | `UiConfig.workforce.mentions` |
| Number grouping and locale for counts | `UiConfig.workforce.number_format` |
| Snapshot threshold/pixels, diagnostic codes, fixture and script dirs | `VerificationConfig` |
| Read-only guarded paths | `ReadonlyConfig` |

## Foundation Integration Points

- `UiConfig` - consume `UiConfig.workforce: WorkforceConfig`; add its new keys to `config/ui.toml` and validate uniqueness/positivity in the foundation's `validate` style; never redefine `UiConfig`.
- `TokenSet` - all colors, spacing, typography and motion come from `ui_design::tokens::TokenSet`; no `Color32` literal in workforce views.
- `CopyCatalog` - every string through `CopyCatalog::get("workforce.…")?`; a missing key is a typed error rendered by the shell, never a silent default.
- `ScreenContext` - every view takes `&mut ScreenContext<'_>`; `WorkforceConfig` travels inside `WorkforceState` (built from `UiConfig` at app start), so `ScreenContext` is consumed, not redefined.
- `AppHarness` - `ui_verify::harness::AppHarness::from_config` drives every kittest flow; raw `egui_kittest::Harness` keeps its own name; `SnapshotStore` owns golden comparison.
- `SectionRegistry` - `SectionRegistry::register(SectionId::new("workforce"), renderer)` is the registration path; the navigation entry lives in `config/ui.toml`.
- `ApiClient` - all group, worker, swarm, company, team-ops and workforce calls go through the foundation client; no second HTTP stack and no hardcoded base URL.
- `SseDecoder` - room event streams reuse the foundation SSE decoder; this subsystem adds no second stream parser.
- Tool/subagent timing and duration text consume `ui-core::time` (owned by the Swarm plan); workforce adds no second formatter.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; this plan owns `workforce`.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
