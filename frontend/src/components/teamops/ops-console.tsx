"use client";

import {
  ArrowRightLeft,
  History,
  Network,
  OctagonAlert,
  Pause,
  Play,
  RefreshCw,
  Search,
} from "lucide-react";
import { type Dispatch, type SetStateAction, useCallback, useEffect, useState } from "react";
import { StateBoundary } from "@/components/patterns";
import { PendingActionDialog } from "@/components/primitives/overlays/ConfirmDialog";
import {
  describeServerValue,
  OpsCard,
  type OpsConfirm,
  type ReadState,
  textOf,
} from "@/components/teamops/shared";
import { Btn, EmptyState, ErrorBox, Field, inputCls, Notice, SkeletonList } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  fleetHealth,
  handoffTask,
  type KillSwitchState,
  killSwitchState,
  matchBots,
  orgChart,
  orgEvents,
  pauseBot,
  resumeBot,
  setKillSwitch,
  type WorkerLiveness,
} from "@/lib/teamops";
import { absoluteStamp, clockTime, type TimeInput } from "@/lib/time";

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

type OptionalReadState<T> = ReadState<T> | { status: "idle" };

async function loadReadState<T>(
  load: () => Promise<T>,
  setRead: Dispatch<SetStateAction<ReadState<T>>>,
): Promise<void> {
  setRead({ status: "loading" });
  try {
    setRead({ status: "ready", value: await load() });
  } catch (error) {
    setRead({ status: "error", reason: errMsg(error) });
  }
}

function numberField(row: Record<string, unknown> | null | undefined, key: string): number | null {
  const value = row?.[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function timeOf(value: unknown): TimeInput {
  return typeof value === "string" || typeof value === "number" ? value : null;
}

function BotSelector(props: {
  value: string;
  bots: readonly Pick<WorkerLiveness, "id" | "name">[];
  onChange: (value: string) => void;
}) {
  return (
    <select
      value={props.value}
      onChange={(event) => props.onChange(event.target.value)}
      className={inputCls}
    >
      <option value="">Pick a bot…</option>
      {props.bots.map((bot) => (
        <option key={bot.id || bot.name} value={bot.name}>
          {bot.name}
        </option>
      ))}
    </select>
  );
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
function botInitials(name: string): string {
  const parts = name
    .trim()
    .split(/[\s._-]+/)
    .filter(Boolean);
  const initials = parts
    .slice(0, 2)
    .map((part) => part.charAt(0).toUpperCase())
    .join("");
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
function botPauseView(bot: WorkerLiveness): BotPauseView {
  if (bot.pausedReason) {
    return {
      paused: true,
      label: "Paused",
      detail: bot.pausedReason,
      dot: "bg-agent-status-paused",
    };
  }
  if (!bot.dispatchable) {
    return {
      paused: false,
      label: "Not dispatchable",
      detail: "The Gateway did not report a pause reason.",
      dot: "bg-agent-status-attention",
    };
  }
  if (bot.liveness === "online") {
    return {
      paused: false,
      label: "Online",
      detail: "Heartbeat is recent.",
      dot: "bg-agent-status-online",
    };
  }
  if (bot.liveness === "stale") {
    return {
      paused: false,
      label: "Stale heartbeat",
      detail: "The heartbeat is older than the stale threshold.",
      dot: "bg-agent-status-attention",
    };
  }
  return {
    paused: false,
    label: "Liveness unknown",
    detail: "The Gateway did not report this bot's liveness.",
    dot: "bg-agent-status-offline",
  };
}

type SummaryTone = "neutral" | "online" | "attention" | "error";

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
  const healthRow =
    healthSummary && typeof healthSummary === "object"
      ? (healthSummary as Record<string, unknown>)
      : null;
  const total = numberField(healthRow, "total");
  const healthy = numberField(healthRow, "healthy");

  const pausedFromStop = input.kill?.paused_count ?? null;
  const pausedFromRoster =
    input.bots === null ? null : input.bots.filter((bot) => botPauseView(bot).paused).length;
  const paused = pausedFromStop ?? pausedFromRoster;

  const stop = killSwitchView(input.killUnavailable ? null : input.kill);

  return [
    {
      id: "fleet",
      label: "Fleet health",
      value: input.healthReading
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
      value: input.eventsUnavailable
        ? "not reported"
        : input.events === null
          ? "reading…"
          : String(input.events.length),
      detail: input.eventsUnavailable
        ? "The audit trail could not be read."
        : input.events === null
          ? "Waiting for the audit trail."
          : "In the latest window.",
      tone: "neutral",
    },
  ];
}

interface OrgChartRow {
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
  const name =
    textOf(row["name"]) ??
    textOf(row["label"]) ??
    textOf(row["bot_name"]) ??
    textOf(row["id"]) ??
    `member ${index + 1}`;
  const manager =
    textOf(row["reports_to"]) ??
    textOf(row["manager"]) ??
    textOf(row["parent"]) ??
    textOf(row["lead"]);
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
function orgChartGroups(chart: Record<string, unknown> | null): OrgChartGroup[] {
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
          orgChartRow(
            member && typeof member === "object" ? (member as Record<string, unknown>) : {},
            department,
            index,
          ),
        ),
      });
    });
  }
  if (groups.length > 0) return groups;

  const graph = chart["graph"];
  const nodes =
    graph && typeof graph === "object" ? (graph as Record<string, unknown>)["nodes"] : null;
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

function orgChartRowCount(groups: OrgChartGroup[]): number {
  return groups.reduce((count, group) => count + group.rows.length, 0);
}

/** Slice whole groups to a row budget, so a group header never renders empty. */
function visibleOrgGroups(groups: OrgChartGroup[], limit: number): OrgChartGroup[] {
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
function orgEventRows(events: Array<Record<string, unknown>> | null): OrgEventRow[] {
  if (!events) return [];
  return events.map((event, index) => {
    const extra: Array<[string, string]> = [];
    const entityKind = textOf(event["entity_kind"]);
    const entityId = textOf(event["entity_id"]);
    if (entityKind || entityId)
      extra.push(["entity", [entityKind, entityId].filter(Boolean).join(" · ")]);
    const sequence = event["sequence"] ?? event["seq"];
    if (typeof sequence === "number") extra.push(["sequence", String(sequence)]);
    if (event["payload"] !== undefined && event["payload"] !== null)
      extra.push(["payload", describeServerValue(event["payload"])]);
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
function matchBotsRows(matches: Array<Record<string, unknown>> | null): MatchBotsRow[] {
  if (!matches) return [];
  return matches.map((match, index) => {
    const reasons = Array.isArray(match["reasons"])
      ? match["reasons"].filter(
          (reason): reason is string => typeof reason === "string" && reason.trim() !== "",
        )
      : [];
    return {
      key: rowKey(match, index, "match"),
      rank: index + 1,
      bot:
        textOf(match["bot_name"]) ??
        textOf(match["name"]) ??
        textOf(match["display_name"]) ??
        "candidate",
      score: numberField(match, "match_score") ?? numberField(match, "score"),
      reason:
        reasons.length > 0
          ? reasons.join(" · ")
          : (textOf(match["reason"]) ?? "No reason was reported."),
    };
  });
}

function unprojectedFields(
  source: Record<string, unknown>,
  projected: string[],
): Record<string, unknown> {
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
      <summary className="cursor-pointer text-xs font-medium text-agent-ink-secondary">
        Server fields
      </summary>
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
        <div
          key={tile.id}
          className="rounded-xl border border-agent-line-subtle bg-agent-surface-card px-3 py-2.5"
        >
          <dt className="text-xs font-medium text-agent-ink-tertiary">{tile.label}</dt>
          <dd className={`mt-1 text-base font-semibold tabular-nums ${SUMMARY_TONE[tile.tone]}`}>
            {tile.value}
          </dd>
          <dd className="text-xs text-agent-ink-secondary">{tile.detail}</dd>
        </div>
      ))}
    </dl>
  );
}

function StateBadge(props: { label: string; className: string }) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-semibold ${props.className}`}
    >
      {props.label}
    </span>
  );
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
  const [chartRead, setChartRead] = useState<ReadState<Record<string, unknown> | null>>({
    status: "loading",
  });
  const [healthRead, setHealthRead] = useState<ReadState<Record<string, unknown> | null>>({
    status: "loading",
  });
  const [killRead, setKillRead] = useState<ReadState<KillSwitchState>>({ status: "loading" });
  const [eventsRead, setEventsRead] = useState<ReadState<Array<Record<string, unknown>>>>({
    status: "loading",
  });
  const [matchRead, setMatchRead] = useState<OptionalReadState<MatchBotsRow[]>>({ status: "idle" });
  const [matchQuery, setMatchQuery] = useState("");
  const [lastMatchQuery, setLastMatchQuery] = useState("");
  const [handoff, setHandoff] = useState({ task_id: "", from_bot: "", to_bot: "", objective: "" });
  const [handoffBusy, setHandoffBusy] = useState(false);
  const [handoffResult, setHandoffResult] = useState<{
    tone: "success" | "error";
    message: string;
  } | null>(null);
  const [botBusy, setBotBusy] = useState<string | null>(null);
  const [botActionError, setBotActionError] = useState<string | null>(null);
  const [botNotice, setBotNotice] = useState<string | null>(null);
  const [engageReason, setEngageReason] = useState(ENGAGE_REASON_DEFAULT);
  const [showAllOrg, setShowAllOrg] = useState(false);
  const [confirm, setConfirm] = useState<OpsConfirm | null>(null);

  const loadChart = useCallback(() => loadReadState(orgChart, setChartRead), []);
  const loadHealth = useCallback(() => loadReadState(fleetHealth, setHealthRead), []);
  const loadKill = useCallback(() => loadReadState(killSwitchState, setKillRead), []);
  const loadEvents = useCallback(
    () => loadReadState(() => orgEvents(EVENTS_WINDOW), setEventsRead),
    [],
  );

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
    handoff.from_bot && handoff.to_bot && handoff.from_bot === handoff.to_bot
      ? "two different bots"
      : null,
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
  const pausedBots =
    props.bots === null ? null : props.bots.filter((bot) => botPauseView(bot).paused).length;
  const rosterBadge =
    pausedBots === null || props.bots === null ? null : (
      <span className="text-xs text-agent-ink-secondary">
        {pausedBots} paused of {props.bots.length}
      </span>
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
                <ErrorBox
                  message={`Emergency stop unavailable: ${killRead.reason}`}
                  onRetry={() => void loadKill()}
                />
              </div>
            ) : (
              <div className="space-y-3">
                <div className={`rounded-lg border px-3 py-2.5 ${killView.card}`}>
                  <p className="flex items-center gap-2 text-sm font-semibold text-agent-ink-primary">
                    <span
                      aria-hidden="true"
                      className={`size-2 shrink-0 rounded-full ${killView.dot}`}
                    />
                    {killView.heading}
                  </p>
                  <p className="mt-1 text-xs text-agent-ink-secondary">{killView.note}</p>
                  {kill !== null && kill.paused_count !== null ? (
                    <p className="mt-1 text-xs text-agent-ink-secondary">
                      Paused bots reported by the stop: {kill.paused_count}
                    </p>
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
                        <p className="min-w-40 flex-1 text-xs text-agent-ink-secondary">
                          Retry the read before treating the team as running.
                        </p>
                        <Btn variant="ghost" onClick={() => void loadKill()}>
                          <RefreshCw className="size-3.5" aria-hidden="true" /> Retry
                        </Btn>
                      </div>
                    ) : null}
                    <Field
                      label="Reason for the stop"
                      hint="Recorded on the stop and in the audit trail."
                    >
                      <input
                        value={engageReason}
                        onChange={(event) => setEngageReason(event.target.value)}
                        maxLength={500}
                        className={inputCls}
                      />
                    </Field>
                    <div className="flex flex-wrap items-center gap-2">
                      <Btn variant="danger" onClick={askEngage} disabled={engageDisabled}>
                        <OctagonAlert className="size-3.5" aria-hidden="true" /> Engage emergency
                        stop
                      </Btn>
                      {engageDisabled ? (
                        <p className="text-xs text-agent-ink-secondary">
                          Enter a reason to enable the stop.
                        </p>
                      ) : null}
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
              {botActionError ? (
                <ErrorBox message={botActionError} onRetry={props.onRetryBots} />
              ) : null}
              {botNotice ? <Notice message={botNotice} /> : null}
              {props.botsError ? (
                <ErrorBox
                  message={`The bot roster could not be read: ${props.botsError}`}
                  onRetry={props.onRetryBots}
                />
              ) : props.botsLoading ? (
                <SkeletonList rows={3} />
              ) : props.bots === null ? (
                <EmptyState
                  title="Bot roster not reported"
                  hint="Refresh to ask the Gateway for the worker roster."
                  action={
                    <Btn variant="ghost" onClick={props.onRetryBots}>
                      Retry
                    </Btn>
                  }
                />
              ) : props.bots.length === 0 ? (
                <EmptyState
                  title="No bots in the roster"
                  hint="Pause and resume controls appear when the Gateway reports worker records."
                />
              ) : (
                <ul className="space-y-2">
                  {props.bots.map((bot) => {
                    const view = botPauseView(bot);
                    const busy = botBusy === bot.name;
                    return (
                      <li
                        key={bot.id || bot.name}
                        className="flex flex-wrap items-center gap-2.5 rounded-lg border border-agent-line-subtle px-2.5 py-2"
                      >
                        <span
                          aria-hidden="true"
                          className="grid size-8 shrink-0 place-items-center rounded-full bg-agent-surface-raised text-xs font-semibold text-agent-ink-secondary"
                        >
                          {botInitials(bot.name)}
                        </span>
                        <div className="min-w-0 flex-1">
                          <p className="truncate text-sm font-medium text-agent-ink-primary">
                            {bot.name}
                          </p>
                          <p className="truncate text-xs text-agent-ink-secondary">{bot.role}</p>
                        </div>
                        <div className="min-w-0 text-right">
                          <p className="flex items-center justify-end gap-1.5 text-xs font-medium text-agent-ink-secondary">
                            <span
                              aria-hidden="true"
                              className={`size-2 rounded-full ${view.dot}`}
                            />
                            {view.label}
                          </p>
                          <p className="max-w-56 truncate text-xs text-agent-ink-tertiary">
                            {view.detail}
                          </p>
                        </div>
                        {view.paused ? (
                          <Btn
                            variant="ghost"
                            onClick={() => {
                              void resume(bot);
                            }}
                            disabled={busy}
                          >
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
              {props.botsError ? (
                <ErrorBox
                  message={`The bot roster could not be read: ${props.botsError}`}
                  onRetry={props.onRetryBots}
                />
              ) : null}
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
                  <BotSelector
                    value={handoff.from_bot}
                    bots={props.bots ?? []}
                    onChange={(from_bot) => setHandoff({ ...handoff, from_bot })}
                  />
                </Field>
                <Field label="To">
                  <BotSelector
                    value={handoff.to_bot}
                    bots={props.bots ?? []}
                    onChange={(to_bot) => setHandoff({ ...handoff, to_bot })}
                  />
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
                <Btn
                  onClick={() => {
                    void submitHandoff();
                  }}
                  disabled={!handoffValid || handoffBusy}
                >
                  {handoffBusy ? "Handing over…" : "Hand over"}
                </Btn>
                {!handoffValid ? (
                  <p className="text-xs text-agent-ink-secondary">
                    Still needed: {handoffMissing.join(", ")}.
                  </p>
                ) : null}
              </div>
              {handoffResult ? (
                <div aria-live="polite">
                  {handoffResult.tone === "success" ? (
                    <Notice message={handoffResult.message} />
                  ) : (
                    <ErrorBox
                      message={handoffResult.message}
                      onRetry={() => {
                        void submitHandoff();
                      }}
                    />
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
                <Btn type="submit" disabled={!matchQuery.trim() || matchRead.status === "loading"}>
                  Find
                </Btn>
              </form>

              {matchRead.status === "idle" ? (
                <p className="text-xs text-agent-ink-secondary">
                  Results are ranked by the server when you search.
                </p>
              ) : matchRead.status === "loading" ? (
                <SkeletonList rows={2} />
              ) : matchRead.status === "error" ? (
                <ErrorBox
                  message={`Bot matching failed: ${matchRead.reason}`}
                  onRetry={() => {
                    void runMatch(lastMatchQuery);
                  }}
                />
              ) : matchRead.value.length === 0 ? (
                <EmptyState
                  title="No matching bots"
                  hint="The server ranked none for this description. Try a broader description."
                />
              ) : (
                <ol className="space-y-2">
                  {matchRead.value.map((match) => (
                    <li
                      key={match.key}
                      className="rounded-lg border border-agent-line-subtle px-2.5 py-2"
                    >
                      <div className="flex items-center gap-2">
                        <span className="grid size-6 shrink-0 place-items-center rounded-full bg-agent-surface-raised text-xs font-semibold text-agent-ink-secondary">
                          {match.rank}
                        </span>
                        <span className="min-w-0 flex-1 truncate text-sm font-medium text-agent-ink-primary">
                          {match.bot}
                        </span>
                        <span className="text-xs font-medium tabular-nums text-agent-ink-secondary">
                          {match.score === null
                            ? "score not reported"
                            : `score ${match.score.toFixed(2)}`}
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
            badge={
              orgTotal > 0 ? (
                <span className="text-xs text-agent-ink-secondary">{orgTotal} bots</span>
              ) : null
            }
          >
            <StateBoundary
              loading={chartRead.status === "loading"}
              error={
                chartRead.status === "error"
                  ? `Organization chart unavailable: ${chartRead.reason}`
                  : null
              }
              empty={orgTotal === 0}
              emptyState={
                <EmptyState
                  title="No organization chart reported"
                  hint="The Gateway returned no departments or bots for the chart."
                  action={
                    <Btn variant="ghost" onClick={() => void loadChart()}>
                      <RefreshCw className="size-3.5" aria-hidden="true" /> Retry
                    </Btn>
                  }
                />
              }
              skeleton={<SkeletonList rows={3} />}
              onRetry={() => void loadChart()}
            >
              <div className="space-y-3">
                {orgVisible.map((group) => (
                  <div key={group.department}>
                    <h3 className="text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
                      {group.department}
                    </h3>
                    <ul className="mt-1.5 space-y-1.5">
                      {group.rows.map((row) => (
                        <li
                          key={row.key}
                          className="rounded-lg border border-agent-line-subtle px-2.5 py-2"
                        >
                          <div className="flex items-center gap-2">
                            <span
                              aria-hidden="true"
                              className="grid size-6 shrink-0 place-items-center rounded-full bg-agent-surface-raised text-xs font-semibold text-agent-ink-secondary"
                            >
                              {botInitials(row.name)}
                            </span>
                            <span className="min-w-0 flex-1 truncate text-xs font-semibold text-agent-ink-primary">
                              {row.name}
                            </span>
                            {row.state ? (
                              <span className="rounded-full bg-agent-surface-raised px-2 py-0.5 text-xs text-agent-ink-secondary">
                                {row.state}
                              </span>
                            ) : null}
                          </div>
                          <p className="mt-1 text-xs text-agent-ink-secondary">{row.role}</p>
                          <p className="text-xs text-agent-ink-tertiary">
                            Reports to: {row.reportsTo}
                          </p>
                        </li>
                      ))}
                    </ul>
                  </div>
                ))}
              </div>
              {orgTotal > ORG_PREVIEW_ROWS ? (
                <Btn
                  variant="ghost"
                  className="mt-3"
                  onClick={() => setShowAllOrg((shown) => !shown)}
                  aria-expanded={showAllOrg}
                >
                  {showAllOrg ? `Show first ${ORG_PREVIEW_ROWS}` : `Show all ${orgTotal}`}
                </Btn>
              ) : null}
              {chart !== null ? (
                <DetailRows values={unprojectedFields(chart, ["data", "graph"])} />
              ) : null}
            </StateBoundary>
          </OpsCard>

          {/* Audit trail */}
          <OpsCard
            id="teamops-events"
            title="Recent events"
            description="The team's audit trail, newest first."
            icon={<History className="size-4" />}
            badge={
              events !== null ? (
                <span className="text-xs text-agent-ink-secondary">{events.length} shown</span>
              ) : null
            }
          >
            <StateBoundary
              loading={eventsRead.status === "loading"}
              error={
                eventsRead.status === "error"
                  ? `Recent events unavailable: ${eventsRead.reason}`
                  : null
              }
              empty={eventRows.length === 0}
              emptyState={
                <EmptyState
                  title="No events recorded"
                  hint="The Gateway returned an empty audit trail."
                  action={
                    <Btn variant="ghost" onClick={() => void loadEvents()}>
                      <RefreshCw className="size-3.5" aria-hidden="true" /> Retry
                    </Btn>
                  }
                />
              }
              skeleton={<SkeletonList rows={4} />}
              onRetry={() => void loadEvents()}
            >
              <ol className="panel-scroll-contain max-h-96 space-y-3 overflow-y-auto pr-1">
                {eventRows.map((event) => (
                  <li
                    key={event.key}
                    className="cv-auto-row relative border-l border-agent-line-subtle pl-3"
                  >
                    <span
                      aria-hidden="true"
                      className="absolute -left-1 top-1.5 size-2 rounded-full bg-agent-ink-tertiary"
                    />
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="rounded-full bg-agent-surface-raised px-2 py-0.5 text-xs font-medium text-agent-ink-secondary">
                        {event.type}
                      </span>
                      <span
                        className="text-xs text-agent-ink-tertiary"
                        title={absoluteStamp(event.time) ?? undefined}
                      >
                        {clockTime(event.time) ?? "time not reported"}
                      </span>
                    </div>
                    <p className="mt-1 text-xs text-agent-ink-primary">{event.summary}</p>
                    <p className="text-xs text-agent-ink-tertiary">Actor: {event.actor}</p>
                    {event.extra.length > 0 ? (
                      <DetailRows values={Object.fromEntries(event.extra)} />
                    ) : null}
                  </li>
                ))}
              </ol>
            </StateBoundary>
          </OpsCard>
        </div>
      </div>

      <PendingActionDialog pending={confirm} onClose={() => setConfirm(null)} />
    </div>
  );
}
