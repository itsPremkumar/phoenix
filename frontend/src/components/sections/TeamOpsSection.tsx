"use client";
import { useNoticeTimer } from "@/lib/use-notice";

import type React from "react";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  listGroups, createGroup, groupMessages, startGroupRun, listSwarms, createSwarm, hasRefreshableSwarms,
  swarmAction, swarmMessages, publishSwarmMessage, SWARM_MESSAGE_WINDOW,
  swarmProgress, swarmProgressLabel, isRestartRecoverable,
  swarmDetails, swarmEvents, swarmMetrics, swarmLeader,
  type Swarm, type SwarmAction, type SwarmMessage, type SwarmCostProjection, type Job, jobStatusTone, listMcpTasks, listJobs, cancelJob,
  companyStatus, executiveDigest, companyKpis, listWorkers,
  orgChart, fleetHealth, killSwitchState, setKillSwitch, pauseBot, resumeBot, handoffTask, matchBots, orgEvents,
  type WorkerFleet, type WorkerLiveness, type KillSwitchState,
} from "@/lib/teamops";
import {
  swarmStructureView,
  swarmTelemetryView,
  swarmModeBadge,
  type SwarmStructureView,
} from "@/lib/swarm-structure-view";
import {
  listKanbanTasks, moveKanbanTask, KANBAN_COLUMNS, UNMAPPED_COLUMN_ID,
  kanbanStatusLabel, nextKanbanStatus, unmappedKanbanTasks,
  type KanbanTask,
} from "@/lib/kanban";
import { fetchRoster, registerRosterAgent, sendAgentMessage, fetchInbox, type RosterAgent, type InboxMessage } from "@/lib/inbox";
import type { GroupRoom } from "@/lib/teamops";
import { swarmProgressView } from "@/lib/teamops-progress";
import { fetchRunTasks, type RunTasksProjection } from "@/lib/tasks";
import { MentionComposer } from "@/components/groups/MentionComposer";
import { ArenaPanel } from "@/components/sections/ArenaPanel";
import { EmptyState, ErrorBox, Notice, Btn, Badge, Field, SkeletonList, inputCls } from "@/components/ui";
import { PageHeader, PageTabs, StateBoundary } from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { errMsg } from "@/lib/http";
import { isNoCompanyConfigured, serverReason, NO_COMPANY_CONFIGURED_VIEW } from "@/lib/server-reasons";
import { absoluteStamp, clockTime, type TimeInput } from "@/lib/time";
import { Plus, Send, Play, RefreshCw, Ban, ChevronLeft, ChevronRight, CircleSlash, User, OctagonAlert, Pause, ArrowRightLeft, Search, History, Network, Bot, Inbox, ListChecks, MessagesSquare, Swords } from "lucide-react";

/**
 * Compact clock stamp for a message row.
 *
 * Returns nothing at all when the row carries no readable stamp: these rows
 * come from three different endpoints, and a row none of them stamped must not
 * inherit the time this page happened to render.
 */
function rowStamp(value: TimeInput) {
  const stamp = clockTime(value);
  if (!stamp) return null;
  return (
    <span className="ml-1.5 text-xs font-normal text-muted-foreground tabular-nums" title={absoluteStamp(value) ?? undefined}>
      {stamp}
    </span>
  );
}

type SubTab = "groups" | "workers" | "inbox" | "swarms" | "arena" | "jobs" | "company";

const SWARM_MODES = [
  ["auto", "Auto · route from the goal and measured task graph"],
  ["parallel", "Parallel · independent tasks run together"],
  ["map_reduce", "Map–Reduce · split inputs, then combine results"],
  ["scatter_gather", "Scatter–Gather · broad exploration with a collection phase"],
  ["hierarchical", "Hierarchical · delegate planning through task levels"],
  ["debate", "Debate · independent positions challenge one another"],
  ["ensemble", "Ensemble · independent solutions feed a synthesis"],
  ["coding_worktree", "Coding Worktree · isolate coding workers in worktrees"],
  ["read_fanout", "Read Fanout · parallel read-only exploration"],
  ["critical_path_split", "Critical Path Split · shorten the longest dependency chain"],
] as const;

/**
 * Button caption per lifecycle verb. The verbs themselves are the Gateway's
 * route segments and are owned by lib/teamops; only the caption is a UI
 * concern, so it is mapped here.
 */
const SWARM_ACTION_LABEL: Record<SwarmAction, string> = {
  "run-async": "Run",
  step: "Step",
  pause: "Pause",
  resume: "Resume",
  cancel: "Cancel",
};

/**
 * The server's own terminal statuses.
 *
 * `SwarmPlan.status` documents `planning, running, paused, aggregating,
 * verifying, completed, failed, cancelled, budget_exhausted, stalled`
 * (alpha/swarm/models.py:405). A status OUTSIDE that list — including the empty
 * string an absent field now maps to — is shown verbatim but is not given the
 * full verb set, because the verbs here are state transitions and guessing a
 * transition for an unrecognised state is how a "Run" appears on a swarm the
 * server considers finished. Only "Cancel" is offered, which is safe from any
 * state.
 */
const SWARM_TERMINAL = ["completed", "failed", "cancelled", "budget_exhausted", "stalled"];
const SWARM_KNOWN = [
  "planning", "running", "paused", "aggregating", "verifying",
  "completed", "failed", "cancelled", "budget_exhausted", "stalled",
];

export function swarmActions(status: string): SwarmAction[] {
  if (SWARM_TERMINAL.includes(status)) return [];
  if (status === "paused") return ["resume", "cancel"];
  // A status this build has no name for: display it, offer only the safe verb.
  if (!SWARM_KNOWN.includes(status)) return ["cancel"];
  return ["run-async", "step", "pause", "cancel"];
}

/** Heartbeat-backed worker inventory; this is intentionally not labelled as
 * a socket/session registry because the Gateway does not expose that signal. */
function WorkerFleetPanel(props: { fleet: WorkerFleet | null; error: string | null; onRefresh: () => void }) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<"all" | "dispatchable" | "stale" | "paused">("all");
  const [scrollTop, setScrollTop] = useState(0);
  const rowHeight = 66;
  const viewportHeight = 462;
  const workers = props.fleet?.workers ?? [];
  const visible = workers.filter((worker) => {
    const needle = query.trim().toLowerCase();
    const matchesQuery = !needle || [worker.name, worker.role, worker.id].some((v) => v.toLowerCase().includes(needle));
    const matchesFilter = filter === "all" || (filter === "dispatchable" && worker.dispatchable) ||
      (filter === "stale" && worker.liveness === "stale") || (filter === "paused" && !worker.dispatchable);
    return matchesQuery && matchesFilter;
  });
  const start = Math.max(0, Math.floor(scrollTop / rowHeight) - 5);
  const end = Math.min(visible.length, Math.ceil((scrollTop + viewportHeight) / rowHeight) + 5);
  const slice = visible.slice(start, end);
  const summary = props.fleet?.summary;
  const formatCount = (value: number | null | undefined) => value == null ? "—" : value.toLocaleString();
  const heartbeatText = (seconds: number | null) => {
    if (seconds == null) return "Heartbeat age unknown";
    if (seconds < 60) return `${Math.max(0, Math.floor(seconds))}s ago`;
    if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
    return `${Math.floor(seconds / 3600)}h ago`;
  };
  return (
    <div className="space-y-3">
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-2">
        {[
          ["Reported workers", formatCount(summary?.reported)],
          ["Recent heartbeat", formatCount(summary?.onlineHeartbeat)],
          ["Stale heartbeat", formatCount(summary?.staleHeartbeat)],
          ["Liveness unknown", formatCount(summary?.livenessUnknown)],
        ].map(([label, value]) => (
          <div key={label} className="rounded-xl border border-border/60 bg-card px-3 py-2.5">
            <p className="text-xs text-muted-foreground">{label}</p>
            <p className="text-lg font-semibold tabular-nums">{value}</p>
          </div>
        ))}
      </div>
      <div className="rounded-xl border border-border/60 bg-card p-3 space-y-3">
        <div className="flex flex-col md:flex-row gap-2 md:items-center">
          <input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Search worker name, role, or ID…" className={inputCls} aria-label="Search workers" />
          <select value={filter} onChange={(event) => setFilter(event.target.value as typeof filter)} className={inputCls} aria-label="Filter workers">
            <option value="all">All reported workers</option>
            <option value="dispatchable">Dispatchable</option>
            <option value="stale">Stale heartbeat</option>
            <option value="paused">Not dispatchable</option>
          </select>
          <Btn variant="ghost" onClick={props.onRefresh}><RefreshCw className="size-3.5" /> Refresh</Btn>
        </div>
        <p className="text-xs text-muted-foreground">
          Heartbeat age is the liveness signal. It does not confirm an open worker connection.
          {props.fleet?.staleAfterSeconds != null ? ` A heartbeat becomes stale after ${props.fleet.staleAfterSeconds}s.` : " The stale threshold was not reported."}
        </p>
        {summary?.truncated === true && <Notice message={`Showing ${formatCount(summary.reported)} of a larger worker roster; the API limit is ${formatCount(summary.limit)}.`} />}
        {props.error ? (
          <EmptyState title="Worker inventory unavailable" hint={`The API read failed: ${props.error}`} />
        ) : !props.fleet ? (
          <EmptyState title="Worker inventory not reported" hint="Refresh to request heartbeat-backed worker records." />
        ) : visible.length === 0 ? (
          <EmptyState title={workers.length === 0 ? "No worker records reported" : "No matching workers"} hint={workers.length === 0 ? "Workers appear here after the Gateway has bot records." : "Change the search or filter to see other workers."} />
        ) : (
          <div className="overflow-y-auto rounded-lg border border-border/50" style={{ height: Math.min(viewportHeight, visible.length * rowHeight) }} onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}>
            <div style={{ height: visible.length * rowHeight, position: "relative" }}>
              {slice.map((worker, index) => {
                const tone = worker.liveness === "online" ? "green" : worker.liveness === "stale" ? "amber" : "gray";
                return (
                  <div key={worker.id ?? worker.name} className="absolute inset-x-0 flex items-center gap-3 border-b border-border/40 px-3 py-2" style={{ top: (start + index) * rowHeight, height: rowHeight }}>
                    <div className={`size-2 shrink-0 rounded-full ${worker.liveness === "online" ? "bg-agent-status-online" : worker.liveness === "stale" ? "bg-agent-status-attention" : "bg-muted-foreground"}`} />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2 min-w-0"><span className="truncate text-xs font-semibold">{worker.name}</span><Badge tone={tone}>{worker.liveness} heartbeat</Badge></div>
                      <p className="truncate text-xs text-muted-foreground">{worker.role} · {worker.id} · {heartbeatText(worker.secondsSinceHeartbeat)}</p>
                    </div>
                    <div className="text-right shrink-0">
                      <Badge tone={worker.dispatchable ? "green" : "gray"}>{worker.dispatchable ? "dispatchable" : "not dispatchable"}</Badge>
                      {!worker.dispatchable && worker.pausedReason && <p className="mt-1 max-w-48 truncate text-xs text-muted-foreground" title={worker.pausedReason}>{worker.pausedReason}</p>}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}
        {visible.length > 0 && <p className="text-xs text-muted-foreground">{visible.length.toLocaleString()} matching workers · rendering {slice.length.toLocaleString()} rows at a time</p>}
      </div>
    </div>
  );
}

/* ═══ Team Ops console ═════════════════════════════════════════════════════
 *
 * The manager-facing operations surface. Every card owns its own read state,
 * so one failed request can only blank its own card. Nothing here may turn an
 * unknown into a zero: a missing count is "not reported", a missing stop state
 * is UNKNOWN, and only a measured `false` is OFF.
 * ═══════════════════════════════════════════════════════════════════════ */

/** Default reasons, kept byte-identical to the payloads the old surface sent. */
const ENGAGE_REASON_DEFAULT = "Emergency stop from UI";
const RELEASE_REASON_DEFAULT = "Released from UI";
const PAUSE_REASON = "Paused from UI";
/** Rows of the organization chart shown before "Show all". */
const ORG_PREVIEW_ROWS = 8;
/** Audit-trail window requested from the Gateway. */
const EVENTS_WINDOW = 20;

type ReadState<T> =
  | { status: "loading" }
  | { status: "ready"; value: T }
  | { status: "error"; reason: string };

type OptionalReadState<T> = ReadState<T> | { status: "idle" };

function textOf(value: unknown): string | null {
  return typeof value === "string" && value.trim() !== "" ? value : null;
}

/**
 * The count a read can honestly display.
 *
 * A list seeded to `[]` renders "(0)" while the request is in flight and again
 * after it failed - a measured-empty claim the server never made. Only a ready
 * read has a number: a read in flight is "…", a failed one is "?".
 */
function readCount(state: ReadState<unknown[]>): string {
  if (state.status === "ready") return String(state.value.length);
  return state.status === "loading" ? "…" : "?";
}

function numberField(row: Record<string, unknown> | null | undefined, key: string): number | null {
  const value = row?.[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function timeOf(value: unknown): TimeInput {
  return typeof value === "string" || typeof value === "number" ? value : null;
}

/** Stable list key for a server row that may not carry an id. */
function rowKey(row: Record<string, unknown>, index: number, prefix: string): string {
  for (const field of ["id", "event_id", "bot_id", "name"]) {
    const value = textOf(row[field]);
    if (value) return `${prefix}-${value}`;
  }
  return `${prefix}-${index}`;
}

/** Two-letter monogram for a bot; the roster has no image URL to trust. */
export function botInitials(name: string): string {
  const parts = name.trim().split(/[\s._-]+/).filter(Boolean);
  const initials = parts.slice(0, 2).map((part) => part.charAt(0).toUpperCase()).join("");
  return initials || "?";
}

export interface KillSwitchView {
  phase: "engaged" | "off" | "unknown";
  label: "ENGAGED" | "OFF" | "UNKNOWN";
  heading: string;
  note: string;
  badge: string;
  dot: string;
  card: string;
}

/**
 * The emergency stop in exactly three states.
 *
 * `active: null` is UNKNOWN and must never wear the OFF badge: the Gateway
 * either did not answer or did not send `global_kill_switch_active`, and an
 * unread stop is not a released one.
 */
export function killSwitchView(kill: KillSwitchState | null): KillSwitchView {
  if (kill?.active === true) {
    return {
      phase: "engaged",
      label: "ENGAGED",
      heading: "Emergency stop is engaged",
      note: kill.reason ? `Reason: ${kill.reason}` : "The Gateway reported no reason for the stop.",
      badge: "bg-agent-status-error/10 text-agent-status-error",
      dot: "bg-agent-status-error",
      card: "border-agent-status-error/40 bg-agent-status-error/5",
    };
  }
  if (kill?.active === false) {
    return {
      phase: "off",
      label: "OFF",
      heading: "Emergency stop is off",
      note: "The team is taking work.",
      badge: "bg-agent-status-online/10 text-agent-status-online",
      dot: "bg-agent-status-online",
      card: "border-agent-line-subtle bg-agent-surface-card",
    };
  }
  return {
    phase: "unknown",
    label: "UNKNOWN",
    heading: "Emergency stop state unknown",
    note: "The Gateway has not reported whether the team is halted. Unknown is not off.",
    badge: "bg-agent-status-attention/10 text-agent-status-attention",
    dot: "bg-agent-status-attention",
    card: "border-agent-status-attention/40 bg-agent-status-attention/5",
  };
}

export interface BotPauseView {
  paused: boolean;
  label: string;
  detail: string;
  dot: string;
}

/** The roster row's status words; the dot only repeats them. */
export function botPauseView(bot: WorkerLiveness): BotPauseView {
  if (bot.pausedReason) {
    return { paused: true, label: "Paused", detail: bot.pausedReason, dot: "bg-agent-status-paused" };
  }
  if (!bot.dispatchable) {
    return { paused: false, label: "Not dispatchable", detail: "The Gateway did not report a pause reason.", dot: "bg-agent-status-attention" };
  }
  if (bot.liveness === "online") {
    return { paused: false, label: "Online", detail: "Heartbeat is recent.", dot: "bg-agent-status-online" };
  }
  if (bot.liveness === "stale") {
    return { paused: false, label: "Stale heartbeat", detail: "The heartbeat is older than the stale threshold.", dot: "bg-agent-status-attention" };
  }
  return { paused: false, label: "Liveness unknown", detail: "The Gateway did not report this bot's liveness.", dot: "bg-agent-status-offline" };
}

export type SummaryTone = "neutral" | "online" | "attention" | "error";

export interface SummaryTile {
  id: "fleet" | "paused" | "stop" | "events";
  label: string;
  value: string;
  detail: string;
  tone: SummaryTone;
}

export interface TeamOpsSummaryInput {
  health: Record<string, unknown> | null;
  healthReading: boolean;
  healthUnavailable: boolean;
  kill: KillSwitchState | null;
  killUnavailable: boolean;
  events: Array<Record<string, unknown>> | null;
  eventsUnavailable: boolean;
  bots: WorkerLiveness[] | null;
}

/**
 * The four summary tiles, derived only from reads that actually resolved.
 *
 * Precedence for the paused count: the stop read's own `paused_count`, then a
 * count over the loaded roster. When neither is available the tile says "not
 * reported" - it never falls back to `0`, which would claim a measured quiet
 * fleet.
 */
export function teamOpsSummary(input: TeamOpsSummaryInput): SummaryTile[] {
  const healthSummary = input.health?.["summary"];
  const healthRow = healthSummary && typeof healthSummary === "object" ? (healthSummary as Record<string, unknown>) : null;
  const total = numberField(healthRow, "total");
  const healthy = numberField(healthRow, "healthy");

  const pausedFromStop = input.kill?.paused_count ?? null;
  const pausedFromRoster = input.bots === null ? null : input.bots.filter((bot) => botPauseView(bot).paused).length;
  const paused = pausedFromStop ?? pausedFromRoster;

  const stop = killSwitchView(input.killUnavailable ? null : input.kill);

  return [
    {
      id: "fleet",
      label: "Fleet health",
      value:
        input.healthReading
          ? "reading…"
          : healthy !== null && total !== null
            ? `${healthy} of ${total} healthy`
            : "not reported",
      detail: input.healthReading
        ? "Waiting for the fleet health read."
        : input.healthUnavailable || input.health === null
          ? "The Gateway did not report fleet health."
          : total !== null
            ? `${total} bots reported`
            : "The Gateway reported no fleet count.",
      tone: healthy === null ? "neutral" : healthy > 0 ? "online" : "attention",
    },
    {
      id: "paused",
      label: "Paused bots",
      value: paused === null ? "not reported" : String(paused),
      detail:
        pausedFromStop !== null
          ? "Reported by the emergency-stop read."
          : pausedFromRoster !== null
            ? "Counted from the loaded worker roster."
            : "Neither the stop read nor the worker roster reported a count.",
      tone: paused === null ? "neutral" : paused > 0 ? "attention" : "online",
    },
    {
      id: "stop",
      label: "Emergency stop",
      value: stop.label,
      detail: stop.heading,
      tone: stop.phase === "engaged" ? "error" : stop.phase === "off" ? "online" : "attention",
    },
    {
      id: "events",
      label: "Recent events",
      value: input.eventsUnavailable ? "not reported" : input.events === null ? "reading…" : String(input.events.length),
      detail: input.eventsUnavailable
        ? "The audit trail could not be read."
        : input.events === null
          ? "Waiting for the audit trail."
          : "In the latest window.",
      tone: "neutral",
    },
  ];
}

export interface OrgChartRow {
  key: string;
  name: string;
  role: string;
  reportsTo: string;
  state: string | null;
}

export interface OrgChartGroup {
  department: string;
  rows: OrgChartRow[];
}

function orgChartRow(row: Record<string, unknown>, department: string, index: number): OrgChartRow {
  const name = textOf(row["name"]) ?? textOf(row["label"]) ?? textOf(row["bot_name"]) ?? textOf(row["id"]) ?? `member ${index + 1}`;
  const manager = textOf(row["reports_to"]) ?? textOf(row["manager"]) ?? textOf(row["parent"]) ?? textOf(row["lead"]);
  return {
    key: `${department}-${textOf(row["bot_id"]) ?? textOf(row["id"]) ?? name}-${index}`,
    name,
    role: textOf(row["role"]) ?? "role not reported",
    reportsTo: manager ?? "not reported",
    state: textOf(row["state"]) ?? textOf(row["status"]),
  };
}

/**
 * The organization chart as department groups.
 *
 * Reads the documented `data` grouping first, then the flat `graph.nodes`
 * shape, so an older or newer envelope still renders something readable
 * instead of falling back to a raw object.
 */
export function orgChartGroups(chart: Record<string, unknown> | null): OrgChartGroup[] {
  if (!chart) return [];
  const groups: OrgChartGroup[] = [];
  if (Array.isArray(chart["data"])) {
    chart["data"].forEach((entry) => {
      if (!entry || typeof entry !== "object") return;
      const group = entry as Record<string, unknown>;
      const department = textOf(group["department"]) ?? "No department reported";
      const members = Array.isArray(group["members"]) ? group["members"] : [];
      groups.push({
        department,
        rows: members.map((member, index) =>
          orgChartRow(member && typeof member === "object" ? (member as Record<string, unknown>) : {}, department, index),
        ),
      });
    });
  }
  if (groups.length > 0) return groups;

  const graph = chart["graph"];
  const nodes = graph && typeof graph === "object" ? (graph as Record<string, unknown>)["nodes"] : null;
  if (Array.isArray(nodes)) {
    const byDepartment = new Map<string, OrgChartRow[]>();
    nodes.forEach((node, index) => {
      if (!node || typeof node !== "object") return;
      const row = node as Record<string, unknown>;
      const department = textOf(row["department"]) ?? "No department reported";
      const rows = byDepartment.get(department) ?? [];
      rows.push(orgChartRow(row, department, index));
      byDepartment.set(department, rows);
    });
    for (const [department, rows] of byDepartment) groups.push({ department, rows });
  }
  return groups;
}

export function orgChartRowCount(groups: OrgChartGroup[]): number {
  return groups.reduce((count, group) => count + group.rows.length, 0);
}

/** Slice whole groups to a row budget, so a group header never renders empty. */
export function visibleOrgGroups(groups: OrgChartGroup[], limit: number): OrgChartGroup[] {
  let remaining = limit;
  const visible: OrgChartGroup[] = [];
  for (const group of groups) {
    if (remaining <= 0) break;
    const rows = group.rows.slice(0, remaining);
    remaining -= rows.length;
    if (rows.length > 0) visible.push({ department: group.department, rows });
  }
  return visible;
}

export interface OrgEventRow {
  key: string;
  time: TimeInput;
  type: string;
  summary: string;
  actor: string;
  extra: Array<[string, string]>;
}

/** The audit trail as timeline rows; every absent field says so. */
export function orgEventRows(events: Array<Record<string, unknown>> | null): OrgEventRow[] {
  if (!events) return [];
  return events.map((event, index) => {
    const extra: Array<[string, string]> = [];
    const entityKind = textOf(event["entity_kind"]);
    const entityId = textOf(event["entity_id"]);
    if (entityKind || entityId) extra.push(["entity", [entityKind, entityId].filter(Boolean).join(" · ")]);
    const sequence = event["sequence"] ?? event["seq"];
    if (typeof sequence === "number") extra.push(["sequence", String(sequence)]);
    if (event["payload"] !== undefined && event["payload"] !== null) extra.push(["payload", describeServerValue(event["payload"])]);
    return {
      key: rowKey(event, index, "event"),
      time: timeOf(event["created_at"] ?? event["timestamp"]),
      type: textOf(event["event_type"]) ?? textOf(event["kind"]) ?? "event",
      summary: textOf(event["message"]) ?? textOf(event["summary"]) ?? "No summary was reported.",
      actor: textOf(event["actor"]) ?? "actor not reported",
      extra,
    };
  });
}

export interface MatchBotsRow {
  key: string;
  rank: number;
  bot: string;
  score: number | null;
  reason: string;
}

/** Ranked discover results; the rank is the server's order, not a re-sort. */
export function matchBotsRows(matches: Array<Record<string, unknown>> | null): MatchBotsRow[] {
  if (!matches) return [];
  return matches.map((match, index) => {
    const reasons = Array.isArray(match["reasons"])
      ? match["reasons"].filter((reason): reason is string => typeof reason === "string" && reason.trim() !== "")
      : [];
    return {
      key: rowKey(match, index, "match"),
      rank: index + 1,
      bot: textOf(match["bot_name"]) ?? textOf(match["name"]) ?? textOf(match["display_name"]) ?? "candidate",
      score: numberField(match, "match_score") ?? numberField(match, "score"),
      reason: reasons.length > 0 ? reasons.join(" · ") : textOf(match["reason"]) ?? "No reason was reported.",
    };
  });
}

/** Readable one-liner for a server value that has no dedicated projection. */
export function describeServerValue(value: unknown): string {
  if (value === null || value === undefined) return "not reported";
  if (typeof value === "string") return value === "" ? "(empty)" : value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (Array.isArray(value)) {
    return value.length === 0 ? "none" : value.map((item) => describeServerValue(item)).join(", ").slice(0, 240);
  }
  if (typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>);
    if (entries.length === 0) return "none";
    return entries.map(([key, item]) => `${key}: ${describeServerValue(item)}`).join(" · ").slice(0, 240);
  }
  return typeof value === "bigint" ? value.toString() : "not reported";
}

function unprojectedFields(source: Record<string, unknown>, projected: string[]): Record<string, unknown> {
  const rest: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(source)) {
    if (!projected.includes(key) && value !== undefined) rest[key] = value;
  }
  return rest;
}

/**
 * Unprojected server fields, as labelled rows inside a disclosure.
 *
 * This replaces the old raw-JSON `<pre>`: a field this build has no readable
 * projection for is still disclosed, but as `key: readable value` pairs the
 * operator can scan instead of a blob.
 */
function DetailRows(props: { values: Record<string, unknown> }) {
  const entries = Object.entries(props.values);
  if (entries.length === 0) return null;
  return (
    <details className="mt-3 rounded-lg border border-agent-line-subtle bg-agent-surface-raised/40 px-3 py-2">
      <summary className="cursor-pointer text-xs font-medium text-agent-ink-secondary">Server fields</summary>
      <dl className="mt-2 space-y-1.5">
        {entries.map(([key, value]) => (
          <div key={key} className="grid grid-cols-[minmax(0,10rem)_minmax(0,1fr)] gap-2 text-xs">
            <dt className="truncate font-medium text-agent-ink-tertiary">{key}</dt>
            <dd className="break-words text-agent-ink-secondary">{describeServerValue(value)}</dd>
          </div>
        ))}
      </dl>
    </details>
  );
}

const SUMMARY_TONE: Record<SummaryTone, string> = {
  neutral: "text-agent-ink-primary",
  online: "text-agent-status-online",
  attention: "text-agent-status-attention",
  error: "text-agent-status-error",
};

function SummaryStrip(props: { input: TeamOpsSummaryInput }) {
  const tiles = teamOpsSummary(props.input);
  return (
    <dl className="grid grid-cols-2 gap-3 sm:grid-cols-4" aria-label="Team operations summary">
      {tiles.map((tile) => (
        <div key={tile.id} className="rounded-xl border border-agent-line-subtle bg-agent-surface-card px-3 py-2.5">
          <dt className="text-xs font-medium text-agent-ink-tertiary">{tile.label}</dt>
          <dd className={`mt-1 text-base font-semibold tabular-nums ${SUMMARY_TONE[tile.tone]}`}>{tile.value}</dd>
          <dd className="text-xs text-agent-ink-secondary">{tile.detail}</dd>
        </div>
      ))}
    </dl>
  );
}

function StateBadge(props: { label: string; className: string }) {
  return (
    <span className={`inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-semibold ${props.className}`}>
      {props.label}
    </span>
  );
}

function OpsCard(props: {
  id: string;
  title: string;
  description: string;
  icon: React.ReactNode;
  badge?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section aria-labelledby={props.id} className="rounded-xl border border-agent-line-subtle bg-agent-surface-card p-4">
      <div className="flex items-start gap-2.5">
        <span aria-hidden="true" className="mt-0.5 grid size-8 shrink-0 place-items-center rounded-lg bg-agent-surface-raised text-agent-ink-secondary">
          {props.icon}
        </span>
        <div className="min-w-0 flex-1">
          <h2 id={props.id} className="text-sm font-semibold text-agent-ink-primary">{props.title}</h2>
          <p className="mt-0.5 text-xs text-agent-ink-secondary">{props.description}</p>
        </div>
        {props.badge !== undefined && props.badge !== null ? <div className="shrink-0">{props.badge}</div> : null}
      </div>
      <div className="mt-3">{props.children}</div>
    </section>
  );
}

interface OpsConfirm {
  title: string;
  description: string;
  confirmLabel: string;
  destructive: boolean;
  run: () => Promise<void>;
}

export interface OpsConsoleProps {
  bots: WorkerLiveness[] | null;
  botsLoading: boolean;
  botsError: string | null;
  onRetryBots: () => void;
  refreshToken: number;
}

/**
 * The operations console: summary strip plus the six working cards.
 *
 * Each read is a separate `ReadState`; the four server reads settle
 * independently in their own loaders, and the roster is owned by the section
 * (one worker read feeds both this console and the workbench).
 */
export function OpsConsole(props: OpsConsoleProps) {
  const [chartRead, setChartRead] = useState<ReadState<Record<string, unknown> | null>>({ status: "loading" });
  const [healthRead, setHealthRead] = useState<ReadState<Record<string, unknown> | null>>({ status: "loading" });
  const [killRead, setKillRead] = useState<ReadState<KillSwitchState>>({ status: "loading" });
  const [eventsRead, setEventsRead] = useState<ReadState<Array<Record<string, unknown>>>>({ status: "loading" });
  const [matchRead, setMatchRead] = useState<OptionalReadState<MatchBotsRow[]>>({ status: "idle" });
  const [matchQuery, setMatchQuery] = useState("");
  const [lastMatchQuery, setLastMatchQuery] = useState("");
  const [handoff, setHandoff] = useState({ task_id: "", from_bot: "", to_bot: "", objective: "" });
  const [handoffBusy, setHandoffBusy] = useState(false);
  const [handoffResult, setHandoffResult] = useState<{ tone: "success" | "error"; message: string } | null>(null);
  const [botBusy, setBotBusy] = useState<string | null>(null);
  const [botActionError, setBotActionError] = useState<string | null>(null);
  const [botNotice, setBotNotice] = useState<string | null>(null);
  const [engageReason, setEngageReason] = useState(ENGAGE_REASON_DEFAULT);
  const [showAllOrg, setShowAllOrg] = useState(false);
  const [confirm, setConfirm] = useState<OpsConfirm | null>(null);

  const loadChart = useCallback(async () => {
    setChartRead({ status: "loading" });
    try {
      setChartRead({ status: "ready", value: await orgChart() });
    } catch (e) {
      setChartRead({ status: "error", reason: errMsg(e) });
    }
  }, []);
  const loadHealth = useCallback(async () => {
    setHealthRead({ status: "loading" });
    try {
      setHealthRead({ status: "ready", value: await fleetHealth() });
    } catch (e) {
      setHealthRead({ status: "error", reason: errMsg(e) });
    }
  }, []);
  const loadKill = useCallback(async () => {
    setKillRead({ status: "loading" });
    try {
      setKillRead({ status: "ready", value: await killSwitchState() });
    } catch (e) {
      setKillRead({ status: "error", reason: errMsg(e) });
    }
  }, []);
  const loadEvents = useCallback(async () => {
    setEventsRead({ status: "loading" });
    try {
      setEventsRead({ status: "ready", value: await orgEvents(EVENTS_WINDOW) });
    } catch (e) {
      setEventsRead({ status: "error", reason: errMsg(e) });
    }
  }, []);

  useEffect(() => {
    // External reads: the loaders update state only after the API answers.
    void (async () => {
      await Promise.all([loadChart(), loadHealth(), loadKill(), loadEvents()]);
    })();
  }, [loadChart, loadHealth, loadKill, loadEvents]);

  const runMatch = async (query: string) => {
    const needle = query.trim();
    if (!needle) return;
    setLastMatchQuery(needle);
    setMatchRead({ status: "loading" });
    try {
      setMatchRead({ status: "ready", value: matchBotsRows(await matchBots(needle)) });
    } catch (e) {
      setMatchRead({ status: "error", reason: errMsg(e) });
    }
  };

  const handoffMissing = [
    handoff.task_id.trim() ? null : "a task id",
    handoff.from_bot ? null : "the bot handing work over",
    handoff.to_bot ? null : "the bot receiving it",
    handoff.from_bot && handoff.to_bot && handoff.from_bot === handoff.to_bot ? "two different bots" : null,
    handoff.objective.trim() ? null : "an objective",
  ].filter((item): item is string => item !== null);
  const handoffValid = handoffMissing.length === 0;

  const submitHandoff = async () => {
    if (!handoffValid || handoffBusy) return;
    setHandoffBusy(true);
    setHandoffResult(null);
    try {
      await handoffTask({
        task_id: handoff.task_id.trim(),
        from_bot: handoff.from_bot,
        to_bot: handoff.to_bot,
        objective: handoff.objective.trim(),
      });
      setHandoffResult({
        tone: "success",
        message: `Work on ${handoff.task_id.trim()} handed from ${handoff.from_bot} to ${handoff.to_bot}.`,
      });
      props.onRetryBots();
    } catch (e) {
      setHandoffResult({ tone: "error", message: `The handoff was not accepted: ${errMsg(e)}` });
    } finally {
      setHandoffBusy(false);
    }
  };

  const askPause = (bot: WorkerLiveness) => {
    setConfirm({
      title: `Pause ${bot.name}?`,
      description: `${bot.name} stops taking new work until you resume it.`,
      confirmLabel: "Pause bot",
      destructive: true,
      run: async () => {
        setBotBusy(bot.name);
        setBotActionError(null);
        try {
          await pauseBot(bot.name, PAUSE_REASON);
          setBotNotice(`${bot.name} paused.`);
          props.onRetryBots();
        } catch (e) {
          setBotActionError(errMsg(e));
          throw e;
        } finally {
          setBotBusy(null);
        }
      },
    });
  };

  const resume = async (bot: WorkerLiveness) => {
    setBotBusy(bot.name);
    setBotActionError(null);
    try {
      await resumeBot(bot.name);
      setBotNotice(`${bot.name} resumed.`);
      props.onRetryBots();
    } catch (e) {
      setBotActionError(errMsg(e));
    } finally {
      setBotBusy(null);
    }
  };

  const askEngage = () => {
    const reason = engageReason.trim();
    if (!reason) return;
    setConfirm({
      title: "Halt the whole bot team?",
      description: `Every bot stops taking work until the stop is released. Reason: "${reason}".`,
      confirmLabel: "Engage stop",
      destructive: true,
      run: async () => {
        await setKillSwitch(true, reason);
        await loadKill();
        props.onRetryBots();
      },
    });
  };

  const askRelease = () => {
    setConfirm({
      title: "Release the emergency stop?",
      description: "The whole team starts taking work again.",
      confirmLabel: "Release stop",
      destructive: false,
      run: async () => {
        await setKillSwitch(false, RELEASE_REASON_DEFAULT);
        await loadKill();
        props.onRetryBots();
      },
    });
  };

  const kill = killRead.status === "ready" ? killRead.value : null;
  const killView = killSwitchView(kill);
  const chart = chartRead.status === "ready" ? chartRead.value : null;
  const orgGroups = orgChartGroups(chart);
  const orgTotal = orgChartRowCount(orgGroups);
  const orgVisible = showAllOrg ? orgGroups : visibleOrgGroups(orgGroups, ORG_PREVIEW_ROWS);
  const events = eventsRead.status === "ready" ? eventsRead.value : null;
  const eventRows = orgEventRows(events);
  const health = healthRead.status === "ready" ? healthRead.value : null;
  const pausedBots = props.bots === null ? null : props.bots.filter((bot) => botPauseView(bot).paused).length;
  const rosterBadge =
    pausedBots === null || props.bots === null ? null : (
      <span className="text-xs text-agent-ink-secondary">{pausedBots} paused of {props.bots.length}</span>
    );
  const engageDisabled = engageReason.trim() === "";

  return (
    <div className="space-y-4">
      <SummaryStrip
        input={{
          health,
          healthReading: healthRead.status === "loading",
          healthUnavailable: healthRead.status === "error",
          kill,
          killUnavailable: killRead.status === "error",
          events,
          eventsUnavailable: eventsRead.status === "error",
          bots: props.bots,
        }}
      />

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-[minmax(0,1fr)_22rem]">
        <div className="space-y-4">
          {/* Emergency stop */}
          <OpsCard
            id="teamops-stop"
            title="Emergency stop"
            description="Halts every bot immediately. Releasing lets the team take work again."
            icon={<OctagonAlert className="size-4" />}
            badge={<StateBadge label={killView.label} className={killView.badge} />}
          >
            {killRead.status === "loading" ? (
              <SkeletonList rows={2} />
            ) : killRead.status === "error" ? (
              <div className="space-y-2">
                <p className="text-xs text-agent-ink-secondary">
                  The stop state could not be read, so it is <strong>unknown</strong> - not off.
                </p>
                <ErrorBox message={`Emergency stop unavailable: ${killRead.reason}`} onRetry={() => void loadKill()} />
              </div>
            ) : (
              <div className="space-y-3">
                <div className={`rounded-lg border px-3 py-2.5 ${killView.card}`}>
                  <p className="flex items-center gap-2 text-sm font-semibold text-agent-ink-primary">
                    <span aria-hidden="true" className={`size-2 shrink-0 rounded-full ${killView.dot}`} />
                    {killView.heading}
                  </p>
                  <p className="mt-1 text-xs text-agent-ink-secondary">{killView.note}</p>
                  {kill !== null && kill.paused_count !== null ? (
                    <p className="mt-1 text-xs text-agent-ink-secondary">Paused bots reported by the stop: {kill.paused_count}</p>
                  ) : null}
                </div>

                {kill !== null && kill.active === true ? (
                  <Btn variant="ghost" onClick={askRelease}>
                    <Play className="size-3.5" aria-hidden="true" /> Release stop
                  </Btn>
                ) : (
                  <div className="space-y-2">
                    {kill === null || kill.active === null ? (
                      <div className="flex flex-wrap items-center gap-2">
                        <p className="min-w-40 flex-1 text-xs text-agent-ink-secondary">Retry the read before treating the team as running.</p>
                        <Btn variant="ghost" onClick={() => void loadKill()}>
                          <RefreshCw className="size-3.5" aria-hidden="true" /> Retry
                        </Btn>
                      </div>
                    ) : null}
                    <Field label="Reason for the stop" hint="Recorded on the stop and in the audit trail.">
                      <input value={engageReason} onChange={(event) => setEngageReason(event.target.value)} maxLength={500} className={inputCls} />
                    </Field>
                    <div className="flex flex-wrap items-center gap-2">
                      <Btn variant="danger" onClick={askEngage} disabled={engageDisabled}>
                        <OctagonAlert className="size-3.5" aria-hidden="true" /> Engage emergency stop
                      </Btn>
                      {engageDisabled ? <p className="text-xs text-agent-ink-secondary">Enter a reason to enable the stop.</p> : null}
                    </div>
                  </div>
                )}
              </div>
            )}
          </OpsCard>

          {/* Pause / resume */}
          <OpsCard
            id="teamops-pause"
            title="Pause and resume"
            description="Stop one bot without halting the whole team."
            icon={<Pause className="size-4" />}
            badge={rosterBadge}
          >
            <div className="space-y-2">
              {botActionError ? <ErrorBox message={botActionError} onRetry={props.onRetryBots} /> : null}
              {botNotice ? <Notice message={botNotice} /> : null}
              {props.botsError ? (
                <ErrorBox message={`The bot roster could not be read: ${props.botsError}`} onRetry={props.onRetryBots} />
              ) : props.botsLoading ? (
                <SkeletonList rows={3} />
              ) : props.bots === null ? (
                <EmptyState
                  title="Bot roster not reported"
                  hint="Refresh to ask the Gateway for the worker roster."
                  action={<Btn variant="ghost" onClick={props.onRetryBots}>Retry</Btn>}
                />
              ) : props.bots.length === 0 ? (
                <EmptyState title="No bots in the roster" hint="Pause and resume controls appear when the Gateway reports worker records." />
              ) : (
                <ul className="space-y-2">
                  {props.bots.map((bot) => {
                    const view = botPauseView(bot);
                    const busy = botBusy === bot.name;
                    return (
                      <li key={bot.id || bot.name} className="flex flex-wrap items-center gap-2.5 rounded-lg border border-agent-line-subtle px-2.5 py-2">
                        <span aria-hidden="true" className="grid size-8 shrink-0 place-items-center rounded-full bg-agent-surface-raised text-xs font-semibold text-agent-ink-secondary">
                          {botInitials(bot.name)}
                        </span>
                        <div className="min-w-0 flex-1">
                          <p className="truncate text-sm font-medium text-agent-ink-primary">{bot.name}</p>
                          <p className="truncate text-xs text-agent-ink-secondary">{bot.role}</p>
                        </div>
                        <div className="min-w-0 text-right">
                          <p className="flex items-center justify-end gap-1.5 text-xs font-medium text-agent-ink-secondary">
                            <span aria-hidden="true" className={`size-2 rounded-full ${view.dot}`} />
                            {view.label}
                          </p>
                          <p className="max-w-56 truncate text-xs text-agent-ink-tertiary">{view.detail}</p>
                        </div>
                        {view.paused ? (
                          <Btn variant="ghost" onClick={() => { void resume(bot); }} disabled={busy}>
                            {busy ? "Resuming…" : "Resume"}
                          </Btn>
                        ) : (
                          <Btn variant="ghost" onClick={() => askPause(bot)} disabled={busy}>
                            {busy ? "Pausing…" : "Pause"}
                          </Btn>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          </OpsCard>

          {/* Handoff */}
          <OpsCard
            id="teamops-handoff"
            title="Move work between bots"
            description="Hand an open task from one bot to another with an objective."
            icon={<ArrowRightLeft className="size-4" />}
          >
            <div className="space-y-2.5">
              {props.botsError ? <ErrorBox message={`The bot roster could not be read: ${props.botsError}`} onRetry={props.onRetryBots} /> : null}
              <Field label="Task">
                <input
                  value={handoff.task_id}
                  onChange={(event) => setHandoff({ ...handoff, task_id: event.target.value })}
                  placeholder="task-123"
                  className={`${inputCls} font-mono`}
                />
              </Field>
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <Field label="From">
                  <select
                    value={handoff.from_bot}
                    onChange={(event) => setHandoff({ ...handoff, from_bot: event.target.value })}
                    className={inputCls}
                  >
                    <option value="">Pick a bot…</option>
                    {(props.bots ?? []).map((bot) => (
                      <option key={bot.id || bot.name} value={bot.name}>{bot.name}</option>
                    ))}
                  </select>
                </Field>
                <Field label="To">
                  <select
                    value={handoff.to_bot}
                    onChange={(event) => setHandoff({ ...handoff, to_bot: event.target.value })}
                    className={inputCls}
                  >
                    <option value="">Pick a bot…</option>
                    {(props.bots ?? []).map((bot) => (
                      <option key={bot.id || bot.name} value={bot.name}>{bot.name}</option>
                    ))}
                  </select>
                </Field>
              </div>
              <Field label="Objective">
                <input
                  value={handoff.objective}
                  onChange={(event) => setHandoff({ ...handoff, objective: event.target.value })}
                  placeholder="Finish the API tests…"
                  className={inputCls}
                />
              </Field>
              <div className="flex flex-wrap items-center gap-2">
                <Btn onClick={() => { void submitHandoff(); }} disabled={!handoffValid || handoffBusy}>
                  {handoffBusy ? "Handing over…" : "Hand over"}
                </Btn>
                {!handoffValid ? (
                  <p className="text-xs text-agent-ink-secondary">Still needed: {handoffMissing.join(", ")}.</p>
                ) : null}
              </div>
              {handoffResult ? (
                <div aria-live="polite">
                  {handoffResult.tone === "success" ? (
                    <Notice message={handoffResult.message} />
                  ) : (
                    <ErrorBox message={handoffResult.message} onRetry={() => { void submitHandoff(); }} />
                  )}
                </div>
              ) : null}
            </div>
          </OpsCard>

          {/* Best bot */}
          <OpsCard
            id="teamops-match"
            title="Who is best for a job?"
            description="Rank the team for a described job. The Gateway matches capability and reputation."
            icon={<Search className="size-4" />}
          >
            <div className="space-y-2">
              <form
                className="flex flex-col gap-2 sm:flex-row sm:items-end"
                onSubmit={(event) => {
                  event.preventDefault();
                  void runMatch(matchQuery);
                }}
              >
                <Field label="Describe the job" className="flex-1">
                  <input
                    value={matchQuery}
                    onChange={(event) => setMatchQuery(event.target.value)}
                    placeholder="Review a pull request for security issues…"
                    className={inputCls}
                  />
                </Field>
                <Btn type="submit" disabled={!matchQuery.trim() || matchRead.status === "loading"}>Find</Btn>
              </form>

              {matchRead.status === "idle" ? (
                <p className="text-xs text-agent-ink-secondary">Results are ranked by the server when you search.</p>
              ) : matchRead.status === "loading" ? (
                <SkeletonList rows={2} />
              ) : matchRead.status === "error" ? (
                <ErrorBox message={`Bot matching failed: ${matchRead.reason}`} onRetry={() => { void runMatch(lastMatchQuery); }} />
              ) : matchRead.value.length === 0 ? (
                <EmptyState title="No matching bots" hint="The server ranked none for this description. Try a broader description." />
              ) : (
                <ol className="space-y-2">
                  {matchRead.value.map((match) => (
                    <li key={match.key} className="rounded-lg border border-agent-line-subtle px-2.5 py-2">
                      <div className="flex items-center gap-2">
                        <span className="grid size-6 shrink-0 place-items-center rounded-full bg-agent-surface-raised text-xs font-semibold text-agent-ink-secondary">
                          {match.rank}
                        </span>
                        <span className="min-w-0 flex-1 truncate text-sm font-medium text-agent-ink-primary">{match.bot}</span>
                        <span className="text-xs font-medium tabular-nums text-agent-ink-secondary">
                          {match.score === null ? "score not reported" : `score ${match.score.toFixed(2)}`}
                        </span>
                      </div>
                      <p className="mt-1 text-xs text-agent-ink-secondary">{match.reason}</p>
                    </li>
                  ))}
                </ol>
              )}
            </div>
          </OpsCard>
        </div>

        <div className="space-y-4">
          {/* Organization chart */}
          <OpsCard
            id="teamops-org"
            title="Organization chart"
            description="Who is on the team, their role and department."
            icon={<Network className="size-4" />}
            badge={orgTotal > 0 ? <span className="text-xs text-agent-ink-secondary">{orgTotal} bots</span> : null}
          >
            <StateBoundary
              loading={chartRead.status === "loading"}
              error={chartRead.status === "error" ? `Organization chart unavailable: ${chartRead.reason}` : null}
              empty={orgTotal === 0}
              emptyState={
                <EmptyState
                  title="No organization chart reported"
                  hint="The Gateway returned no departments or bots for the chart."
                  action={<Btn variant="ghost" onClick={() => void loadChart()}><RefreshCw className="size-3.5" aria-hidden="true" /> Retry</Btn>}
                />
              }
              skeleton={<SkeletonList rows={3} />}
              onRetry={() => void loadChart()}
            >
              
                <div className="space-y-3">
                  {orgVisible.map((group) => (
                    <div key={group.department}>
                      <h3 className="text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">{group.department}</h3>
                      <ul className="mt-1.5 space-y-1.5">
                        {group.rows.map((row) => (
                          <li key={row.key} className="rounded-lg border border-agent-line-subtle px-2.5 py-2">
                            <div className="flex items-center gap-2">
                              <span aria-hidden="true" className="grid size-6 shrink-0 place-items-center rounded-full bg-agent-surface-raised text-xs font-semibold text-agent-ink-secondary">
                                {botInitials(row.name)}
                              </span>
                              <span className="min-w-0 flex-1 truncate text-xs font-semibold text-agent-ink-primary">{row.name}</span>
                              {row.state ? (
                                <span className="rounded-full bg-agent-surface-raised px-2 py-0.5 text-xs text-agent-ink-secondary">{row.state}</span>
                              ) : null}
                            </div>
                            <p className="mt-1 text-xs text-agent-ink-secondary">{row.role}</p>
                            <p className="text-xs text-agent-ink-tertiary">Reports to: {row.reportsTo}</p>
                          </li>
                        ))}
                      </ul>
                    </div>
                  ))}
                </div>
                {orgTotal > ORG_PREVIEW_ROWS ? (
                  <Btn variant="ghost" className="mt-3" onClick={() => setShowAllOrg((shown) => !shown)} aria-expanded={showAllOrg}>
                    {showAllOrg ? `Show first ${ORG_PREVIEW_ROWS}` : `Show all ${orgTotal}`}
                  </Btn>
                ) : null}
                {chart !== null ? <DetailRows values={unprojectedFields(chart, ["data", "graph"])} /> : null}
              
            </StateBoundary>
          </OpsCard>

          {/* Audit trail */}
          <OpsCard
            id="teamops-events"
            title="Recent events"
            description="The team's audit trail, newest first."
            icon={<History className="size-4" />}
            badge={events !== null ? <span className="text-xs text-agent-ink-secondary">{events.length} shown</span> : null}
          >
            <StateBoundary
              loading={eventsRead.status === "loading"}
              error={eventsRead.status === "error" ? `Recent events unavailable: ${eventsRead.reason}` : null}
              empty={eventRows.length === 0}
              emptyState={
                <EmptyState
                  title="No events recorded"
                  hint="The Gateway returned an empty audit trail."
                  action={<Btn variant="ghost" onClick={() => void loadEvents()}><RefreshCw className="size-3.5" aria-hidden="true" /> Retry</Btn>}
                />
              }
              skeleton={<SkeletonList rows={4} />}
              onRetry={() => void loadEvents()}
            >
              <ol className="max-h-96 space-y-3 overflow-y-auto pr-1">
                {eventRows.map((event) => (
                  <li key={event.key} className="relative border-l border-agent-line-subtle pl-3">
                    <span aria-hidden="true" className="absolute -left-1 top-1.5 size-2 rounded-full bg-agent-ink-tertiary" />
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="rounded-full bg-agent-surface-raised px-2 py-0.5 text-xs font-medium text-agent-ink-secondary">{event.type}</span>
                      <span className="text-xs text-agent-ink-tertiary" title={absoluteStamp(event.time) ?? undefined}>
                        {clockTime(event.time) ?? "time not reported"}
                      </span>
                    </div>
                    <p className="mt-1 text-xs text-agent-ink-primary">{event.summary}</p>
                    <p className="text-xs text-agent-ink-tertiary">Actor: {event.actor}</p>
                    {event.extra.length > 0 ? <DetailRows values={Object.fromEntries(event.extra)} /> : null}
                  </li>
                ))}
              </ol>
            </StateBoundary>
          </OpsCard>
        </div>
      </div>

      <ConfirmDialog
        open={confirm !== null}
        onCancel={() => setConfirm(null)}
        onConfirm={async () => {
          const pending = confirm;
          if (!pending) return;
          await pending.run();
          setConfirm(null);
        }}
        title={confirm?.title ?? ""}
        {...(confirm === null ? {} : { description: confirm.description })}
        confirmLabel={confirm?.confirmLabel ?? "Confirm"}
        destructive={confirm?.destructive ?? false}
      />
    </div>
  );
}

/* ═══ Team workbench ═══════════════════════════════════════════════════════
 * The pre-existing group, swarm, job, inbox and company surfaces. They keep
 * their own reads and actions below the console.
 * ═══════════════════════════════════════════════════════════════════════ */

/** The slice of `document` the visibility-aware refresh depends on. */
export interface VisibilityHost {
  readonly hidden: boolean;
  addEventListener(type: "visibilitychange", listener: () => void): void;
  removeEventListener(type: "visibilitychange", listener: () => void): void;
}

/** The slice of `window` timers the visibility-aware refresh depends on. */
export interface IntervalHost {
  setInterval(handler: () => void, delay: number): number;
  clearInterval(id: number): void;
}

/**
 * Keep one interval running only while the document is visible.
 *
 * `start` creates the interval and returns its id; `onShow` runs once when a
 * hidden tab becomes visible again, before the interval resumes. A hidden tab
 * cannot show the result, so its interval is cleared instead of fetching (and
 * re-rendering) unseen.
 *
 * Returns the teardown. It clears the interval it currently owns and removes
 * the listener with the same references it added, so a StrictMode replay
 * (setup -> cleanup -> setup) leaves exactly one of each.
 */
export function followVisibility(
  start: () => number,
  onShow: () => void,
  host: VisibilityHost = document,
  timers: IntervalHost = window,
): () => void {
  let timer: number | null = host.hidden ? null : start();
  const onVisibilityChange = () => {
    if (timer !== null) {
      timers.clearInterval(timer);
      timer = null;
    }
    if (host.hidden) return;
    onShow();
    timer = start();
  };
  host.addEventListener("visibilitychange", onVisibilityChange);
  return () => {
    if (timer !== null) timers.clearInterval(timer);
    host.removeEventListener("visibilitychange", onVisibilityChange);
  };
}

/**
 * One failure flag per read, so a failed read names itself.
 *
 * The named keys are the reads this section performs; the index signature
 * keeps the tab counter (`readErrors[key]`) working for any key.
 */
interface ReadErrorMap {
  groups?: string | null;
  workers?: string | null;
  swarms?: string | null;
  jobs?: string | null;
  mcp?: string | null;
  digest?: string | null;
  kpis?: string | null;
  [key: string]: string | null | undefined;
}

export function TeamOpsSection(props: { threadId: string | null; mcpTasksAvailable: boolean | null }) {
  const [tab, setTab] = useState<SubTab>("groups");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  /** Bumped by the page-level Refresh so the operations console re-reads too. */
  const [opsRefresh, setOpsRefresh] = useState(0);
  /** Destructive-action confirmation rendered by the app's ConfirmDialog. */
  const [confirm, setConfirm] = useState<null | {
    title: string;
    description?: string;
    confirmLabel: string;
    destructive?: boolean;
    run: () => Promise<void>;
  }>(null);

  const [groups, setGroups] = useState<GroupRoom[]>([]);
  const [workerFleet, setWorkerFleet] = useState<WorkerFleet | null>(null);
  const [groupName, setGroupName] = useState("");
  const [groupMembers, setGroupMembers] = useState("");
  const [openGroup, setOpenGroup] = useState<string | null>(null);
  const [groupObjective, setGroupObjective] = useState("");

  const [swarms, setSwarms] = useState<Swarm[]>([]);
  const refreshingSwarmsRef = useRef(false);
  const [swarmObjective, setSwarmObjective] = useState("");
  const [swarmItemsInput, setSwarmItemsInput] = useState("");
  const [swarmMode, setSwarmMode] = useState("auto");
  const [swarmConcurrency, setSwarmConcurrency] = useState(4);
  const [lastSwarmProjection, setLastSwarmProjection] = useState<{ goal: string; projection: SwarmCostProjection | null } | null>(null);
  const [openSwarmBoard, setOpenSwarmBoard] = useState<string | null>(null);
  /**
   * Which swarm's structure panel is open.
   *
   * This panel exists because the data was already on the wire and unread:
   * `swarmDetails()` and `swarmMetrics()` were exported from `lib/teamops.ts`
   * with **no importer anywhere**, so a swarm rendered as one line of aggregate
   * counters. The task DAG, the assigned workers, the elected leader and the
   * event log were all being fetched by nobody.
   */
  const [openSwarmStructure, setOpenSwarmStructure] = useState<string | null>(null);
  /**
   * Swarm whose lifecycle request is in flight.
   *
   * `swarmAction` had no guard at all: every verb was `onClick={() => act(…)}`
   * against a plain `Btn`, which disables only on an empty draft it never
   * had. `POST /swarms/{id}/run-async` starts a background runner and
   * `POST /swarms/{id}/step` advances one scheduler tick, so a double-click
   * on "Run" started a second runner and on "Step" advanced the DAG twice —
   * on the one surface whose job is running many agents at once. One request
   * at a time: this names the acting swarm for its own label, and every
   * swarm's verbs disable while it is set because the guard refuses them.
   */
  const [busySwarm, setBusySwarm] = useState<string | null>(null);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [mcpTasks, setMcpTasks] = useState<Array<Record<string, unknown>>>([]);
  const [digest, setDigest] = useState("");
  const [kpis, setKpis] = useState<Array<Record<string, unknown>>>([]);
  /**
   * One flag per read, so a failure names ITSELF.
   *
   * `load()` used to wrap six independent reads in one `try`, so a
   * `/company/kpis` 500 set a single section-wide error while groups, swarms
   * and jobs still rendered, and the message could not say which read had
   * failed — the operator could not tell a KPI outage from a group-room one.
   * `MessagesSection` already models this with per-list flags
   * (MessagesSection.tsx:44-50); this is the same house pattern.
   */
  const [readErrors, setReadErrors] = useState<ReadErrorMap>({
    groups: null, workers: null, swarms: null, jobs: null, mcp: null, digest: null, kpis: null,
  });
  const markRead = useCallback(
    (key: string, value: string | null) => setReadErrors((prev) => ({ ...prev, [key]: value })),
    [],
  );

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    // Each read below settles independently: one failed fetch flags only that
    // list as unavailable, never a silent empty array that reads as "the server
    // said there is nothing" — and a /jobs 500 no longer discards the group and
    // swarm lists that already resolved. Every branch discloses its own reason.
    //
    // The `catch` is the net for anything that escapes them (a synchronous
    // throw while applying a malformed payload, say), so a failure can never
    // become an unhandled rejection with nothing on screen. It is kept as a
    // bare one-liner because
    // `test_fe_audit_teamops_read_honesty.test.mjs` pins its exact shape.
    try {
      const [g, w, s, j] = await Promise.allSettled([listGroups(), listWorkers(), listSwarms(), listJobs()]);
      if (g.status === "fulfilled") { setGroups(g.value); markRead("groups", null); }
      else { setGroups([]); markRead("groups", errMsg(g.reason)); }
      if (w.status === "fulfilled") { setWorkerFleet(w.value); markRead("workers", null); }
      else { setWorkerFleet(null); markRead("workers", errMsg(w.reason)); }
      if (s.status === "fulfilled") { setSwarms(s.value); markRead("swarms", null); }
      else { setSwarms([]); markRead("swarms", errMsg(s.reason)); }
      if (j.status === "fulfilled") { setJobs(j.value); markRead("jobs", null); }
      else { setJobs([]); markRead("jobs", errMsg(j.reason)); }

      if (props.threadId && props.mcpTasksAvailable) {
        try {
          setMcpTasks(await listMcpTasks(props.threadId));
          markRead("mcp", null);
        } catch (e) {
          setMcpTasks([]);
          markRead("mcp", errMsg(e));
        }
      } else {
        setMcpTasks([]);
        markRead("mcp", null);
      }

      const [d, k] = await Promise.allSettled([executiveDigest(), companyKpis()]);
      // `serverReason` keeps the Gateway's own sentence. Both reads 404 with
      // "No active organizations found" when no company is bootstrapped, and
      // `errMsg` would print "it may have been deleted" — a different claim.
      if (d.status === "fulfilled") { setDigest(d.value); markRead("digest", null); }
      else { setDigest(""); markRead("digest", serverReason(d.reason)); }
      if (k.status === "fulfilled") { setKpis(k.value); markRead("kpis", null); }
      else { setKpis([]); markRead("kpis", serverReason(k.reason)); }
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, [markRead, props.threadId, props.mcpTasksAvailable]);

  const refreshSwarms = useCallback(async () => {
    if (refreshingSwarmsRef.current) return;
    refreshingSwarmsRef.current = true;
    try {
      setSwarms(await listSwarms());
      setReadErrors((prev) => ({ ...prev, swarms: null }));
    } catch (e) {
      setReadErrors((prev) => ({ ...prev, swarms: errMsg(e) }));
    } finally {
      refreshingSwarmsRef.current = false;
    }
  }, []);

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
  }, [load]);

  // A lifecycle action returns when dispatch is accepted, not when the swarm
  // finishes. Refresh only this list while any swarm is non-terminal so the
  // operator sees worker progress and final state without refreshing all Team
  // Ops panels or relying on a manual page refresh. The helper pauses the
  // cadence in a hidden tab and catches up as soon as the tab is shown again.
  const shouldRefreshSwarms = hasRefreshableSwarms(swarms);
  useEffect(() => {
    if (!shouldRefreshSwarms) return;
    return followVisibility(
      () => window.setInterval(() => { void refreshSwarms(); }, 3_000),
      () => { void refreshSwarms(); },
    );
  }, [shouldRefreshSwarms, refreshSwarms]);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const act = async (fn: () => Promise<void>, ok?: string) => {
    try {
      await fn();
      if (ok) flash(ok);
      await load();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  /** One page-level refresh for the console and the workbench together. */
  const refreshAll = () => {
    setOpsRefresh((count) => count + 1);
    void load();
  };

  const submitSwarmPlan = () => {
    const goal = swarmObjective.trim();
    if (!goal) return;
    const items = swarmItemsInput.split(/\r?\n/).map((item) => item.trim()).filter(Boolean);
    if (items.length > 1000) {
      setError("A swarm can contain at most 1,000 work items.");
      return;
    }
    return act(async () => {
      const projection = await createSwarm(goal, {
        mode: swarmMode,
        maxConcurrency: swarmConcurrency,
        ...(items.length ? { items } : {}),
        // Map/reduce adds one gather task after the item workers.
        ...(items.length ? { maxTasks: Math.max(256, items.length + 1) } : {}),
      });
      setLastSwarmProjection({ goal, projection });
      setSwarmObjective("");
      setSwarmItemsInput("");
    }, "Swarm plan created. Use Run to start execution.");
  };

  /**
   * Per-room message-load state. `null` means "not loaded yet", which is a
   * different claim from `[]` ("the room is quiet"). The client used to swallow
   * a failed read into `[]`, so a 404/500 rendered "No messages yet — say hello
   * below" and this catch could never fire.
   */
  const [groupMsgs, setGroupMsgs] = useState<Record<string, Array<Record<string, unknown>> | null>>({});
  const [groupMsgError, setGroupMsgError] = useState<Record<string, string | null>>({});
  /** Room whose autonomous run is in flight; blocks a duplicate start. */
  const [runningGroup, setRunningGroup] = useState<string | null>(null);

  const autoRun = async (name: string) => {
    if (runningGroup) return;
    const objective = groupObjective.trim();
    if (!objective) return;
    setRunningGroup(name);
    try {
      await startGroupRun(name, objective);
      // Only clear the draft once the server has accepted the run.
      setGroupObjective("");
      flash(`Autonomous run started for ${name}.`);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setRunningGroup(null);
    }
  };

  /**
   * One swarm lifecycle verb, with the control disabled for the round trip.
   *
   * The re-read happens in `finally`, so a failed press still leaves the row in
   * its real state and the control usable again — the busy flag is a UI lock,
   * not a claim that anything succeeded.
   */
  const runSwarmAction = async (id: string, action: SwarmAction, body: Record<string, unknown> = {}) => {
    if (busySwarm) return;
    setBusySwarm(id);
    setError(null);
    try {
      await swarmAction(id, action, body);
      await load();
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusySwarm(null);
    }
  };

  /**
   * Read one room's messages. The first open and every Retry take this same
   * path, so a retry cannot drift from what the initial read did.
   */
  const loadGroupMessages = async (name: string) => {
    // Clear the old failure first: a success below must not leave it on screen,
    // and a second failure replaces it with its own reason.
    setGroupMsgError((prev) => ({ ...prev, [name]: null }));
    try {
      const ms = await groupMessages(name);
      setGroupMsgs((prev) => ({ ...prev, [name]: ms }));
    } catch (e) {
      // A failed read is NOT an empty room: say so, with the server's reason.
      setGroupMsgError((prev) => ({ ...prev, [name]: errMsg(e) }));
      setGroupMsgs((prev) => ({ ...prev, [name]: null }));
    }
  };

  const openMessages = async (name: string) => {
    const isOpen = openGroup === name;
    setOpenGroup(isOpen ? null : name);
    // `null` is a failed read, not a loaded one: reopening asks again instead
    // of leaving the room stuck on the old error with no way back.
    if (!isOpen && groupMsgs[name] == null) await loadGroupMessages(name);
  };

  /**
   * A tab count is a measurement. While its read is in flight, or after it
   * failed, the count is not zero — nothing has been measured. The tab used to
   * read "Group chats (0)" on first paint and again whenever the read failed,
   * which is a claim the server never made.
   */
  const tabCount = (n: number, key: string) =>
    loading ? "…" : readErrors[key] ? "?" : String(n);

  const tabs: Array<{ id: SubTab; label: string }> = [
    { id: "groups", label: `Group chats (${tabCount(groups.length, "groups")})` },
    { id: "workers", label: `Workers (${tabCount(workerFleet?.summary.reported ?? 0, "workers")})` },
    { id: "inbox", label: "Agent inbox" },
    { id: "swarms", label: `Swarms (${tabCount(swarms.length, "swarms")})` },
    { id: "arena", label: "Arena" },
    { id: "jobs", label: `Jobs (${tabCount(jobs.length, "jobs")})` },
    { id: "company", label: "Company" },
  ];

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = tabs.find((item) => item.id === id);
    if (next) setTab(next.id);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto px-4 py-5 w-full sm:px-6">
      <div className="mx-auto max-w-7xl space-y-6">
        <PageHeader
          title="Team Ops"
          description="Run the bot team like a manager: watch fleet health, stop or pause work, move tasks between bots, and review the organization and its audit trail."
          actions={
            <Btn variant="ghost" onClick={refreshAll}>
              <RefreshCw className="size-3.5" aria-hidden="true" /> Refresh
            </Btn>
          }
        />

        <section aria-labelledby="teamops-war-room-heading" className="space-y-4">
          <div>
            <h2 id="teamops-war-room-heading" className="text-base font-semibold text-agent-ink-primary">War room</h2>
            <p className="mt-0.5 max-w-2xl text-xs text-agent-ink-secondary">
              Fleet health, the emergency stop, bot handoffs, matching and the organization&apos;s audit trail.
            </p>
          </div>
          <OpsConsole
            bots={workerFleet?.workers ?? null}
            botsLoading={loading && workerFleet === null}
            botsError={readErrors.workers ?? null}
            onRetryBots={() => void load()}
            refreshToken={opsRefresh}
          />
        </section>

        <section aria-labelledby="team-workbench-heading" className="space-y-4 border-t border-agent-line-subtle pt-6">
          <div>
            <h2 id="team-workbench-heading" className="text-base font-semibold text-agent-ink-primary">Team workbench</h2>
            <p className="mt-0.5 max-w-2xl text-xs text-agent-ink-secondary">
              Several agents working together: group chats with turn-taking, swarms for parallel jobs, background jobs, and the autonomous-company briefing.
            </p>
          </div>
      {error && <ErrorBox message={error} onRetry={() => void load()} />}
      {/* Each read names itself, so "the Gateway is down" is never the whole
          story and no list silently reports an empty result for a failure. */}
      {readErrors.groups && <ErrorBox message={`Group rooms unavailable — failed to load, not empty. (${readErrors.groups})`} onRetry={() => void load()} />}
      {readErrors.workers && <ErrorBox message={`Worker fleet unavailable — heartbeat records could not be loaded. (${readErrors.workers})`} onRetry={() => void load()} />}
      {readErrors.swarms && <ErrorBox message={`Swarms unavailable — failed to load, not empty. (${readErrors.swarms})`} onRetry={() => void load()} />}
      {readErrors.jobs && <ErrorBox message={`Background jobs unavailable — failed to load, not empty. (${readErrors.jobs})`} onRetry={() => void load()} />}
      {readErrors.mcp && <ErrorBox message={`Durable tool tasks unavailable — failed to load, not empty. (${readErrors.mcp})`} onRetry={() => void load()} />}
      {readErrors.digest && <ErrorBox message={`Executive briefing unavailable — failed to load. (${readErrors.digest})`} onRetry={() => void load()} />}
      {readErrors.kpis && <ErrorBox message={`Key figures unavailable — failed to load, not zero. (${readErrors.kpis})`} onRetry={() => void load()} />}
      {notice && <Notice message={notice} />}

      <PageTabs
        items={tabs}
        value={tab}
        onChange={selectTab}
        variant="underline"
        aria-label="Team workbench views"
      />

      {tab === "workers" ? (
        <div role="tabpanel" aria-label="Workers" className="focus-visible:outline-none">
          <OpsCard id="teamops-workers" title="Worker fleet" description="Heartbeat-backed inventory of the workers the Gateway reports." icon={<Bot className="size-4" />}>
            <WorkerFleetPanel fleet={workerFleet ?? null} error={readErrors.workers ?? null} onRefresh={() => void load()} />
          </OpsCard>
        </div>
      ) : tab === "groups" ? (
        <div role="tabpanel" aria-label="Group chats" className="space-y-3 focus-visible:outline-none">
          <div className="rounded-2xl border border-border/60 bg-card p-4">
            <Field label="New group room" hint="Comma-separated member bot names, e.g. researcher, reviewer.">
              <div className="flex flex-col sm:flex-row gap-2">
                <input value={groupName} onChange={(e) => setGroupName(e.target.value)} placeholder="Room name…" className={inputCls} aria-label="Group room name" />
                <input value={groupMembers} onChange={(e) => setGroupMembers(e.target.value)} placeholder="researcher, reviewer" className={inputCls} aria-label="Group members" />
                <Btn onClick={() => { if (groupName.trim()) void act(() => createGroup(groupName.trim(), groupMembers.split(",").map((m) => m.trim()).filter(Boolean)).then(() => { setGroupName(""); setGroupMembers(""); }), "Room created."); }} disabled={!groupName.trim()}>
                  <Plus className="size-3.5" /> Create
                </Btn>
              </div>
            </Field>
          </div>
          <OpsCard id="teamops-group-rooms" title="Group rooms" description="Open a room to read its messages, mention bots, or start an autonomous run." icon={<MessagesSquare className="size-4" />}>
          {loading ? (
            <SkeletonList rows={4} />
          ) : readErrors.groups ? (
            <ErrorBox message={`Group rooms could not be read — this is a fetch failure, not an empty room list. (${readErrors.groups})`} onRetry={() => void load()} />
          ) : groups.length === 0 ? (
            <EmptyState title="No group rooms" hint="Create one above to let several bots discuss with turn-taking." />
          ) : (
            groups.map((g) => {
              // Read once per render so the message list's three states
              // (undefined / null / []) are distinguishable below.
              const loaded = groupMsgs[g.name];
              return (
              <div key={g.name} className="rounded-xl border border-border/60 bg-card">
                <button type="button" className="flex items-center gap-2 px-4 py-3 cursor-pointer text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus" onClick={() => void openMessages(g.name)}>
                  <span className="block text-sm font-semibold flex-1">{g.name || "unnamed room — the server sent no name"}</span>
                  {/* "0 members" claims a measured empty roster. A room whose
                      member list the server did not send has an unknown one. */}
                  <span className="text-xs text-muted-foreground">
                    {g.members.length === 0 ? "member list not reported" : `${g.members.length} members`}
                  </span>
                  {g.status ? (
                    <Badge tone="gray">{g.status}</Badge>
                  ) : (
                    <span className="text-xs text-muted-foreground">status not reported</span>
                  )}
                </button>
                {openGroup === g.name && (
                  <div className="px-4 pb-4 border-t border-border/50 pt-3 space-y-2">
                    <div className="space-y-1.5 max-h-56 overflow-y-auto">
                      {/* Three states, only one of which is an empty room.
                          `loaded` is read into a local so the narrowing is
                          explicit: undefined = not read yet, null = the read
                          produced no list, [] = the room is genuinely quiet. */}
                      {groupMsgError[g.name] ? (
                        <div className="space-y-1">
                          <p className="text-xs text-destructive">
                            Could not read this room&apos;s messages — {groupMsgError[g.name]}
                          </p>
                          <Btn variant="ghost" onClick={() => void loadGroupMessages(g.name)}>
                            <RefreshCw className="size-3.5" aria-hidden="true" /> Retry
                          </Btn>
                        </div>
                      ) : loaded == null ? (
                        <div className="space-y-1">
                          <p className="text-xs text-muted-foreground">
                            {loaded === undefined
                              ? "Loading messages…"
                              : "Messages unavailable — the Gateway did not return this room's history."}
                          </p>
                          {loaded === null && (
                            <Btn variant="ghost" onClick={() => void loadGroupMessages(g.name)}>
                              <RefreshCw className="size-3.5" aria-hidden="true" /> Retry
                            </Btn>
                          )}
                        </div>
                      ) : loaded.length === 0 ? (
                        <p className="text-xs text-muted-foreground">No messages yet — say hello below.</p>
                      ) : (
                        loaded.slice(-20).map((m) => (
                          <div key={`${textOf(m["author"]) ?? textOf(m["bot"]) ?? textOf(m["role"]) ?? "bot"}-${textOf(m["created_at"]) ?? textOf(m["timestamp"]) ?? textOf(m["at"]) ?? ""}-${(textOf(m["content"]) ?? textOf(m["text"]) ?? "").slice(0, 40)}`} className="text-xs rounded-lg bg-muted/40 px-2.5 py-1.5">
                            <span className="font-semibold">{textOf(m["author"]) ?? textOf(m["bot"]) ?? textOf(m["role"]) ?? "bot"}: </span>
                            {(textOf(m["content"]) ?? textOf(m["text"]) ?? JSON.stringify(m) ?? "").slice(0, 500)}
                            {rowStamp((m["created_at"] ?? m["timestamp"] ?? m["at"] ?? null) as TimeInput)}
                          </div>
                        ))
                      )}
                    </div>
                    <MentionComposer
                      room={g.name}
                      mode={g.mode ?? null}
                      moderator={g.moderator ?? null}
                      onSent={async () => {
                        const ms = await groupMessages(g.name);
                        setGroupMsgs((p) => ({ ...p, [g.name]: ms }));
                        // A successful send+re-read also clears an earlier failure.
                        setGroupMsgError((p) => ({ ...p, [g.name]: null }));
                      }}
                    />
                    <div className="flex gap-2">
                      <input value={groupObjective} onChange={(e) => setGroupObjective(e.target.value)} placeholder="Autonomous goal, e.g. Draft the launch plan…" className={inputCls} aria-label="Autonomous run objective" />
                      {/* Shape 5: POST /groups/{name}/runs mints a NEW run id per
                          request (backend/app/gateway/routers/groups.py:227) and
                          each run fans out to a subagent per member plus a
                          moderator pass. The objective used to be cleared only in
                          the `.then`, so a second click inside the request window
                          started a SECOND autonomous run — duplicate token spend
                          and a second record — while the button only disabled on
                          an EMPTY input. */}
                      <Btn
                        variant="ghost"
                        onClick={() => { if (groupObjective.trim()) void autoRun(g.name); }}
                        disabled={!groupObjective.trim() || runningGroup === g.name}
                      >
                        <Play className="size-3.5" /> {runningGroup === g.name ? "Starting…" : "Auto-run"}
                      </Btn>
                    </div>
                  </div>
                )}
              </div>
              );
            })
          )}
          </OpsCard>
        </div>
      ) : tab === "arena" ? (
        <div role="tabpanel" aria-label="Arena" className="focus-visible:outline-none">
          <OpsCard id="teamops-arena" title="Arena" description="Compare agent profiles by running one task through the arena." icon={<Swords className="size-4" />}>
            <ArenaPanel />
          </OpsCard>
        </div>
      ) : tab === "swarms" ? (
        <div role="tabpanel" aria-label="Swarms" className="space-y-3 focus-visible:outline-none">
          <div className="rounded-2xl border border-border/60 bg-card p-4">
            <Field label="Create a swarm plan" hint="Create a bounded DAG, then run it explicitly when you are ready.">
              <div className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_auto_auto_auto]">
                <input value={swarmObjective} onChange={(e) => setSwarmObjective(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") void submitSwarmPlan(); }} placeholder="Objective…" className={inputCls} aria-label="Swarm objective" />
                <label className="sr-only" htmlFor="swarm-mode">Swarm coordination mode</label>
                <select id="swarm-mode" aria-label="Swarm coordination mode" title="Choose the swarm topology; Auto routes from the goal and task graph" value={swarmMode} onChange={(event) => setSwarmMode(event.target.value)} className={inputCls}>
                  {SWARM_MODES.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
                </select>
                <label className="sr-only" htmlFor="swarm-concurrency">Maximum concurrent swarm tasks</label>
                <input id="swarm-concurrency" type="number" min={1} max={16} value={swarmConcurrency} aria-label="Maximum concurrent swarm tasks; current server ceiling is 16" title="Requested active task ceiling. The current Phoenix storage contract caps each swarm at 16 concurrent tasks; graph width, provider capacity and budget may lower actual parallelism." onChange={(event) => { const value = Number(event.target.value); if (Number.isInteger(value) && value >= 1 && value <= 16) setSwarmConcurrency(value); }} className={inputCls} />
                <Btn onClick={() => void submitSwarmPlan()} disabled={!swarmObjective.trim()}>
                  <Play className="size-3.5" /> Create plan
                </Btn>
              </div>
              <details className="mt-2 text-xs text-muted-foreground">
                <summary className="cursor-pointer">Optional fan-out work items</summary>
                <label className="mt-2 block" htmlFor="swarm-items">Add one independent work item per line (up to 1,000). Map–Reduce creates a gather task after the workers.</label>
                <textarea id="swarm-items" value={swarmItemsInput} onChange={(event) => setSwarmItemsInput(event.target.value)} rows={4} maxLength={1_000_000} placeholder="Item 1\nItem 2\nItem 3" className={`${inputCls} mt-1 w-full font-mono`} />
                <p>{swarmItemsInput.split(/\r?\n/).map((item) => item.trim()).filter(Boolean).length} / 1,000 work items · Requested concurrency is a ceiling; task graph width, runtime/provider limits and budget determine actual parallelism.</p>
              </details>
              {lastSwarmProjection && (
                <div className="mt-3 rounded-lg border border-border/60 bg-muted/30 p-3 text-xs" aria-live="polite">
                  <p className="font-semibold">Pre-run estimate · {lastSwarmProjection.goal}</p>
                  {lastSwarmProjection.projection ? (
                    <>
                      <p className="mt-1 text-muted-foreground">
                        Predicted critical path {lastSwarmProjection.projection.projected_wall_seconds.toFixed(1)}s
                        {lastSwarmProjection.projection.wall_budget_seconds === null
                          ? " · no wall-clock ceiling was set"
                          : ` · ${lastSwarmProjection.projection.wall_budget_seconds.toFixed(1)}s wall-clock ceiling`}
                        {lastSwarmProjection.projection.estimated_speedup === null
                          ? " · speedup not reported"
                          : ` · estimated speedup ${lastSwarmProjection.projection.estimated_speedup.toFixed(2)}×`}
                      </p>
                      <p className="mt-1 text-muted-foreground">
                        Tokens {lastSwarmProjection.projection.projected_tokens ?? "not estimated"}
                        {" · "}
                        Tool calls {lastSwarmProjection.projection.projected_tool_calls ?? "not estimated"}
                        {" · "}
                        {lastSwarmProjection.projection.estimate_method}
                      </p>
                    </>
                  ) : (
                    <p className="mt-1 text-agent-status-attention">The Gateway did not return a pre-run cost projection.</p>
                  )}
                </div>
              )}
            </Field>
          </div>
          <OpsCard id="teamops-swarm-list" title="Swarm plans" description="Each plan keeps its own lifecycle, structure panel and blackboard." icon={<Network className="size-4" />}>
          {loading ? (
            <SkeletonList rows={3} />
          ) : readErrors.swarms ? (
            <ErrorBox message={`Swarms could not be read — this is a fetch failure, not an empty swarm list. (${readErrors.swarms})`} onRetry={() => void load()} />
          ) : swarms.length === 0 ? (
            <EmptyState title="No swarms" hint="Create a bounded plan above, then run it when ready." />
          ) : (
            swarms.map((s) => {
              const p = swarmProgress(s.progress);
              const progress = swarmProgressView(s.progress);
              // "several agents working at the same time" is the whole point of
              // this surface, so a lifecycle press is disabled for the round
              // trip. `run-async` and `step` are the two that are not
              // idempotent: a second press inside the request window starts a
              // second background runner / advances the DAG a second tick.
              // The guard allows one request at a time, so every swarm's verbs
              // are locked while one is in flight; only the acting one says so.
              const busy = busySwarm === s.id;
              const locked = busySwarm !== null;
              return (
              <div key={s.id} className="rounded-xl border border-border/60 bg-card px-4 py-2.5">
                <div className="flex items-center gap-2 flex-wrap">
                  <p className="text-xs font-mono flex-1 min-w-32 break-all" title={s.id || undefined}>
                    {s.id ? s.id : "id not reported by the server"}
                  </p>
                  <Badge tone={s.status === "running" ? "blue" : "gray"}>{s.status || "status not reported"}</Badge>{s.mode && <Badge tone="gray">{s.mode}</Badge>}
                </div>
                {s.objective
                  ? <p className="text-xs text-muted-foreground mt-1 line-clamp-2">{s.objective}</p>
                  : <p className="text-xs text-muted-foreground mt-1">Objective not reported by the server.</p>}
                <p className="mt-1 text-xs text-muted-foreground">
                  Configured task concurrency ceiling: {s.maxConcurrency ?? "not reported"}
                  {" · "}Roster limit: {s.memberLimit ?? "not reported"} member profiles
                  {" · connected worker count is not reported here"}
                </p>
                {/* Every counter the server reported, each naming its own
                    absence, plus the ratio. The bar alone used to carry the
                    only numbers, in an aria-label nobody reads. */}
                <div className="mt-2">
                  <div
                    className="h-1.5 overflow-hidden rounded-full bg-muted"
                    aria-hidden="true"
                    data-swarm-progress={progress.fraction === null ? "not-reported" : "measured"}
                  >
                    {progress.fraction !== null && (
                      <div className="h-full rounded-full bg-primary transition-all" style={{ width: `${progress.fraction}%` }} />
                    )}
                  </div>
                  <progress
                    className="sr-only"
                    value={progress.fraction === null ? undefined : Math.round(progress.fraction)}
                    max={100}
                    aria-label={swarmProgressLabel(p)}
                    aria-valuetext={progress.label}
                  />
                  <p className="text-xs text-muted-foreground mt-1">
                    {p.measured
                      ? `${p.completed.note} of ${p.total.note} tasks complete`
                      : "Task progress not reported by the server."}
                    {" · "}running {p.running.note}
                    {" · "}pending {p.pending.note}
                    {p.failed.count !== null && p.failed.count > 0 && <>{" · "}failed {p.failed.note}</>}
                    {p.cancelled.count !== null && p.cancelled.count > 0 && <>{" · "}cancelled {p.cancelled.note}</>}
                  </p>
                </div>
                {s.terminalReason && (
                  <p className="text-xs text-muted-foreground mt-1">Stopped because: {s.terminalReason}</p>
                )}
                {isRestartRecoverable(s) && (
                  <p className="text-xs text-agent-status-attention mt-1" data-swarm-recovered-row>
                    Recovered after a process restart — work was requeued with fresh leases; Resume continues it,
                    Abandon cancels it with that reason recorded.
                  </p>
                )}
                <div className="flex gap-2 mt-2 flex-wrap">
                  <Btn
                    variant="ghost"
                    onClick={() => setOpenSwarmStructure((cur) => (cur === s.id ? null : s.id))}
                    aria-expanded={openSwarmStructure === s.id}
                  >
                    Structure
                  </Btn>
                  <Btn
                    variant="ghost"
                    onClick={() => setOpenSwarmBoard((cur) => (cur === s.id ? null : s.id))}
                    aria-expanded={openSwarmBoard === s.id}
                  >
                    Blackboard
                  </Btn>
                  {isRestartRecoverable(s) && (
                    <Btn
                      variant="ghost"
                      disabled={locked}
                      title={locked ? "A swarm request is still in flight" : "Cancel this recovered swarm; the reason is recorded on the plan"}
                      onClick={() => void runSwarmAction(s.id, "cancel", { reason: "abandoned_after_restart" })}
                    >
                      Abandon
                    </Btn>
                  )}
                  {swarmActions(s.status).map((a) => (
                    <Btn
                      key={a}
                      variant="ghost"
                      disabled={locked}
                      title={
                        busy
                          ? `A ${SWARM_ACTION_LABEL[a].toLowerCase()} request for this swarm is still in flight`
                          : locked
                            ? "Another swarm's request is still in flight"
                            : undefined
                      }
                      onClick={() => void runSwarmAction(s.id, a)}
                    >
                      {busy ? "Working…" : SWARM_ACTION_LABEL[a]}
                    </Btn>
                  ))}
                </div>
                {openSwarmBoard === s.id && (
                  <SwarmMessagesPanel
                    swarmId={s.id}
                    bots={(workerFleet?.workers ?? []).map((worker) => ({ id: worker.id, name: worker.name }))}
                  />
                )}
                {openSwarmStructure === s.id && <SwarmStructurePanel swarmId={s.id} />}
              </div>
              );
            })
          )}
          </OpsCard>
        </div>
      ) : tab === "jobs" ? (
        <div role="tabpanel" aria-label="Jobs" className="space-y-3 focus-visible:outline-none">
          {props.mcpTasksAvailable && (
            <div className="rounded-2xl border border-border/60 bg-card p-4">
              <p className="text-xs font-semibold mb-1.5">
                Long-running tool tasks in this chat ({readErrors.mcp ? "count unavailable" : mcpTasks.length})
              </p>
              {readErrors.mcp ? (
                <p className="text-xs text-muted-foreground">
                  This list could not be read, so the number of tasks is unknown
                  — it is not zero. See the banner above for the server&apos;s reason.
                </p>
              ) : mcpTasks.length === 0 ? (
                <p className="text-xs text-muted-foreground">None — durable tool work appears here.</p>
              ) : (
                mcpTasks.slice(0, 10).map((t) => {
                  const taskId = textOf(t["task_id"]) ?? textOf(t["id"]) ?? JSON.stringify(t) ?? "";
                  return (
                    <p key={taskId} className="text-xs font-mono rounded-lg bg-muted/40 px-2.5 py-1.5 mb-1 break-all">
                      {taskId.slice(0, 200)}
                    </p>
                  );
                })
              )}
            </div>
          )}
          <OpsCard id="teamops-jobs" title="Background jobs" description="Server-side jobs for long operations; cancel one to stop it." icon={<ListChecks className="size-4" />}>
          {loading ? (
            <SkeletonList rows={2} />
          ) : readErrors.jobs ? (
            <ErrorBox message={`Background jobs could not be read — this is a fetch failure, not an empty list. (${readErrors.jobs})`} onRetry={() => void load()} />
          ) : jobs.length === 0 ? (
            <EmptyState title="No background jobs" hint="Jobs are created by the server for long operations." />
          ) : (
            jobs.map((j) => (
              <div key={j.id || j.title} className="rounded-xl border border-border/60 bg-card px-4 py-2.5 flex items-center gap-2">
                <div className="flex-1 min-w-0">
                  <p className="text-xs font-mono truncate">{j.id || "id not reported by the server"}</p>
                  {/* The server has no `kind`: the display name is metadata.title. */}
                  <p className="text-xs text-muted-foreground">
                    {j.title}
                    {j.kind ? ` · ${j.kind}` : ""}
                  </p>
                  {j.error && <p className="text-xs text-destructive break-words">{j.error}</p>}
                </div>
                <Badge tone={jobStatusTone(j.status)}>{j.status}</Badge>
                {/* Icon-only with neither `title` nor an accessible name: a
                    screen reader announced "button" for a destructive action.
                    `Btn` forwards `title` but not `aria-label`, so the name is
                    carried as an `sr-only` child — which is what a screen
                    reader actually reads — and the id keeps the rows
                    distinguishable out of context. */}
                <Btn
                  variant="danger"
                  title={`Cancel background job ${j.id}`}
                  onClick={() =>
                    setConfirm({
                      title: "Cancel this job?",
                      confirmLabel: "Cancel job",
                      destructive: true,
                      run: () => act(() => cancelJob(j.id), "Cancelled."),
                    })
                  }
                >
                  <Ban className="size-3.5" aria-hidden="true" />
                  <span className="sr-only">Cancel background job {j.id}</span>
                </Btn>
              </div>
            ))
          )}
          </OpsCard>
        </div>
      ) : tab === "inbox" ? (
        <div role="tabpanel" aria-label="Agent inbox" className="focus-visible:outline-none">
          <OpsCard id="teamops-inbox" title="Agent inbox" description="Register the agents in this chat and read or send their messages." icon={<Inbox className="size-4" />}>
            <InboxPanel threadId={props.threadId} onError={setError} />
          </OpsCard>
        </div>
      ) : tab === "company" ? (
        <div role="tabpanel" aria-label="Company" className="space-y-3 focus-visible:outline-none">
          <KanbanBoard onError={setError} />
          <CompanyDigest digest={digest} />
          <div className="rounded-2xl border border-border/60 bg-card p-4">
            <p className="text-xs font-semibold mb-2">
              Key figures ({readErrors.kpis ? "count unavailable" : kpis.length})
            </p>
            {readErrors.kpis ? (
              <p className="text-xs text-muted-foreground">
                The key figures could not be read, so nothing here is a
                measurement. See the banner above for the server&apos;s reason.
              </p>
            ) : kpis.length === 0 ? (
              <p className="text-xs text-muted-foreground">The server reported no KPIs. That is an empty answer, not a measured zero.</p>
            ) : (
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                {kpis.slice(0, 12).map((k, i) => {
                  // `String(k.value ?? k.current ?? "")` rendered an EMPTY slot
                  // in the bold value position for a KPI the server sent
                  // without a value, and invented the name "KPI 3" for one
                  // without a label. Both are fabrications: an unnamed,
                  // unvalued tile is a claim the server never made.
                  const raw = k["value"] ?? k["current"];
                  const value =
                    raw === null || raw === undefined || raw === ""
                      ? "not reported"
                      : typeof raw === "number" || typeof raw === "boolean"
                        ? String(raw)
                        : textOf(raw) ?? "not reported";
                  const name = k["name"] ?? k["label"] ?? k["metric"];
                  const nameText =
                    typeof name === "number" || typeof name === "boolean" ? String(name) : textOf(name);
                  return (
                  <div key={nameText ?? JSON.stringify(k)} className="rounded-xl bg-muted/40 p-2.5">
                    <p className={`text-sm font-bold ${value === "not reported" ? "text-xs font-normal text-muted-foreground" : ""}`}>
                      {value}
                    </p>
                    <p className="text-xs text-muted-foreground">
                      {nameText ?? `unnamed figure ${i + 1} — the server sent no label`}
                    </p>
                  </div>
                  );
                })}
              </div>
            )}
          </div>
          <CompanyStatusBox />
        </div>
      ) : null}

      <ConfirmDialog
        open={confirm !== null}
        onCancel={() => setConfirm(null)}
        onConfirm={async () => {
          const pending = confirm;
          if (!pending) return;
          await pending.run();
          setConfirm(null);
        }}
        title={confirm?.title ?? ""}
        {...(confirm?.description === undefined ? {} : { description: confirm.description })}
        confirmLabel={confirm?.confirmLabel ?? "Confirm"}
        destructive={confirm?.destructive ?? false}
      />
        </section>
      </div>
    </div>
  );
}

/**
 * The swarm blackboard (GET /api/swarms/{swarm_id}/messages) plus a composer
 * (POST …/messages).
 *
 * A FAILED read is its own state. The empty state may only be shown for a read
 * that actually succeeded and returned no messages — otherwise an unreachable
 * or renamed route would render as "this swarm has posted nothing", which is a
 * lie about a feature the operator cannot use.
 */
/**
 * One swarm's structure: the task DAG, who is working, who leads, and what
 * happened.
 *
 * The three reads are independent and each can fail alone, so each renders its
 * own reason. A failed detail read must never look like a swarm with no tasks —
 * those are opposite claims, and this is the surface where a reader is trying to
 * find out whether the swarm is actually working.
 */
function SwarmStructurePanel(props: { swarmId: string }) {
  const [view, setView] = useState<SwarmStructureView | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [eventsError, setEventsError] = useState<string | null>(null);
  const [metricsError, setMetricsError] = useState<string | null>(null);
  const [telemetry, setTelemetry] = useState<ReturnType<typeof swarmTelemetryView> | null>(null);
  const [modeBadge, setModeBadge] = useState<ReturnType<typeof swarmModeBadge> | null>(null);
  const [runId, setRunId] = useState<string | null>(null);
  const [runTasks, setRunTasks] = useState<RunTasksProjection | null>(null);
  const [runTasksError, setRunTasksError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    // All reads start together and settle independently. `Promise.allSettled`
    // rather than `all`, because a swarm whose event log 404s still has a DAG
    // worth showing.
    // The leader is its own route: the metrics payload carries no election
    // block, so "no leader reported" from it alone was a claim about a read
    // that never happened.
    const [detail, events, metrics, leader] = await Promise.allSettled([
      swarmDetails(props.swarmId),
      swarmEvents(props.swarmId),
      swarmMetrics(props.swarmId),
      swarmLeader(props.swarmId),
    ]);
    setDetailError(detail.status === "rejected" ? errMsg(detail.reason) : null);
    setEventsError(events.status === "rejected" ? errMsg(events.reason) : null);
    setMetricsError(metrics.status === "rejected" ? errMsg(metrics.reason) : null);
    setTelemetry(metrics.status === "fulfilled" ? swarmTelemetryView(metrics.value) : null);
    if (detail.status === "fulfilled") {
      // The detail read succeeded; whether the Gateway reported a topology is
      // the badge's own disclosure ("not reported" is the honest gray). On a
      // rejected refresh the previously measured badge stays visible, like the
      // other reads.
      const root = (detail.value ?? {}) as Record<string, unknown>;
      setModeBadge(swarmModeBadge(root["mode"]));
      // A plan correlated to a run (Bot Mode 1.x) also gets the run's whole
      // task projection — the one read the graph plane and Team Ops share.
      // It is a separate request settling on its own: a swarm whose run
      // projection fails still has a DAG worth showing.
      const correlated = typeof root["run_id"] === "string" && root["run_id"] ? root["run_id"] : null;
      setRunId(correlated);
      if (correlated) {
        const forRun = correlated;
        fetchRunTasks(forRun)
          .then((projection) => setRunTasks(projection))
          .catch((err: unknown) => setRunTasksError(errMsg(err)));
      } else {
        setRunTasks(null);
        setRunTasksError(null);
      }
    }
    setView(
      swarmStructureView(
        detail.status === "fulfilled" ? detail.value : undefined,
        // `undefined` (not `[]`) on failure, so the view reports "could not be
        // read" instead of "the server reported no events".
        events.status === "fulfilled" ? events.value : undefined,
        leader.status === "fulfilled"
          ? { leader: leader.value.leader, error: null }
          : { leader: null, error: errMsg(leader.reason) },
      ),
    );
    setLoading(false);
  }, [props.swarmId]);

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
  }, [load]);

  if (loading) {
    return (
      <div className="mt-2 pt-2 border-t border-border/50">
        <SkeletonList rows={3} />
      </div>
    );
  }

  return (
    <div className="mt-2 pt-2 border-t border-border/50 space-y-3">
      {detailError && (
        <ErrorBox
          message={`This swarm's structure could not be read — the DAG below is empty because the read failed, not because the plan has no tasks. (${detailError})`}
          onRetry={() => void load()}
        />
      )}
      {eventsError && (
        <ErrorBox
          message={`This swarm's event log could not be read, so no timeline is shown. (${eventsError})`}
          onRetry={() => void load()}
        />
      )}
      {metricsError && (
        <ErrorBox
          message={`This swarm's measured telemetry could not be read. (${metricsError})`}
          onRetry={() => void load()}
        />
      )}

      {modeBadge && (
        <div className="rounded-lg border border-border/50 px-2.5 py-2" aria-live="polite">
          <p className="text-xs font-semibold">
            {modeBadge.mode ? (
              <>
                Topology: <span className="font-mono">{modeBadge.mode}</span> · {modeBadge.label}
              </>
            ) : (
              modeBadge.label
            )}
          </p>
          <p className="text-xs text-muted-foreground">{modeBadge.note}</p>
        </div>
      )}

      {telemetry && (
        <div className="rounded-lg border border-border/50 px-2.5 py-2 space-y-1">
          <p className="text-xs font-semibold">Measured execution signals</p>
          <p className="text-xs text-muted-foreground">Parallelism: {telemetry.parallelism}</p>
          <p className="text-xs text-muted-foreground">Meaningful completion: {telemetry.completion}</p>
          <p className="text-xs text-muted-foreground">
            Advisory risks: {telemetry.riskSignals.length > 0 ? telemetry.riskSignals.join(", ") : "none reported"}
          </p>
          <p className="text-xs text-muted-foreground">{telemetry.note}</p>
        </div>
      )}

      {runId && (
        <p className="text-xs text-muted-foreground" data-panel="run-tasks">
          <span className="font-medium text-foreground">Run tasks ({runId}): </span>
          {runTasksError ? (
            <span className="text-destructive">could not be read ({runTasksError}); this is not a zero-task answer.</span>
          ) : runTasks ? (
            <>
              {runTasks.count === 0
                ? "0 — every engine read clean and reported none."
                : `${runTasks.count} in the neutral contract (${Object.entries(runTasks.engines)
                    .map(([engine, count]) => `${engine} ${count}`)
                    .join(", ")}).`}
              {Object.entries(runTasks.engine_errors).map(([engine, reason]) => (
                <span key={engine} className="text-destructive">
                  {" "}
                  {engine} could not be read ({reason}).
                </span>
              ))}
            </>
          ) : (
            "reading…"
          )}
        </p>
      )}

      {view && (
        <>
          <div className="flex flex-wrap gap-3 text-xs">
            <span className="text-muted-foreground">
              leader{" "}
              {view.leader.leader ? (
                <span className="text-foreground font-medium">{view.leader.leader}</span>
              ) : (
                view.leader.note
              )}
              {view.leader.score !== null && (
                <span className="text-muted-foreground"> · score {view.leader.score}</span>
              )}
            </span>
            <span className="text-muted-foreground">
              {view.team.note
                ? view.team.note
                : `team: ${view.team.assigned} assigned · ${view.team.unassigned} unassigned`}
            </span>
            <span className="text-muted-foreground">
              {view.eventReadNote ?? `${view.events.length} event(s)`}
            </span>
          </div>
          {view.leader.method && (
            <p className="text-xs text-muted-foreground">
              elected by {view.leader.method}
              {view.leader.reason ? ` — ${view.leader.reason}` : ""}
            </p>
          )}

          <div className="space-y-1.5">
            <p className="text-xs font-semibold">Tasks ({view.tasks.length})</p>
            {view.taskReadNote && (
              <p className="text-xs text-muted-foreground">{view.taskReadNote}</p>
            )}
            {view.tasks.map((t) => (
              <div key={t.taskId} className="rounded-lg border border-border/50 px-2.5 py-2 space-y-1">
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="text-xs font-mono">{t.taskId}</span>
                  <Badge tone={t.stateTone}>{t.state ?? "state not reported"}</Badge>
                  {t.workerType && <Badge tone="gray">{t.workerType}</Badge>}
                  <span className="text-xs text-muted-foreground">
                    {t.worker ? `worker ${t.worker}` : t.workerNote}
                  </span>
                </div>
                <p className="text-xs text-muted-foreground">
                  {t.objective ?? t.objectiveNote}
                </p>
                <p className="text-xs text-muted-foreground">
                  {t.dependencyNote}
                  {" · "}
                  {t.durationSeconds === null
                    ? t.durationNote
                    : `${t.durationSeconds.toFixed(2)}s`}
                  {" · "}
                  {t.totalTokens === null ? t.tokenNote : `${t.totalTokens} tokens`}
                  {" · "}
                  {t.toolCalls === null ? t.toolCallNote : `${t.toolCalls} tool call(s)`}
                </p>
                <p className="text-xs text-muted-foreground">
                  requested model {t.requestedModel ?? t.requestedModelNote}
                  {" · "}
                  model evidenced {t.usedModels.length > 0 ? t.usedModels.join(", ") : t.usedModelNote}
                </p>
                {t.error && <p className="text-xs text-destructive">failed: {t.error}</p>}
                <p className={`text-xs ${t.acceptanceVerified === true ? "text-agent-status-online" : t.acceptanceVerified === false ? "text-destructive" : "text-agent-status-attention"}`}>
                  {t.acceptanceNote}
                </p>
                {t.citationNote && (
                  <p className="text-xs font-semibold text-agent-status-attention">
                    {t.citationNote}
                  </p>
                )}
                {t.summary && <p className="text-xs text-muted-foreground">{t.summary}</p>}
                {/* Not a summary: the server wrote raw model channel output here.
                    Saying so is the point — quoting it as the worker's answer
                    would present noise as a finding. */}
                {!t.summary && t.summaryNote === "the server stored raw model output here, not a summary written for display" && (
                  <p className="text-xs text-agent-status-attention">{t.summaryNote}</p>
                )}
              </div>
            ))}
          </div>

          {view.events.length > 0 && (
            <div className="space-y-1">
              <p className="text-xs font-semibold">Events ({view.events.length})</p>
              <div className="space-y-0.5">
                {view.events.map((e) => (
                  <p key={`${e.sequence ?? "noseq"}-${e.eventType}-${e.at ?? ""}-${e.taskId ?? ""}`} className="text-xs text-muted-foreground font-mono">
                    {e.sequence === null ? "—" : e.sequence}{" "}
                    <span className="text-foreground">{e.eventType}</span>
                    {e.taskId ? ` · ${e.taskId}` : ""}
                    {e.worker ? ` · ${e.worker}` : ""}
                    {e.at ? ` · ${absoluteStamp(e.at) ?? e.at}` : ""}
                  </p>
                ))}
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function SwarmMessagesPanel(props: { swarmId: string; bots: Array<{ id: string; name: string }> }) {
  const [messages, setMessages] = useState<SwarmMessage[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [draft, setDraft] = useState("");
  const [sender, setSender] = useState("");
  const [postError, setPostError] = useState<string | null>(null);
  const [posting, setPosting] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setMessages(await swarmMessages(props.swarmId));
      setLoadError(null);
    } catch (e) {
      setMessages([]);
      setLoadError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, [props.swarmId]);

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
  }, [load]);

  const post = async () => {
    const text = draft.trim();
    if (!text || !sender) return;
    setPosting(true);
    try {
      // The route attributes every message to a bot it can resolve (`from`)
      // and reads the body as `message`; the draft is cleared only after the
      // POST answered, so a refusal never looks like a sent message.
      await publishSwarmMessage(props.swarmId, { from: sender, content: text, topic: "general" });
      setDraft("");
      setPostError(null);
      await load();
    } catch (e) {
      setPostError(errMsg(e));
    } finally {
      setPosting(false);
    }
  };

  return (
    <div className="mt-2 pt-2 border-t border-border/50 space-y-2">
      <StateBoundary
        loading={loading}
        error={loadError ? `Blackboard unavailable: ${loadError}` : null}
        empty={messages.length === 0}
        emptyState={<p className="text-xs text-muted-foreground">No messages on this swarm blackboard yet.</p>}
        skeleton={<SkeletonList rows={2} />}
        onRetry={() => void load()}
      >
        
          <div className="space-y-1.5 max-h-56 overflow-y-auto">
            {messages.map((m, index) => (
              <div key={m.id || `${index}-${m.createdAt ?? ""}`} className="text-xs rounded-lg bg-muted/40 px-2.5 py-1.5">
                <p className="font-semibold">
                  {m.fromBot ?? "sender not reported"}
                  {m.toBot ? <span className="font-normal text-muted-foreground"> → {m.toBot}</span> : null}
                  {m.topic ? <span className="font-normal text-muted-foreground"> · {m.topic}</span> : null}
                  {m.kind ? <span className="font-normal text-muted-foreground"> · {m.kind}</span> : null}
                  {rowStamp(m.createdAt)}
                </p>
                <p className="whitespace-pre-wrap break-words">{m.content}</p>
              </div>
            ))}
          </div>
          <p className="text-xs text-muted-foreground">
            The gateway serves the newest {SWARM_MESSAGE_WINDOW} messages; older entries are not shown.
          </p>
        
      </StateBoundary>
      {postError && <ErrorBox message={`Could not post: ${postError}`} onRetry={() => void post()} />}
      {props.bots.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          No bot identity is available to post as: the route attributes every message to an existing bot
          (<span className="font-mono">from</span>), and no bots were read.
        </p>
      ) : (
        <label className="flex items-center gap-1.5 text-xs text-muted-foreground">
          Post as
          <select
            value={sender}
            onChange={(e) => setSender(e.target.value)}
            className={inputCls}
            aria-label={`Bot to post as on swarm ${props.swarmId}`}
          >
            <option value="">choose a bot…</option>
            {props.bots.map((bot, index) => (
              <option key={bot.id || bot.name || index} value={bot.id || bot.name}>
                {bot.name || bot.id || "unnamed bot"}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="flex gap-2">
        <input
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => { if (e.key === "Enter") void post(); }}
          placeholder="Post to the blackboard…"
          className={inputCls}
          aria-label={`Post to the blackboard of swarm ${props.swarmId}`}
        />
        <Btn onClick={() => void post()} disabled={posting || !draft.trim() || !sender}>
          <Send className="size-3.5" /> Post
        </Btn>
      </div>
    </div>
  );
}

/**
 * The briefing, or an honest statement of its absence.
 *
 * `executiveDigest` used to resolve a fixed sentence on failure, and this card
 * rendered whatever string it got in the same muted prose as a real briefing —
 * so a down Gateway read exactly like a quiet company. The three states are now
 * separate: a real briefing, a read that failed (the section's `readErrors
 * .digest` banner carries the reason), and a read that succeeded with no text.
 */
function CompanyDigest(props: { digest: string }) {
  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4">
      <p className="text-xs font-semibold mb-1.5">Executive briefing</p>
      {props.digest ? (
        <p className="text-xs text-muted-foreground leading-relaxed whitespace-pre-wrap">{props.digest}</p>
      ) : (
        <p className="text-xs text-muted-foreground">
          The server returned no briefing text. That is an empty answer, not a
          measured &quot;nothing to report&quot; — see the banner above if the read
          itself failed.
        </p>
      )}
    </div>
  );
}

/**
 * The company's own status document, or the reason the server gave for not
 * having one.
 *
 * This used to be `companyStatus().then(setStatus).catch(() => setStatus(null))`
 * with `if (!status) return null`. That is the catch-and-empty the honesty rules
 * forbid: `GET /api/company/status` answers **404 "No active organizations
 * found. Bootstrap a company first."** whenever no company has been
 * bootstrapped, so the single most common real answer made this box vanish
 * without a trace — a user had no way to learn the feature existed, let alone
 * that it needed setting up.
 *
 * A failure now renders as a visible notice carrying the server's own `detail`.
 */
function CompanyStatusBox() {
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notConfigured, setNotConfigured] = useState(false);
  useEffect(() => {
    companyStatus().then(
      (s) => {
        setStatus(s);
        setError(null);
        setNotConfigured(false);
      },
      (e) => {
        setStatus(null);
        // The 404 "No active organizations found. Bootstrap a company first."
        // is the server's own setup instruction. `errMsg` rewrites any 404 to
        // "Not found — it may have been deleted.", which would tell the operator
        // their company was lost when the truth is it was never created.
        setNotConfigured(isNoCompanyConfigured(e));
        setError(serverReason(e));
      },
    );
  }, []);
  if (error) {
    return (
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <p className="text-xs font-semibold mb-1">Company status</p>
        {notConfigured ? (
          <>
            <p className="text-xs text-muted-foreground">{NO_COMPANY_CONFIGURED_VIEW.title}</p>
            <p className="text-xs text-muted-foreground mt-1">{NO_COMPANY_CONFIGURED_VIEW.hint}</p>
          </>
        ) : (
          <>
            <p className="text-xs text-muted-foreground">
              The Gateway did not report a company. It said: {error}
            </p>
            <p className="text-xs text-muted-foreground mt-1">
              This is a server answer, not a failure to read: nothing here is a
              measurement of a running company.
            </p>
          </>
        )}
      </div>
    );
  }
  if (!status) return null;
  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4">
      <p className="text-xs font-semibold mb-2">Company status</p>
      <dl className="max-h-56 space-y-1.5 overflow-y-auto">
        {Object.entries(status).map(([key, value]) => (
          <div key={key} className="grid grid-cols-[minmax(0,10rem)_minmax(0,1fr)] gap-2 text-xs">
            <dt className="truncate font-medium text-muted-foreground">{key}</dt>
            <dd className="break-words">{describeServerValue(value)}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/**
 * The company's own work board, straight from `GET /api/company/kanban/tasks`.
 *
 * Three measured defects lived here and all three are the same shape — the
 * board drew a conclusion the server never sent:
 *
 *  1. **Cards vanished.** Bucketing was `tasks.filter((t) => t.status ===
 *     col.id)` over four columns, but the server's `TaskStatus` enum has SIX
 *     values (`backlog | todo | in_progress | review | done | blocked`,
 *     alpha/company/kanban.py:18). Measured with rows of `backlog`, `todo` and
 *     `in_progress`: the header read **"Work board (3)"** and **one** card was
 *     rendered. A `blocked` card was equally invisible. The count and the
 *     board disagreed and nothing said why.
 *  2. **Both move buttons rewrote the card to "To do."** `order.indexOf(s)`
 *     is `-1` for an unmodelled status, so `order[min(3, max(0, -1 ± 1))]` is
 *     `order[0]` — in BOTH directions — and `disabled` keyed on the raw
 *     status, so the buttons looked live. A `blocked` card therefore
 *     un-blocked itself, discarding the reason, on either click.
 *  3. **The move buttons were `?`.** A bare ASCII question mark was the entire
 *     visible content of both controls (verified byte-wise), and the assignee
 *     line began with a literal `??`.
 *
 * Now: a card whose status no column holds is rendered in one explicitly
 * labelled "other statuses" column rather than dropped, a move the board cannot
 * express is refused and says so, and both controls carry a glyph and a name.
 */
function KanbanBoard(props: { onError: (m: string) => void }) {
  const [tasks, setTasks] = useState<KanbanTask[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  /** The board is absent because no company was bootstrapped, not broken. */
  const [notConfigured, setNotConfigured] = useState(false);
  /** Card id whose move is in flight — a double-click must not double-post. */
  const [busyCard, setBusyCard] = useState<string | null>(null);
  /** Columns the operator asked to see in full; each otherwise renders 12 cards. */
  const [expandedColumns, setExpandedColumns] = useState<Record<string, boolean>>({});
  const onError = props.onError;

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setTasks(await listKanbanTasks());
      setLoadError(null);
      setNotConfigured(false);
    } catch (e) {
      // Own error state, not only the section's: `listKanbanTasks` rejects, and
      // a section-wide banner does not say which of the four reads failed.
      const reason = serverReason(e);
      const missing = isNoCompanyConfigured(e);
      setNotConfigured(missing);
      setLoadError(reason);
      onError(missing ? NO_COMPANY_CONFIGURED_VIEW.title : `Work board unavailable — ${reason}`);
    } finally {
      setLoading(false);
    }
  }, [onError]);

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
  }, [load]);

  const move = async (t: KanbanTask, dir: 1 | -1) => {
    if (busyCard) return;
    const next = nextKanbanStatus(t.status, dir);
    if (!next) return; // no column to move into; the buttons are disabled instead
    setBusyCard(t.id);
    try {
      await moveKanbanTask(t.id, next, `Moved by UI from ${t.status}`, {
        // The row knows its own owner: the board it was read from, the
        // durable id behind a namespaced id, and the version it read.
        boardId: t.boardId ?? null,
        cardId: t.cardId ?? null,
        expectedVersion: t.version ?? null,
      });
      await load();
    } catch (e) {
      props.onError(errMsg(e));
    } finally {
      setBusyCard(null);
    }
  };

  if (loading) return <SkeletonList rows={2} />;
  if (loadError) {
    // "No company configured" is a setup fact, not a fetch failure — calling it
    // one would send the operator looking for a broken network instead of the
    // bootstrap step the Gateway named.
    return (
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <p className="text-xs font-semibold mb-1.5">Work board</p>
        {notConfigured ? (
          <EmptyState title={NO_COMPANY_CONFIGURED_VIEW.title} hint={NO_COMPANY_CONFIGURED_VIEW.hint} />
        ) : (
          <ErrorBox message={`Work board could not be read — this is a fetch failure, not an empty board. (${loadError})`} onRetry={() => void load()} />
        )}
      </div>
    );
  }
  if (tasks.length === 0) {
    return (
      <div className="rounded-xl border border-border/60 bg-card/50 p-3">
        <EmptyState
          title="No work-board cards reported"
          hint="The server reported an empty board — refresh if you expected cards."
        />
      </div>
    );
  }

  // Cards the four columns cannot hold: `backlog`, `blocked`, and any status a
  // newer Gateway introduces. Rendered, named, and counted — never dropped.
  const other = unmappedKanbanTasks(tasks);
  const inColumns = tasks.length - other.length;
  const columns: Array<{ id: string; label: string; hint: string; items: KanbanTask[] }> = [
    ...KANBAN_COLUMNS.map((c) => ({ ...c, items: tasks.filter((t) => t.status === c.id) })),
    { id: UNMAPPED_COLUMN_ID, label: "Other statuses", hint: "Not shown in the columns above", items: other },
  ].filter((c) => c.items.length > 0 || c.id !== UNMAPPED_COLUMN_ID);

  // `move` accepts one request at a time, so every arrow on every card is
  // locked while one move saves. A per-card lock left the other cards looking
  // enabled while their clicks were silently dropped by the guard.
  const locked = busyCard !== null;

  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4">
      <div className="flex items-center gap-2 mb-3">
        <p className="text-xs font-semibold flex-1">
          Work board ({tasks.length})
          {/* The count and the board used to disagree with no explanation. */}
          {other.length > 0 && (
            <span className="font-normal text-muted-foreground">
              {" "}— {inColumns} in the columns below, {other.length} in other statuses
            </span>
          )}
        </p>
        {locked && (
          <span className="text-xs text-muted-foreground inline-flex items-center gap-1">
            <CircleSlash className="size-3" aria-hidden="true" /> Another card's move is still saving; all moves are locked.
          </span>
        )}
        <Btn variant="ghost" onClick={() => void load()}>
          <RefreshCw className="size-3.5" aria-hidden="true" /> Refresh
        </Btn>
      </div>
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
        {columns.map((col) => (
            <div key={col.id} className="rounded-xl bg-muted/40 p-2 space-y-1.5">
              <p className="text-xs font-bold px-1">{col.label} ({col.items.length})</p>
              <p className="text-xs text-muted-foreground px-1 -mt-1">{col.hint}</p>
              {col.items.slice(0, expandedColumns[col.id] ? col.items.length : 12).map((t) => {
                const back = nextKanbanStatus(t.status, -1);
                const fwd = nextKanbanStatus(t.status, 1);
                const busy = busyCard === t.id;
                const label = t.title || t.id || "(untitled card)";
                // Another card's save holds the single-move guard; an arrow that
                // looked enabled here would drop its click, so it says why.
                const lockedReason = locked && !busy ? "Another card's move is still saving" : null;
                return (
                <div key={t.id} className="rounded-lg bg-card border border-border/60 p-2">
                  <p className="text-xs font-medium leading-snug">{label}</p>
                  {/* The server's stage, named — including when this build has
                      no column for it, which is why it is in this column. */}
                  <p className="text-xs text-muted-foreground mt-0.5">
                    stage: {t.status ? (kanbanStatusLabel(t.status) ?? `unrecognised ("${t.status}")`) : "not reported by the server"}
                  </p>
                  {t.assignee && (
                    <p className="text-xs text-muted-foreground mt-0.5 inline-flex items-center gap-1">
                      <User className="size-3" aria-hidden="true" /> {t.assignee}
                    </p>
                  )}
                  {t.updatedAt && (
                    <p className="text-xs text-muted-foreground mt-0.5">
                      server updated {clockTime(t.updatedAt * 1000) ?? "at an unreadable time"}
                    </p>
                  )}
                  <div className="flex gap-1 mt-1.5">
                    <button
                      type="button"
                      onClick={() => void move(t, -1)}
                      disabled={!back || locked}
                      className="p-0.5 rounded bg-muted hover:bg-muted/70 disabled:opacity-30"
                      title={lockedReason ?? (back ? `Move "${label}" back to ${kanbanStatusLabel(back) ?? back}` : "This card is in the first column the board shows")}
                      aria-label={lockedReason ? `Move ${label} back — ${lockedReason}` : back ? `Move ${label} back to ${kanbanStatusLabel(back) ?? back}` : `Move ${label} back — not available`}
                    >
                      <ChevronLeft className="size-3.5" aria-hidden="true" />
                    </button>
                    <button
                      type="button"
                      onClick={() => void move(t, 1)}
                      disabled={!fwd || locked}
                      className="p-0.5 rounded bg-muted hover:bg-muted/70 disabled:opacity-30"
                      title={lockedReason ?? (fwd ? `Move "${label}" forward to ${kanbanStatusLabel(fwd) ?? fwd}` : "This card is in the last column the board shows, or its stage is not one the board can move")}
                      aria-label={lockedReason ? `Move ${label} forward — ${lockedReason}` : fwd ? `Move ${label} forward to ${kanbanStatusLabel(fwd) ?? fwd}` : `Move ${label} forward — not available`}
                    >
                      <ChevronRight className="size-3.5" aria-hidden="true" />
                    </button>
                    {busy && (
                      <span className="text-xs text-muted-foreground inline-flex items-center gap-1">
                        <CircleSlash className="size-3" aria-hidden="true" /> saving…
                      </span>
                    )}
                  </div>
                </div>
                );
              })}
              {col.items.length === 0 && <p className="text-xs text-muted-foreground px-1 py-2">No cards in this column</p>}
              {col.items.length > 12 && (
                <button
                  type="button"
                  onClick={() =>
                    setExpandedColumns((current) => ({ ...current, [col.id]: !current[col.id] }))
                  }
                  className="w-full rounded bg-muted px-1 py-1 text-xs text-muted-foreground hover:bg-muted/70"
                >
                  {expandedColumns[col.id]
                    ? "Show the first 12"
                    : `Show all ${col.items.length} cards (12 shown)`}
                </button>
              )}
            </div>
        ))}
      </div>
    </div>
  );
}

function InboxPanel(props: { threadId: string | null; onError: (m: string) => void }) {
  const { threadId, onError } = props;
  // Both lists are reads, not facts: an array seeded to [] rendered "(0)" and
  // "Nobody registered yet" / "No messages" while loading and after a failure
  // - a measured-empty claim the server never made.
  const [roster, setRoster] = useState<ReadState<RosterAgent[]>>({ status: "loading" });
  const [who, setWho] = useState("");
  const [msgs, setMsgs] = useState<ReadState<InboxMessage[]>>({ status: "loading" });
  const [showRegister, setShowRegister] = useState(false);
  const [regName, setRegName] = useState("");
  const [sendTo, setSendTo] = useState("");
  const [sendText, setSendText] = useState("");

  const loadRoster = useCallback(async () => {
    if (!threadId) return;
    setRoster({ status: "loading" });
    try {
      const r = await fetchRoster(threadId);
      setRoster({ status: "ready", value: r });
      const first = r[0];
      // Functional update: reading `who` here would put it in the callback's
      // dependencies, so the reset effect would re-run on every selection.
      if (first) setWho((current) => current || first.name);
    } catch (e) {
      setRoster({ status: "error", reason: errMsg(e) });
      onError(errMsg(e));
    }
  }, [threadId, onError]);

  const loadInbox = async (agent: string) => {
    if (!props.threadId || !agent) return;
    setMsgs({ status: "loading" });
    try {
      setMsgs({ status: "ready", value: await fetchInbox(props.threadId, agent) });
    } catch (e) {
      setMsgs({ status: "error", reason: errMsg(e) });
      props.onError(errMsg(e));
    }
  };

  // A different roster read (thread changed) invalidates the inbox view state;
  // adjusting it during render keeps it out of the read effect.
  const [loadedRosterBy, setLoadedRosterBy] = useState(() => loadRoster);
  if (loadRoster !== loadedRosterBy) {
    setLoadedRosterBy(loadRoster);
    setRoster({ status: "loading" });
    setMsgs({ status: "loading" });
    setWho("");
  }

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await loadRoster();
    })();
  }, [loadRoster]);

  useEffect(() => {
    if (!who || !threadId) return;
    let live = true;
    void (async () => {
      setMsgs({ status: "loading" });
      try {
        const result = await fetchInbox(threadId, who);
        if (live) setMsgs({ status: "ready", value: result });
      } catch (e) {
        if (live) {
          setMsgs({ status: "error", reason: errMsg(e) });
          onError(errMsg(e));
        }
      }
    })();
    return () => { live = false; };
  }, [who, threadId, onError]);

  if (!props.threadId) {
    return <EmptyState title="Pick a chat first" hint="The agent inbox lives inside a conversation." />;
  }

  // The roster is a read: only a ready one has names to offer.
  const agents = roster.status === "ready" ? roster.value : [];

  return (
    <div className="space-y-2">
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <div className="flex items-center gap-2 mb-2">
          <p className="text-xs font-semibold flex-1">Who's in this chat ({readCount(roster)})</p>
          <Btn variant="ghost" onClick={() => void loadRoster()}>
            <RefreshCw className="size-3.5" /> Refresh
          </Btn>
          <Btn variant="ghost" onClick={() => setShowRegister((v) => !v)}>
            <Plus className="size-3.5" /> Add agent
          </Btn>
        </div>
        {showRegister && (
          <div className="flex gap-2 mb-2">
            <input value={regName} onChange={(e) => setRegName(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && regName.trim() && props.threadId) void registerRosterAgent(props.threadId, regName.trim()).then(() => { setRegName(""); setShowRegister(false); void loadRoster(); }).catch((e) => props.onError(errMsg(e))); }} placeholder="Agent name, e.g. researcher…" className={inputCls} aria-label="Agent name" />
            <Btn onClick={() => { if (regName.trim() && props.threadId) void registerRosterAgent(props.threadId, regName.trim()).then(() => { setRegName(""); setShowRegister(false); void loadRoster(); }).catch((e) => props.onError(errMsg(e))); }}>Add</Btn>
          </div>
        )}
        <StateBoundary
          loading={roster.status === "loading"}
          error={roster.status === "error" ? `The bot roster could not be read: ${roster.reason}` : null}
          onRetry={() => void loadRoster()}
          empty={roster.status === "ready" && roster.value.length === 0}
          emptyState={<p className="text-xs text-muted-foreground">Nobody registered yet — add the agents working here.</p>}
        >
          <div className="flex gap-1.5 flex-wrap">
            {agents.map((a) => (
              <button key={a.name} type="button" onClick={() => setWho(a.name)} className={`text-xs px-2.5 py-1.5 rounded-lg border font-medium ${who === a.name ? "border-primary bg-primary/10 text-primary" : "border-border/70 text-muted-foreground hover:text-foreground"}`}>
                {a.name} — {a.status}
              </button>
            ))}
          </div>
        </StateBoundary>
      </div>

      {who && (
        <div className="rounded-2xl border border-border/60 bg-card p-4 space-y-2">
          <p className="text-xs font-semibold">Inbox: {who} ({readCount(msgs)})</p>
          <div className="space-y-1.5 max-h-56 overflow-y-auto">
            <StateBoundary
              loading={msgs.status === "loading"}
              error={msgs.status === "error" ? `The inbox could not be read: ${msgs.reason}` : null}
              onRetry={() => void loadInbox(who)}
              empty={msgs.status === "ready" && msgs.value.length === 0}
              emptyState={<p className="text-xs text-muted-foreground">No messages — write one below.</p>}
            >
              {msgs.status === "ready" && msgs.value.slice(-20).map((m) => (
                <div key={m.id} className="text-xs rounded-lg bg-muted/40 px-2.5 py-1.5">
                  <span className="font-semibold">{m.from || "?"} → {m.to || "all"}: </span>
                  {m.content.slice(0, 500)}
                  {rowStamp(m.createdAt)}
                </div>
              ))}
            </StateBoundary>
          </div>
          <div className="flex flex-col sm:flex-row gap-2">
            <select value={sendTo} onChange={(e) => setSendTo(e.target.value)} className={`${inputCls} sm:max-w-40`} aria-label="Send to">
              <option value="">Everyone</option>
              {agents.filter((a) => a.name !== who).map((a) => (
                <option key={a.name} value={a.name}>{a.name}</option>
              ))}
            </select>
            <input value={sendText} onChange={(e) => setSendText(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && sendText.trim() && props.threadId) void sendAgentMessage(props.threadId, who, sendTo || "all", sendText.trim()).then(() => { setSendText(""); void loadInbox(who); }).catch((er) => props.onError(errMsg(er))); }} placeholder={`Message as ${who}…`} className={inputCls} aria-label="Agent message" />
            <Btn onClick={() => { if (sendText.trim() && props.threadId) void sendAgentMessage(props.threadId, who, sendTo || "all", sendText.trim()).then(() => { setSendText(""); void loadInbox(who); }).catch((er) => props.onError(errMsg(er))); }}>
              <Send className="size-3.5" /> Send
            </Btn>
          </div>
        </div>
      )}
    </div>
  );
}
